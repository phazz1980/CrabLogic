#include <stdbool.h>
#include <stdint.h>
#include <stdatomic.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_zigbee_attribute.h"
#include "esp_zigbee_cluster.h"
#include "esp_zigbee_core.h"
#include "esp_zigbee_endpoint.h"
#include "ha/esp_zigbee_ha_standard.h"
#include "join_window.h"
#include "bdb_retry.h"
#ifdef CRAB_ZIGBEE_SENSOR_PROBE
#include "sensor_probe.h"
#endif

enum { ENDPOINT = 10, BOARD_TICK_MS = 100 };
enum state { OFFLINE, STARTING, READY, JOINED, START_FAILED, RETRY_TASK, RESETTING };
/* ZCL character strings start with the payload length. This product identity is
 * stable across firmware versions so a coordinator may use it during discovery. */
static char manufacturer[] = "\x09" "CrabLogic";
static char model_id[] = "\x12" "CrabLogic-C6-OnOff";
_Static_assert(sizeof(manufacturer) - 2 == 9, "ManufacturerName ZCL length");
_Static_assert(sizeof(model_id) - 2 == 18, "ModelIdentifier ZCL length");

static char temperature_model[] = "\x11" "CrabLogic-C6-Temp";
_Static_assert(sizeof(temperature_model) - 2 == 17, "Temperature ModelIdentifier ZCL length");

static esp_err_t add_basic_identity(esp_zb_ep_list_t *ep, uint8_t id, char *model) {
    esp_zb_cluster_list_t *clusters = esp_zb_ep_list_get_ep(ep, id);
    if (!clusters) return ESP_ERR_NOT_FOUND;
    esp_zb_attribute_list_t *basic = esp_zb_cluster_list_get_cluster(
        clusters, ESP_ZB_ZCL_CLUSTER_ID_BASIC, ESP_ZB_ZCL_CLUSTER_SERVER_ROLE);
    if (!basic) return ESP_ERR_NOT_FOUND;
    esp_err_t err = esp_zb_basic_cluster_add_attr(
        basic, ESP_ZB_ZCL_ATTR_BASIC_MANUFACTURER_NAME_ID, manufacturer);
    if (err == ESP_OK) {
        err = esp_zb_basic_cluster_add_attr(
            basic, ESP_ZB_ZCL_ATTR_BASIC_MODEL_IDENTIFIER_ID, model);
    }
    return err;
}

static atomic_int state = ATOMIC_VAR_INIT(OFFLINE);
static atomic_int failure = ATOMIC_VAR_INIT(0);
static atomic_bool pairing_busy = ATOMIC_VAR_INIT(false);
static atomic_bool reset_request = ATOMIC_VAR_INIT(false);
/* Share the small state machine only. Never hold this lock while calling the SDK. */
static portMUX_TYPE pairing_lock = portMUX_INITIALIZER_UNLOCKED;
static struct join_window pairing;
_Static_assert(sizeof(TickType_t) >= sizeof(uint32_t), "pairing needs a 32-bit tick clock");
static atomic_int pending_value = ATOMIC_VAR_INIT(-1);
static atomic_bool cluster_value = ATOMIC_VAR_INIT(false);

static atomic_uint retry_tick;
static atomic_uint attempts;
static atomic_uint sensor_mask_active;
static atomic_bool sensor_change_requires_restart;
/* Owned only by the Zigbee task and its callbacks. */
static struct bdb_retry bdb_retry;
/* Numeric startup stages are consumed by board/zigbee_event.rs. */
enum startup_stage { ST_PLATFORM = 1, ST_LIGHT, ST_IDENTITY, ST_SENSORS,
                     ST_REGISTER, ST_CHANNEL, ST_START, ST_LOOP, ST_BDB_REQUEST, ST_TASK };

static void pairing_publish(void) {
    atomic_store(&pairing_busy, join_window_busy(&pairing));
}

static void pairing_expire(uint32_t now) {
    if (join_window_expire(&pairing, now, pdMS_TO_TICKS(JOIN_WINDOW_MS))) {
        atomic_store(&failure, ESP_ERR_TIMEOUT);
    }
}

static void fail(enum state phase, esp_err_t reason) {
    portENTER_CRITICAL(&pairing_lock);
    pairing = (struct join_window){0};
    atomic_store(&failure, reason ? reason : ESP_FAIL);
    atomic_store(&state, phase);
    pairing_publish();
    portEXIT_CRITICAL(&pairing_lock);
}

static void joined(void) {
    portENTER_CRITICAL(&pairing_lock);
    join_window_joined(&pairing);
    atomic_store(&failure, 0);
    atomic_store(&state, JOINED);
    pairing_publish();
    portEXIT_CRITICAL(&pairing_lock);
}

static void steering_failed(void) {
    portENTER_CRITICAL(&pairing_lock);
    const uint32_t now = xTaskGetTickCount();
    pairing_expire(now);
    join_window_failed(&pairing, now);
    pairing_publish();
    portEXIT_CRITICAL(&pairing_lock);
}

static void steering_cancelled(bool stopped) {
    portENTER_CRITICAL(&pairing_lock);
    join_window_cancelled(&pairing, stopped);
    pairing_publish();
    portEXIT_CRITICAL(&pairing_lock);
}

/* When the Join module faults or is unloaded, stop its pairing window.
 * The stack remains up and a network association, if any, is not cleared. */
void crab_zigbee_close_pairing(void) {
    portENTER_CRITICAL(&pairing_lock);
    join_window_close(&pairing);
    pairing_publish();
    portEXIT_CRITICAL(&pairing_lock);
}

static void pairing_tick(void) {
    if (!atomic_load(&pairing_busy)) return;
    if (atomic_load(&state) == READY && esp_zb_bdb_dev_joined()) {
        joined();
        return;
    }

    portENTER_CRITICAL(&pairing_lock);
    const uint32_t now = xTaskGetTickCount();
    pairing_expire(now);
    const enum join_action action = join_window_next(
        &pairing, now, pdMS_TO_TICKS(JOIN_RETRY_MS), atomic_load(&state) == READY);
    pairing_publish();
    portEXIT_CRITICAL(&pairing_lock);

    if (action == JOIN_START_STEERING) {
        if (esp_zb_bdb_start_top_level_commissioning(ESP_ZB_BDB_MODE_NETWORK_STEERING) != ESP_OK) {
            steering_failed();
        }
    } else if (action == JOIN_CANCEL_STEERING) {
        // ESP_OK means the request was queued. Keep busy until the SDK confirms a terminal result.
        if (esp_zb_bdb_cancel_steering() != ESP_OK) steering_cancelled(false);
    }
}

/* Only the window's active diagnostic lease enables verbose records. */
extern void crab_zigbee_note(int32_t kind, int32_t status, int32_t detail);
extern int32_t crab_zigbee_trace_active(void);
static bool writing_local;

static esp_err_t on_action(esp_zb_core_action_callback_id_t id, const void *msg) {
    if (id != ESP_ZB_CORE_SET_ATTR_VALUE_CB_ID) return ESP_OK;
    const esp_zb_zcl_set_attr_value_message_t *m = msg;
    if (m && m->info.status == ESP_ZB_ZCL_STATUS_SUCCESS &&
        m->info.dst_endpoint == ENDPOINT && m->info.cluster == ESP_ZB_ZCL_CLUSTER_ID_ON_OFF &&
        m->attribute.id == ESP_ZB_ZCL_ATTR_ON_OFF_ON_OFF_ID &&
        m->attribute.data.type == ESP_ZB_ZCL_ATTR_TYPE_BOOL &&
        m->attribute.data.size >= 1 && m->attribute.data.value) {
        const bool value = *(const uint8_t *)m->attribute.data.value != 0;
        atomic_store(&cluster_value, value);
        if (!writing_local && crab_zigbee_trace_active())
            crab_zigbee_note(5, 0, value);
    }
    return ESP_OK;
}

/* Runs in the Zigbee task. The PLC scan never locks the Zigbee stack or waits for RF. */
static void tick(uint8_t unused) {
    (void) unused;
    const int st = atomic_load(&state);
    if (st == RESETTING) return;
    if ((st == READY || st == JOINED) &&
        atomic_load(&reset_request)) {
        atomic_store(&state, RESETTING);
        crab_zigbee_close_pairing();
        atomic_store(&pending_value, -1);
        // Only the Zigbee SDK's storage is cleared, followed by its scheduled reboot.
        esp_zb_factory_reset();
        return;
    }
    pairing_tick();
    const int pending = atomic_exchange(&pending_value, -1);
    if (pending >= 0 && atomic_load(&state) == JOINED) {
        bool value = pending != 0;
        writing_local = true;
        const int result = esp_zb_zcl_set_attribute_val(
            ENDPOINT, ESP_ZB_ZCL_CLUSTER_ID_ON_OFF, ESP_ZB_ZCL_CLUSTER_SERVER_ROLE,
            ESP_ZB_ZCL_ATTR_ON_OFF_ON_OFF_ID, &value, false);
        writing_local = false;
        if (crab_zigbee_trace_active())
            crab_zigbee_note(6, result, value);
        if (result == ESP_ZB_ZCL_STATUS_SUCCESS) {
            atomic_store(&cluster_value, value);
        }
    }
#ifdef CRAB_ZIGBEE_SENSOR_PROBE
    crab_sensor_tick(atomic_load(&state) == JOINED, atomic_load(&sensor_mask_active));
#endif
    esp_zb_scheduler_alarm(tick, 0, BOARD_TICK_MS);
}

/* Diagnostic events are bounded, non-blocking and carry no PAN, MAC or key.
 * Keep numeric tags in sync with board/zigbee_event.rs. */
static void note_signal(esp_zb_app_signal_t *signal) {
    const esp_err_t status = signal->esp_err_status;
    switch (*signal->p_app_signal) {
        case ESP_ZB_BDB_SIGNAL_DEVICE_FIRST_START:
        case ESP_ZB_BDB_SIGNAL_DEVICE_REBOOT:
            crab_zigbee_note(1, status, status == ESP_OK ? !esp_zb_bdb_is_factory_new() : -1);
            crab_zigbee_note(9, status, *signal->p_app_signal == ESP_ZB_BDB_SIGNAL_DEVICE_REBOOT);

            break;
        case ESP_ZB_BDB_SIGNAL_STEERING:
            crab_zigbee_note(2, status, esp_zb_bdb_dev_joined());
            break;
        case ESP_ZB_BDB_SIGNAL_STEERING_CANCELLED:
            crab_zigbee_note(4, status, esp_zb_bdb_dev_joined());
            break;
        case ESP_ZB_ZDO_SIGNAL_LEAVE: {
            /* On failure the SDK does not promise there is a valid leave reason. */
            const esp_zb_zdo_signal_leave_params_t *params = status == ESP_OK
                ? esp_zb_app_signal_get_params(signal->p_app_signal) : NULL;
            crab_zigbee_note(3, status, params ? params->leave_type : -1);
            break;
        }
        default:
            break;
    }
}

static void bdb_retry_callback(uint8_t param);

static void handle_bdb_init_failure(esp_err_t reason) {
    switch (bdb_retry_after_failure(&bdb_retry)) {
        case BDB_RETRY_SCHEDULE:
            crab_zigbee_note(11, reason, bdb_retry.scheduled);
            esp_zb_scheduler_alarm(bdb_retry_callback, 0, BDB_RETRY_DELAY_MS);
            break;
        case BDB_RETRY_EXHAUSTED:
            fail(START_FAILED, reason);
            break;
        case BDB_RETRY_ALREADY_SCHEDULED:
            break;
    }
}

static void request_bdb_init(void) {
    const esp_err_t err = esp_zb_bdb_start_top_level_commissioning(ESP_ZB_BDB_MODE_INITIALIZATION);
    if (err != ESP_OK) {
        crab_zigbee_note(7, err, ST_BDB_REQUEST);
        handle_bdb_init_failure(err);
    }
}

static void bdb_retry_callback(uint8_t param) {
    (void)param;
    if (bdb_retry_take(&bdb_retry) && atomic_load(&state) == STARTING)
        request_bdb_init();
}

void esp_zb_app_signal_handler(esp_zb_app_signal_t *signal) {
    if (atomic_load(&state) == RESETTING) {
        note_signal(signal);
        return;
    }
    const esp_err_t result = signal->esp_err_status;
    switch (*signal->p_app_signal) {
        case ESP_ZB_ZDO_SIGNAL_SKIP_STARTUP:
            request_bdb_init();
            break;
        case ESP_ZB_BDB_SIGNAL_DEVICE_FIRST_START:
        case ESP_ZB_BDB_SIGNAL_DEVICE_REBOOT:
            if (result != ESP_OK) {
                const int phase = atomic_load(&state);
                if (phase == STARTING) handle_bdb_init_failure(result);
                else if (phase != START_FAILED) fail(START_FAILED, result);
            } else {
                (void)bdb_retry_take(&bdb_retry);
                if (!esp_zb_bdb_is_factory_new()) joined();
                else {
                    atomic_store(&failure, 0);
                    atomic_store(&state, READY);
                }
            }
            break;
        case ESP_ZB_BDB_SIGNAL_STEERING:
            if (result == ESP_OK || esp_zb_bdb_dev_joined()) joined();
            else steering_failed();
            break;
        case ESP_ZB_BDB_SIGNAL_STEERING_CANCELLED:
            if (esp_zb_bdb_dev_joined()) joined();
            steering_cancelled(result == ESP_OK || result == ESP_ERR_INVALID_STATE);
            break;
        case ESP_ZB_ZDO_SIGNAL_LEAVE:
            if (result == ESP_OK) {
                crab_zigbee_close_pairing();
                atomic_store(&cluster_value, false);
                atomic_store(&state, READY);
            }
            break;
        default:
            break;
    }
    note_signal(signal);
}

static void zigbee_task(void *unused) {
    (void) unused;
    esp_zb_platform_config_t platform = {
        .radio_config = { .radio_mode = ZB_RADIO_MODE_NATIVE },
        .host_config = { .host_connection_mode = ZB_HOST_CONNECTION_MODE_NONE },
    };
    const unsigned sensor_mask = atomic_load(&sensor_mask_active);
    enum startup_stage stage = ST_PLATFORM;
    esp_err_t err = esp_zb_platform_config(&platform);
    if (err == ESP_OK) {
        const esp_zb_cfg_t config = {
            .esp_zb_role = ESP_ZB_DEVICE_TYPE_ED,
            .nwk_cfg.zed_cfg = { .ed_timeout = ESP_ZB_ED_AGING_TIMEOUT_64MIN, .keep_alive = 3000 },
        };
        esp_zb_init(&config);
        stage = ST_LIGHT;
        esp_zb_on_off_light_cfg_t light = ESP_ZB_DEFAULT_ON_OFF_LIGHT_CONFIG();
        const bool temp_only = (sensor_mask & 16u) != 0;
        esp_zb_ep_list_t *ep = temp_only ? esp_zb_ep_list_create() : esp_zb_on_off_light_ep_create(ENDPOINT, &light);
        if (!ep) err = ESP_ERR_NO_MEM;
        else {
            stage = ST_IDENTITY;
            if (!temp_only) err = add_basic_identity(ep, ENDPOINT, model_id);
#ifdef CRAB_ZIGBEE_SENSOR_PROBE
            if (err == ESP_OK && sensor_mask) {
                stage = ST_SENSORS;
                err = crab_sensor_add_endpoints(ep, sensor_mask);
                if (temp_only) {
                    for (unsigned slot = 0; slot < 2 && err == ESP_OK; ++slot) {
                        if (sensor_mask & (1u << slot))
                            err = add_basic_identity(ep, sensor_endpoint(slot), temperature_model);
                    }
                }
            }
#endif
            if (err == ESP_OK) {
                stage = ST_REGISTER;
                err = esp_zb_device_register(ep);
            }
            if (err == ESP_OK) {
                crab_zigbee_note(8, ESP_OK, sensor_mask);
                stage = ST_CHANNEL;
                esp_zb_core_action_handler_register(on_action);
                err = esp_zb_set_primary_network_channel_set(ESP_ZB_TRANSCEIVER_ALL_CHANNELS_MASK);
            }
            if (err == ESP_OK) {
                stage = ST_START;
                err = esp_zb_start(false);
            }
        }
    }
    if (err == ESP_OK) {
        esp_zb_scheduler_alarm(tick, 0, BOARD_TICK_MS);
        stage = ST_LOOP;
        esp_zb_stack_main_loop();
        err = ESP_FAIL;
    }
    atomic_store(&reset_request, false);
    crab_zigbee_note(7, err, stage);
    fail(START_FAILED, err);
    vTaskDelete(NULL);
}

/* net(34, command, value, sensor_mask, 0), C6 only. */
int32_t crab_zigbee_call(int32_t command, int32_t value, int32_t sensor_mask) {
#ifdef CRAB_ZIGBEE_SENSOR_PROBE
    if (command >= SENSOR_FIRST_COMMAND && command < SENSOR_FIRST_COMMAND + SENSOR_SLOTS)
        return crab_sensor_request((unsigned)(command - SENSOR_FIRST_COMMAND), value);
#endif
    if (command == 6) {
        if (value && atomic_load(&state) != START_FAILED) atomic_store(&reset_request, true);
        return 0;
    }
    if (command == 0) {
#ifdef CRAB_ZIGBEE_SENSOR_PROBE
        if (sensor_mask < 0 || sensor_mask > (SENSOR_ALL | 16) ||
            ((sensor_mask & 16) && (!(sensor_mask & 3) || (sensor_mask & 12))))
            return ESP_ERR_INVALID_ARG;
#else
        if (sensor_mask != 0) return ESP_ERR_NOT_SUPPORTED;
#endif
        int expected = atomic_load(&state);
        // Only xTaskCreate failure guarantees that no Zigbee SDK resources exist.
        // A partial SDK startup requires a reboot. Never start a second stack.
        if ((expected == OFFLINE || (expected == RETRY_TASK &&
             (TickType_t)(xTaskGetTickCount() - atomic_load(&retry_tick)) >= pdMS_TO_TICKS(5000))) &&
            atomic_compare_exchange_strong(&state, &expected, STARTING)) {
            atomic_store(&failure, 0);
            atomic_store(&sensor_mask_active, (unsigned)sensor_mask);
            atomic_store(&sensor_change_requires_restart, false);
            if (xTaskCreate(zigbee_task, "crab-zigbee", 6144, NULL, 4, NULL) != pdPASS) {
                crab_zigbee_note(7, ESP_ERR_NO_MEM, ST_TASK);
                atomic_store(&retry_tick, xTaskGetTickCount());
                fail(atomic_fetch_add(&attempts, 1) < 2 ? RETRY_TASK : START_FAILED, ESP_ERR_NO_MEM);
            }
        }
        const bool changed = (unsigned)sensor_mask != atomic_load(&sensor_mask_active);
        const int phase = atomic_load(&state);
        if (phase != OFFLINE && phase != RETRY_TASK && phase != START_FAILED) {
            if (atomic_exchange(&sensor_change_requires_restart, changed) != changed && changed)
                crab_zigbee_note(10, ESP_ERR_INVALID_STATE, sensor_mask);
            if (changed) return ESP_ERR_INVALID_STATE;
        }
        if (value) {
            portENTER_CRITICAL(&pairing_lock);
            const uint32_t now = xTaskGetTickCount();
            const int st = atomic_load(&state);
            if (!atomic_load(&reset_request) && (st == STARTING || st == READY) &&
                join_window_begin(&pairing, now)) {
                atomic_store(&failure, 0);
                pairing_publish();
            }
            portEXIT_CRITICAL(&pairing_lock);
        }
        return 0;
    }
    if (command == 1) return atomic_load(&state) == JOINED;
    if (command == 2) {
        const int st = atomic_load(&state);
        return st == STARTING || st == RESETTING ||
            (st != START_FAILED && atomic_load(&reset_request)) ||
            (st == READY && atomic_load(&pairing_busy));
    }
    if (command == 3) {
        const int previous = atomic_load(&failure);
        return previous != 0 ? previous : atomic_load(&sensor_change_requires_restart) ? ESP_ERR_INVALID_STATE : 0;
    }
    if (command == 4) return atomic_load(&state) == JOINED && atomic_load(&cluster_value);
    if (command == 5 && !(atomic_load(&sensor_mask_active) & 16u) && atomic_load(&state) == JOINED) atomic_store(&pending_value, value != 0);
    return 0;
}
