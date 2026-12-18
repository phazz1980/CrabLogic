#ifndef CRAB_ZIGBEE_SENSOR_PROBE_H
#define CRAB_ZIGBEE_SENSOR_PROBE_H
#include "esp_zigbee_core.h"
#include "sensor_slots.h"
esp_err_t crab_sensor_add_endpoints(esp_zb_ep_list_t *list, unsigned mask);
void crab_sensor_tick(bool joined, unsigned mask);
int32_t crab_sensor_request(unsigned slot, int32_t value);
#endif
