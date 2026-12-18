#ifndef CRAB_ZB_THERMOSTAT_RULES_H
#define CRAB_ZB_THERMOSTAT_RULES_H
#include <stdint.h>
#include <stdbool.h>
enum { THERM_MIN = 700, THERM_MAX = 3000, THERM_NONE = -1, THERM_PROFILE = 32 };
static inline bool therm_mode_valid(int32_t m) { return m == 0 || m == 4; }
static inline bool therm_setpoint_valid(int32_t t) { return t >= THERM_MIN && t <= THERM_MAX; }
static inline int16_t therm_measurement(int32_t t) { return t >= -4000 && t <= 12500 ? (int16_t)t : INT16_MIN; }
#endif
