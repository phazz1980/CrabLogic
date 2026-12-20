#ifndef CRAB_MOCK_ZIGBEE_H
#define CRAB_MOCK_ZIGBEE_H
#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
typedef int esp_err_t;
enum { ESP_OK, ESP_ERR_NO_MEM, ESP_ZB_ZCL_STATUS_SUCCESS=0,
    ESP_ZB_ZCL_CLUSTER_SERVER_ROLE=1, ESP_ZB_ZCL_CLUSTER_ID_TEMP_MEASUREMENT=0x0402,
    ESP_ZB_ZCL_CLUSTER_ID_IAS_ZONE=0x0500, ESP_ZB_ZCL_CLUSTER_ID_OCCUPANCY_SENSING=0x0406,
    ESP_ZB_AF_HA_PROFILE_ID=0x0104,
    ESP_ZB_HA_TEMPERATURE_SENSOR_DEVICE_ID=0x0302, ESP_ZB_HA_IAS_ZONE_ID=0x0402,
    ESP_ZB_HA_OCCUPANCY_SENSOR_DEVICE_ID=0x0107,
    ESP_ZB_ZCL_OCCUPANCY_SENSING_OCCUPANCY_SENSOR_TYPE_PIR=0,
    ESP_ZB_ZCL_ATTR_OCCUPANCY_SENSING_OCCUPANCY_ID=0,
    ESP_ZB_ZCL_IAS_ZONE_ZONESTATE_NOT_ENROLLED=0, ESP_ZB_ZCL_IAS_ZONE_ZONESTATE_ENROLLED=1,
    ESP_ZB_ZCL_IAS_ZONE_ZONETYPE_CONTACT_SWITCH=0x0015,
    ESP_ZB_ZCL_IAS_ZONE_ZONE_STATUS_RESTORE=32, ESP_ZB_ZCL_IAS_ZONE_ZONE_STATUS_ALARM1=1,
    ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONESTATE_ID=0, ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONEID_ID=0x11,
    ESP_ZB_ZCL_ATTR_IAS_ZONE_IAS_CIE_ADDRESS_ID=0x10, ESP_ZB_ZCL_ATTR_CUSTOM_CIE_EP=0xe001,
    ESP_ZB_ZCL_ATTR_IAS_ZONE_ZONESTATUS_ID=2, ESP_ZB_ZCL_ATTR_TEMP_MEASUREMENT_VALUE_ID=0,
    ESP_ZB_APS_ADDR_MODE_64_ENDP_PRESENT=3, ESP_ZB_APS_ADDR_MODE_DST_ADDR_ENDP_NOT_PRESENT=0,
    ESP_ZB_ZCL_CMD_DIRECTION_TO_CLI=1,
};
typedef uint8_t esp_zb_ieee_addr_t[8];
typedef struct { uint8_t src_endpoint, dst_endpoint; union { esp_zb_ieee_addr_t addr_long; } dst_addr_u; } mock_cmd_t;
typedef struct { int address_mode, clusterID, direction, attributeID; mock_cmd_t zcl_basic_cmd; } esp_zb_zcl_report_attr_cmd_t;
typedef struct { int address_mode, zone_status, zone_id; mock_cmd_t zcl_basic_cmd; } esp_zb_zcl_ias_zone_status_change_notif_cmd_t;
typedef struct { void *data_p; } esp_zb_zcl_attr_t;
typedef struct { uint8_t endpoint; int app_profile_id, app_device_id; } esp_zb_endpoint_config_t;
typedef struct { int16_t measured_value, min_value, max_value; } esp_zb_temperature_meas_cluster_cfg_t;
typedef struct { uint8_t zone_state, zone_id; uint16_t zone_type, zone_status; } esp_zb_ias_zone_cluster_cfg_t;
typedef struct { uint8_t occupancy, sensor_type, sensor_type_bitmap; } esp_zb_occupancy_sensing_cluster_cfg_t;
typedef int esp_zb_attribute_list_t;
typedef int esp_zb_cluster_list_t;
typedef struct { int count; esp_zb_endpoint_config_t info[7]; } esp_zb_ep_list_t;

esp_zb_cluster_list_t *esp_zb_zcl_cluster_list_create(void);
esp_zb_attribute_list_t *esp_zb_basic_cluster_create(void *);
esp_zb_attribute_list_t *esp_zb_identify_cluster_create(void *);
esp_zb_attribute_list_t *esp_zb_temperature_meas_cluster_create(esp_zb_temperature_meas_cluster_cfg_t *);
esp_zb_attribute_list_t *esp_zb_ias_zone_cluster_create(esp_zb_ias_zone_cluster_cfg_t *);
esp_zb_attribute_list_t *esp_zb_occupancy_sensing_cluster_create(esp_zb_occupancy_sensing_cluster_cfg_t *);
#define ADD(name) esp_err_t esp_zb_cluster_list_add_ ## name ## _cluster(esp_zb_cluster_list_t *, esp_zb_attribute_list_t *, uint8_t)
ADD(basic); ADD(identify); ADD(temperature_meas); ADD(ias_zone); ADD(occupancy_sensing);
#undef ADD
esp_err_t esp_zb_ep_list_add_ep(esp_zb_ep_list_t *, esp_zb_cluster_list_t *, esp_zb_endpoint_config_t);
esp_zb_zcl_attr_t *esp_zb_zcl_get_attribute(uint8_t,int,int,int);
int esp_zb_zcl_set_attribute_val(uint8_t,int,int,int,void *,bool);
esp_err_t esp_zb_zcl_report_attr_cmd_req(esp_zb_zcl_report_attr_cmd_t *);
uint8_t esp_zb_zcl_ias_zone_status_change_notif_cmd_req(esp_zb_zcl_ias_zone_status_change_notif_cmd_t *);
#endif
