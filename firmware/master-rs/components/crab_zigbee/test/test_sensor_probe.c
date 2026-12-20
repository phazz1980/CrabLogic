#include <stdio.h>
#include <string.h>
#include "../sensor_probe.h"

static int stub, reports[6], statuses[6], measurements[6], occupancies[6];
static uint8_t state[6], id[6], cie_ep[6];
static esp_zb_ieee_addr_t cie[6];
static esp_zb_zcl_attr_t attr;
static unsigned slot(uint8_t ep) { assert(ep >= 11 && ep <= 16); return ep - 11; }
esp_zb_cluster_list_t *esp_zb_zcl_cluster_list_create(void) { return &stub; }
esp_zb_attribute_list_t *esp_zb_basic_cluster_create(void *cfg) { assert(!cfg); return &stub; }
esp_zb_attribute_list_t *esp_zb_identify_cluster_create(void *cfg) { assert(!cfg); return &stub; }
esp_zb_attribute_list_t *esp_zb_temperature_meas_cluster_create(esp_zb_temperature_meas_cluster_cfg_t *cfg) {
    assert(cfg->measured_value == INT16_MIN && cfg->min_value == -4000 && cfg->max_value == 12500);
    return &stub;
}
esp_zb_attribute_list_t *esp_zb_ias_zone_cluster_create(esp_zb_ias_zone_cluster_cfg_t *cfg) {
    assert(cfg->zone_type == 0x15 && !cfg->zone_state && cfg->zone_id == UINT8_MAX);
    return &stub;
}
esp_zb_attribute_list_t *esp_zb_occupancy_sensing_cluster_create(esp_zb_occupancy_sensing_cluster_cfg_t *cfg) {
    assert(cfg->occupancy == 0 && cfg->sensor_type == 0 && cfg->sensor_type_bitmap == 1);
    return &stub;
}
#define ADD(name) esp_err_t esp_zb_cluster_list_add_ ## name ## _cluster(esp_zb_cluster_list_t *c, esp_zb_attribute_list_t *a, uint8_t role) { \
    assert(c && a && role == ESP_ZB_ZCL_CLUSTER_SERVER_ROLE); return ESP_OK; \
}
ADD(basic) ADD(identify) ADD(temperature_meas) ADD(ias_zone) ADD(occupancy_sensing)
esp_err_t esp_zb_ep_list_add_ep(esp_zb_ep_list_t *e, esp_zb_cluster_list_t *c, esp_zb_endpoint_config_t desc) {
    assert(c && e->count < 7);
    e->info[e->count++] = desc;
    return ESP_OK;
}
esp_zb_zcl_attr_t *esp_zb_zcl_get_attribute(uint8_t ep, int cluster, int role, int key) {
    const unsigned s = slot(ep);
    assert(cluster == 0x0500 && role == 1 && s >= 2);
    switch (key) {
        case ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONESTATE_ID: attr.data_p = &state[s]; break;
        case ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONEID_ID: attr.data_p = &id[s]; break;
        case ESP_ZB_ZCL_ATTR_IAS_ZONE_IAS_CIE_ADDRESS_ID: attr.data_p = cie[s]; break;
        case ESP_ZB_ZCL_ATTR_CUSTOM_CIE_EP: attr.data_p = &cie_ep[s]; break;
        default: assert(false);
    }
    return &attr;
}
int esp_zb_zcl_set_attribute_val(uint8_t ep, int cluster, int role, int key, void *value, bool check) {
    const unsigned s = slot(ep);
    assert(role == 1 && !check);
    if (cluster == 0x0402) {
        assert(s < 2 && key == 0);
        measurements[s] = *(int16_t *)value;
    } else if (cluster == 0x0406) {
        assert(s >= 4 && s < 6 && key == 0);
        occupancies[s] = *(uint8_t *)value;
    } else {
        assert(s >= 2 && s < 4 && cluster == 0x0500 && key == 2);
        statuses[s] = *(uint16_t *)value;
    }
    return 0;
}
esp_err_t esp_zb_zcl_report_attr_cmd_req(esp_zb_zcl_report_attr_cmd_t *cmd) {
    (void)cmd;
    assert(!"temperature must not issue manual reports");
    return ESP_OK;
}
uint8_t esp_zb_zcl_ias_zone_status_change_notif_cmd_req(esp_zb_zcl_ias_zone_status_change_notif_cmd_t *cmd) {
    const unsigned s = slot(cmd->zcl_basic_cmd.src_endpoint);
    assert(s >= 2 && cmd->zone_id == id[s] && cmd->zcl_basic_cmd.dst_endpoint == cie_ep[s]);
    assert(!memcmp(cmd->zcl_basic_cmd.dst_addr_u.addr_long, cie[s], sizeof(cie[s])));
    assert(cmd->zone_status == statuses[s]);
    return (uint8_t)++reports[s];
}

int main(void) {
    esp_zb_ep_list_t eps = { .count = 1, .info[0].endpoint = 10 };
    assert(crab_sensor_add_endpoints(&eps, 0) == ESP_OK && eps.count == 1);
    esp_zb_ep_list_t subset = eps;
    assert(crab_sensor_add_endpoints(&subset, 0b0101) == ESP_OK && subset.count == 3);
    assert(subset.info[0].endpoint == 10 && subset.info[1].endpoint == 11 && subset.info[2].endpoint == 13);
    assert(crab_sensor_add_endpoints(&eps, SENSOR_ALL) == ESP_OK && eps.count == 7);
    assert(eps.info[0].endpoint == 10);
    for (unsigned s = 0; s < 6; ++s) {
        assert(eps.info[s+1].endpoint == 11+s && eps.info[s+1].app_profile_id == 0x0104);
        assert(eps.info[s+1].app_device_id == (s < 2 ? 0x0302 : s < 4 ? 0x0402 : 0x0107));
    }
    assert(sensor_command_slot(7) == 0 && sensor_command_slot(10) == 3);
    assert(sensor_command_slot(11) == -1 && sensor_command_slot(15) == -1);
    assert(sensor_command_slot(16) == 4 && sensor_command_slot(17) == 5 && sensor_command_slot(18) == -1);
    assert(crab_sensor_request(6, 1) == -1);
    crab_sensor_request(0, -401);
    crab_sensor_request(1, 13000);
    crab_sensor_request(2, 1);
    crab_sensor_request(3, 0);
    crab_sensor_request(4, 1);
    crab_sensor_request(5, 0);
    crab_sensor_tick(false, SENSOR_ALL);
    assert(measurements[0] == 0 && statuses[2] == 0 && occupancies[4] == 0);
    for (unsigned i = 0; i < 6; ++i) assert(reports[i] == 0);
    crab_sensor_tick(true, SENSOR_ALL);
    assert(measurements[0] == -401 && measurements[1] == INT16_MIN);
    assert(statuses[2] == 33 && statuses[3] == 32);
    assert(occupancies[4] == 1 && occupancies[5] == 0);
    assert(reports[0] == 0 && reports[1] == 0 && reports[2] == 0 && reports[3] == 0);
    state[2] = 1; id[2] = 3; cie[2][0] = 42; cie_ep[2] = 0;
    crab_sensor_tick(true, SENSOR_ALL);
    assert(reports[2] == 0);
    cie_ep[2] = 1;
    crab_sensor_tick(true, SENSOR_ALL);
    assert(reports[2] == 1 && reports[3] == 0);
    state[3] = 1; id[3] = 9; cie[3][0] = 43; cie_ep[3] = 2;
    crab_sensor_tick(true, SENSOR_ALL);
    assert(reports[2] == 1 && reports[3] == 1);
    crab_sensor_request(2, 0);
    crab_sensor_request(4, 0);
    crab_sensor_tick(true, SENSOR_ALL);
    assert(reports[2] == 2 && reports[3] == 1 && statuses[2] == 32 && statuses[3] == 32);
    assert(occupancies[4] == 0 && occupancies[5] == 0);
    puts("Sensor probe: distinct HA endpoints, values, occupancy, enrollment and status delivery passed");
    return 0;
}
