#ifndef CRAB_ZIGBEE_SENSOR_SLOTS_H
#define CRAB_ZIGBEE_SENSOR_SLOTS_H
#include <stdbool.h>
#include <stdint.h>
enum {
    SENSOR_SLOTS = 6,
    SENSOR_FIRST_EP = 11,
    SENSOR_FIRST_COMMAND = 7,
    SENSOR_MOTION_FIRST_COMMAND = 16,
    /* Temp: bits 0..1 (EP 11..12), contact: bits 2..3 (EP 13..14), motion: bits 6..7 (EP 15..16).
     * Bits 4 (temp-only) and 5 (thermostat) remain reserved for device_profile. */
    SENSOR_ALL = 0x0Fu | 0xC0u,
};
enum { SENSOR_UNSET = INT32_MIN, SENSOR_TEMP_UNKNOWN = INT16_MIN };
static inline unsigned sensor_mask_bit(unsigned slot) {
    return 1u << (slot < 4 ? slot : slot + 2);
}
static inline int32_t sensor_command_slot(int32_t command) {
    if (command >= SENSOR_FIRST_COMMAND && command < SENSOR_FIRST_COMMAND + 4)
        return command - SENSOR_FIRST_COMMAND;
    if (command >= SENSOR_MOTION_FIRST_COMMAND && command < SENSOR_MOTION_FIRST_COMMAND + 2)
        return 4 + (command - SENSOR_MOTION_FIRST_COMMAND);
    return -1;
}
static inline uint8_t sensor_endpoint(unsigned slot) { return SENSOR_FIRST_EP + slot; }
static inline bool sensor_is_contact(unsigned slot) { return slot >= 2 && slot < 4; }
static inline bool sensor_is_motion(unsigned slot) { return slot >= 4; }
static inline int32_t sensor_encoded(unsigned slot, int32_t value) {
    if (sensor_is_contact(slot) || sensor_is_motion(slot)) return value != 0;
    return value < -4000 || value > 12500 ? SENSOR_TEMP_UNKNOWN : value;
}
#endif
