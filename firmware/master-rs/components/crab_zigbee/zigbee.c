#include <stdbool.h>
#include <stdint.h>
#include <stdatomic.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_zigbee_core.h"
#include "ha/esp_zigbee_ha_standard.h"

enum { ENDPOINT = 10, BOARD_TICK_MS = 100 };
enum state { OFFLINE, STARTING, READY, JOINING, JOINED, JOIN_FAILED, START_FAILED, RETRY_TASK };
static atomic_int state = ATOMIC_VAR_INIT(OFFLINE);
static atomic_int failure = ATOMIC_VAR_INIT(0);
static atomic_bool stack_active = ATOMIC_VAR_INIT(false);
static atomic_bool join_request = ATOMIC_VAR_INIT(false);
static atomic_int pending_value = ATOMIC_VAR_INIT(-1);
static atomic_bool cluster_value = ATOMIC_VAR_INIT(false);

static atomic_uint retry_tick;
static atomic_uint attempts;

static void fail(enum state phase, esp_err_t reason) {
    atomic_store(&failure, reason ? reason : ESP_FAIL);
    atomic_store(&state, phase);
}

static esp_err_t on_action(esp_zb_core_action_callback_id_t id, const void *msg) {
    if (id != ESP_ZB_CORE_SET_ATTR_VALUE_CB_ID) return ESP_OK;
    const esp_zb_zcl_set_attr_value_message_t *m = msg;
    if (m && m->info.status == ESP_ZB_ZCL_STATUS_SUCCESS &&
        m->info.dst_endpoint == ENDPOINT && m->info.cluster == ESP_ZB_ZCL_CLUSTER_ID_ON_OFF &&
        m->attribute.id == ESP_ZB_ZCL_ATTR_ON_OFF_ON_OFF_ID &&
        m->attribute.data.type == ESP_ZB_ZCL_ATTR_TYPE_BOOL &&
        m->attribute.data.size >= 1 && m->attribute.data.value) {
        atomic_store(&cluster_value, *(const uint8_t *)m->attribute.data.value != 0);
    }
    return ESP_OK;
}

/* Runs in the Zigbee task. The PLC scan never locks the Zigbee stack or waits for RF. */
static void tick(uint8_t unused) {
    (void) unused;
    const int st = atomic_load(&state);
    if ((st == READY || st == JOIN_FAILED || st == JOINED) && atomic_exchange(&join_request, false)) {
        if (st != JOINED) {
            atomic_store(&failure, 0);
            atomic_store(&state, JOINING);
            const esp_err_t result = esp_zb_bdb_start_top_level_commissioning(ESP_ZB_BDB_MODE_NETWORK_STEERING);
            if (result != ESP_OK) fail(JOIN_FAILED, result);
        }
    }
    const int pending = atomic_exchange(&pending_value, -1);
    if (pending >= 0 && atomic_load(&state) == JOINED) {
        bool value = pending != 0;
        if (esp_zb_zcl_set_attribute_val(ENDPOINT, ESP_ZB_ZCL_CLUSTER_ID_ON_OFF,
            ESP_ZB_ZCL_CLUSTER_SERVER_ROLE, ESP_ZB_ZCL_ATTR_ON_OFF_ON_OFF_ID,
            &value, false) == ESP_ZB_ZCL_STATUS_SUCCESS) {
            atomic_store(&cluster_value, value);
        }
    }
    esp_zb_scheduler_alarm(tick, 0, BOARD_TICK_MS);
}

void esp_zb_app_signal_handler(esp_zb_app_signal_t *signal) {
    const esp_err_t result = signal->esp_err_status;
    switch (*signal->p_app_signal) {
        case ESP_ZB_ZDO_SIGNAL_SKIP_STARTUP: {
            const esp_err_t err = esp_zb_bdb_start_top_level_commissioning(ESP_ZB_BDB_MODE_INITIALIZATION);
            if (err != ESP_OK) fail(START_FAILED, err);
            break;
        }
        case ESP_ZB_BDB_SIGNAL_DEVICE_FIRST_START:
        case ESP_ZB_BDB_SIGNAL_DEVICE_REBOOT:
            if (result != ESP_OK) fail(START_FAILED, result);
            else atomic_store(&state, esp_zb_bdb_is_factory_new() ? READY : JOINED);
            break;
        case ESP_ZB_BDB_SIGNAL_STEERING:
            if (result != ESP_OK) fail(JOIN_FAILED, result);
            else {
                atomic_store(&failure, 0);
                atomic_store(&state, JOINED);
            }
            break;
        case ESP_ZB_ZDO_SIGNAL_LEAVE:
            if (result == ESP_OK) {
                atomic_store(&cluster_value, false);
                atomic_store(&state, READY);
            }
            break;
        default:
            break;
    }
}

static void zigbee_task(void *unused) {
    (void) unused;
    esp_zb_platform_config_t platform = {
        .radio_config = { .radio_mode = ZB_RADIO_MODE_NATIVE },
        .host_config = { .host_connection_mode = ZB_HOST_CONNECTION_MODE_NONE },
    };
    esp_err_t err = esp_zb_platform_config(&platform);
    if (err == ESP_OK) {
        const esp_zb_cfg_t config = {
            .esp_zb_role = ESP_ZB_DEVICE_TYPE_ED,
            .nwk_cfg.zed_cfg = { .ed_timeout = ESP_ZB_ED_AGING_TIMEOUT_64MIN, .keep_alive = 3000 },
        };
        esp_zb_init(&config);
        esp_zb_on_off_light_cfg_t light = ESP_ZB_DEFAULT_ON_OFF_LIGHT_CONFIG();
        esp_zb_ep_list_t *ep = esp_zb_on_off_light_ep_create(ENDPOINT, &light);
        if (!ep) err = ESP_ERR_NO_MEM;
        else {
            err = esp_zb_device_register(ep);
            if (err == ESP_OK) {
                esp_zb_core_action_handler_register(on_action);
                err = esp_zb_set_primary_network_channel_set(ESP_ZB_TRANSCEIVER_ALL_CHANNELS_MASK);
            }
            if (err == ESP_OK) err = esp_zb_start(false);
        }
    }
    if (err == ESP_OK) {
        atomic_store(&stack_active, true);
        esp_zb_scheduler_alarm(tick, 0, BOARD_TICK_MS);
        esp_zb_stack_main_loop();
        atomic_store(&stack_active, false);
        err = ESP_FAIL;
    }
    atomic_store(&join_request, false);
    fail(START_FAILED, err);
    vTaskDelete(NULL);
}

/* net(34, command, value, 0, 0), C6 only. */
int32_t crab_zigbee_call(int32_t command, int32_t value) {
    if (command == 0) {
        int expected = atomic_load(&state);
        // Only xTaskCreate failure guarantees that no Zigbee SDK resources exist.
        // A partial SDK startup requires a reboot. Never start a second stack.
        if ((expected == OFFLINE || (expected == RETRY_TASK &&
             (TickType_t)(xTaskGetTickCount() - atomic_load(&retry_tick)) >= pdMS_TO_TICKS(5000))) &&
            atomic_compare_exchange_strong(&state, &expected, STARTING)) {
            atomic_store(&failure, 0);
            if (xTaskCreate(zigbee_task, "crab-zigbee", 6144, NULL, 4, NULL) != pdPASS) {
                atomic_store(&retry_tick, xTaskGetTickCount());
                fail(atomic_fetch_add(&attempts, 1) < 2 ? RETRY_TASK : START_FAILED, ESP_ERR_NO_MEM);
            }
        }
        const int st = atomic_load(&state);
        if (value && st != START_FAILED && (st == STARTING || atomic_load(&stack_active))) {
            atomic_store(&join_request, true);
        } else if (st == START_FAILED) {
            atomic_store(&join_request, false);
        }
        return 0;
    }
    if (command == 1) return atomic_load(&state) == JOINED;
    if (command == 2) {
        const int st = atomic_load(&state);
        return st == STARTING || st == JOINING || atomic_load(&join_request);
    }
    if (command == 3) return atomic_load(&failure);
    if (command == 4) return atomic_load(&state) == JOINED && atomic_load(&cluster_value);
    if (command == 5 && atomic_load(&state) == JOINED) atomic_store(&pending_value, value != 0);
    return 0;
}
