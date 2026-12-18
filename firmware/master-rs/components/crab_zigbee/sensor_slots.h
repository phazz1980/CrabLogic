#ifndef CRAB_ZIGBEE_SENSOR_SLOTS_H
#define CRAB_ZIGBEE_SENSOR_SLOTS_H
#include <stdbool.h>
#include <stdint.h>
enum { SENSOR_SLOTS = 4, SENSOR_FIRST_EP = 11, SENSOR_FIRST_COMMAND = 7, SENSOR_ALL = (1 << SENSOR_SLOTS) - 1 };
enum { SENSOR_UNSET = INT32_MIN, SENSOR_TEMP_UNKNOWN = INT16_MIN };
static inline uint8_t sensor_endpoint(unsigned slot) { return SENSOR_FIRST_EP + slot; }
static inline bool sensor_is_contact(unsigned slot) { return slot >= 2; }
static inline int32_t sensor_encoded(unsigned slot, int32_t value) {
    if (sensor_is_contact(slot)) return value != 0;
    return value < -4000 || value > 12500 ? SENSOR_TEMP_UNKNOWN : value;
}
#endif
