/* Experimental descriptors; not validated on Yandex Station Midi. */
#include "sensor_probe.h"
#include <stdatomic.h>
#include <string.h>
#include "esp_zigbee_attribute.h"
#include "esp_zigbee_cluster.h"
#include "esp_zigbee_endpoint.h"
#include "ha/esp_zigbee_ha_standard.h"

static atomic_int desired[SENSOR_SLOTS] = {
    SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET
};
static int32_t applied[SENSOR_SLOTS] = {
    SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET, SENSOR_UNSET
};
static bool was_joined;
static bool presented[SENSOR_SLOTS];
static uint8_t last_zone_id[SENSOR_SLOTS];

int32_t crab_sensor_request(unsigned slot, int32_t value) {
    if (slot >= SENSOR_SLOTS) return -1;
    atomic_store_explicit(&desired[slot], sensor_encoded(slot, value), memory_order_relaxed);
    return 0;
}

#define ADD_ATTRS(add, attrs) do { \
    esp_zb_attribute_list_t *a = (attrs); \
    if (!a) return ESP_ERR_NO_MEM; \
    esp_err_t err = add(clusters, a, ESP_ZB_ZCL_CLUSTER_SERVER_ROLE); \
    if (err != ESP_OK) return err; \
} while (0)

static esp_err_t add_one(esp_zb_ep_list_t *list, unsigned slot) {
    esp_zb_cluster_list_t *clusters = esp_zb_zcl_cluster_list_create();
    if (!clusters) return ESP_ERR_NO_MEM;
    ADD_ATTRS(esp_zb_cluster_list_add_basic_cluster, esp_zb_basic_cluster_create(NULL));
    ADD_ATTRS(esp_zb_cluster_list_add_identify_cluster, esp_zb_identify_cluster_create(NULL));
    if (sensor_is_motion(slot)) {
        esp_zb_occupancy_sensing_cluster_cfg_t cfg = {
            .occupancy = 0,
            .sensor_type = ESP_ZB_ZCL_OCCUPANCY_SENSING_OCCUPANCY_SENSOR_TYPE_PIR,
            .sensor_type_bitmap = (1u << ESP_ZB_ZCL_OCCUPANCY_SENSING_OCCUPANCY_SENSOR_TYPE_PIR),
        };
        ADD_ATTRS(esp_zb_cluster_list_add_occupancy_sensing_cluster,
                  esp_zb_occupancy_sensing_cluster_create(&cfg));
    } else if (sensor_is_contact(slot)) {
        esp_zb_ias_zone_cluster_cfg_t cfg = {
            .zone_state = ESP_ZB_ZCL_IAS_ZONE_ZONESTATE_NOT_ENROLLED,
            .zone_type = ESP_ZB_ZCL_IAS_ZONE_ZONETYPE_CONTACT_SWITCH,
            .zone_status = ESP_ZB_ZCL_IAS_ZONE_ZONE_STATUS_RESTORE,
            .zone_id = UINT8_MAX,
        };
        ADD_ATTRS(esp_zb_cluster_list_add_ias_zone_cluster, esp_zb_ias_zone_cluster_create(&cfg));
    } else {
        esp_zb_temperature_meas_cluster_cfg_t cfg = {
            .measured_value = SENSOR_TEMP_UNKNOWN, .min_value = -4000, .max_value = 12500,
        };
        ADD_ATTRS(esp_zb_cluster_list_add_temperature_meas_cluster,
                  esp_zb_temperature_meas_cluster_create(&cfg));
    }
    const uint16_t device_id = sensor_is_motion(slot)
        ? ESP_ZB_HA_OCCUPANCY_SENSOR_DEVICE_ID
        : sensor_is_contact(slot) ? ESP_ZB_HA_IAS_ZONE_ID : ESP_ZB_HA_TEMPERATURE_SENSOR_DEVICE_ID;
    return esp_zb_ep_list_add_ep(list, clusters, (esp_zb_endpoint_config_t){
        .endpoint = sensor_endpoint(slot), .app_profile_id = ESP_ZB_AF_HA_PROFILE_ID,
        .app_device_id = device_id,
    });
}

esp_err_t crab_sensor_add_endpoints(esp_zb_ep_list_t *list, unsigned mask) {
    for (unsigned slot = 0; slot < SENSOR_SLOTS; ++slot) {
        if (!(mask & sensor_mask_bit(slot))) continue;
        esp_err_t err = add_one(list, slot);
        if (err != ESP_OK) return err;
    }
    return ESP_OK;
}

static const void *ias_attr(uint8_t ep, uint16_t attr_id) {
    esp_zb_zcl_attr_t *attr = esp_zb_zcl_get_attribute(ep, ESP_ZB_ZCL_CLUSTER_ID_IAS_ZONE,
                                                       ESP_ZB_ZCL_CLUSTER_SERVER_ROLE, attr_id);
    return attr ? attr->data_p : NULL;
}

static bool notify_contact(unsigned slot, uint16_t status, bool changed) {
    const uint8_t ep = sensor_endpoint(slot);
    // Commissioning belongs to the SDK/CIE. Do not invent a zone ID or address.
    const uint8_t *state = ias_attr(ep, ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONESTATE_ID);
    const uint8_t *id = ias_attr(ep, ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONEID_ID);
    const uint8_t *cie = ias_attr(ep, ESP_ZB_ZCL_ATTR_IAS_ZONE_IAS_CIE_ADDRESS_ID);
    if (!state || *state != ESP_ZB_ZCL_IAS_ZONE_ZONESTATE_ENROLLED || !id || *id == UINT8_MAX || !cie) {
        return false;
    }
    unsigned nonzero = 0, nonff = 0;
    for (unsigned i = 0; i < sizeof(esp_zb_ieee_addr_t); ++i) {
        nonzero |= cie[i];
        nonff |= cie[i] ^ UINT8_MAX;
    }
    if (!nonzero || !nonff) return false;
    if (!changed && presented[slot] && last_zone_id[slot] == *id) return true;
    const uint8_t *cie_ep = ias_attr(ep, ESP_ZB_ZCL_ATTR_CUSTOM_CIE_EP);
    if (!cie_ep || *cie_ep == 0 || *cie_ep > 240) return false;
    esp_zb_zcl_ias_zone_status_change_notif_cmd_t cmd = {
        .address_mode = ESP_ZB_APS_ADDR_MODE_64_ENDP_PRESENT,
        .zcl_basic_cmd.src_endpoint = ep,
        .zcl_basic_cmd.dst_endpoint = *cie_ep,
        .zone_status = status, .zone_id = *id,
    };
    memcpy(cmd.zcl_basic_cmd.dst_addr_u.addr_long, cie, sizeof(esp_zb_ieee_addr_t));
    // Submission to SDK, not an acknowledgement from the coordinator.
    esp_zb_zcl_ias_zone_status_change_notif_cmd_req(&cmd);
    last_zone_id[slot] = *id;
    return true;
}

// Called only by the Zigbee task, once per firmware tick (~100 ms).
void crab_sensor_tick(bool joined, unsigned mask) {
    if (!joined) {
        was_joined = false;
        return;
    }
    for (unsigned slot = 0; slot < SENSOR_SLOTS; ++slot) {
        if (!(mask & sensor_mask_bit(slot))) continue;
        if (!was_joined) presented[slot] = false;
        const int32_t pending = atomic_load_explicit(&desired[slot], memory_order_relaxed);
        if (pending == SENSOR_UNSET) continue;
        const bool changed = applied[slot] != pending;
        const uint8_t ep = sensor_endpoint(slot);
        if (sensor_is_motion(slot)) {
            if (changed) {
                uint8_t occupied = pending != 0 ? 1 : 0;
                if (esp_zb_zcl_set_attribute_val(ep, ESP_ZB_ZCL_CLUSTER_ID_OCCUPANCY_SENSING,
                        ESP_ZB_ZCL_CLUSTER_SERVER_ROLE, ESP_ZB_ZCL_ATTR_OCCUPANCY_SENSING_OCCUPANCY_ID,
                        &occupied, false) != ESP_ZB_ZCL_STATUS_SUCCESS) continue;
                applied[slot] = pending;
            }
        } else if (sensor_is_contact(slot)) {
            uint16_t status = ESP_ZB_ZCL_IAS_ZONE_ZONE_STATUS_RESTORE;
            if (pending) status |= ESP_ZB_ZCL_IAS_ZONE_ZONE_STATUS_ALARM1;
            if (changed && esp_zb_zcl_set_attribute_val(ep, ESP_ZB_ZCL_CLUSTER_ID_IAS_ZONE,
                    ESP_ZB_ZCL_CLUSTER_SERVER_ROLE, ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONESTATUS_ID,
                    &status, false) != ESP_ZB_ZCL_STATUS_SUCCESS) continue;
            applied[slot] = pending;
            presented[slot] = joined && notify_contact(slot, status, changed);
        } else if (changed) {
            // Only update the server attribute. The SDK owns reports configured/bound
            // by the coordinator; the direct report API can assert in SDK 1.6.9.
            int16_t value = (int16_t)pending;
            if (esp_zb_zcl_set_attribute_val(ep, ESP_ZB_ZCL_CLUSTER_ID_TEMP_MEASUREMENT,
                    ESP_ZB_ZCL_CLUSTER_SERVER_ROLE, ESP_ZB_ZCL_ATTR_TEMP_MEASUREMENT_VALUE_ID,
                    &value, false) != ESP_ZB_ZCL_STATUS_SUCCESS) continue;
            applied[slot] = pending;
        }
    }
    was_joined = joined;
}
