#ifndef CRAB_ZB_THERMOSTAT_RULES_H
#define CRAB_ZB_THERMOSTAT_RULES_H
#include <stdint.h>
#include <stdbool.h>
enum { THERM_MIN = 700, THERM_MAX = 3000, THERM_NONE = -1, THERM_PROFILE = 32 };
static inline bool therm_mode_valid(int32_t m) { return m == 0 || m == 4; }
static inline bool therm_bounds_valid(int32_t lo, int32_t hi) { return lo >= 500 && lo <= hi && hi <= 6500; }
static inline bool therm_setpoint_valid(int32_t t, int32_t lo, int32_t hi) {
    return therm_bounds_valid(lo, hi) && t >= lo && t <= hi;
}
// Skip duplicate local writes (including a schematic echo of the last peer request).
static inline bool therm_local_needs_write(int32_t request, int32_t current, int32_t lo, int32_t hi) {
    return request != current && therm_setpoint_valid(request, lo, hi);
}
static inline int16_t therm_measurement(int32_t t) { return t >= -4000 && t <= 12500 ? (int16_t)t : INT16_MIN; }
// SDK 1.6.9 reports the absolute result after applying the delta. A heat-only
// server accepts the heat result in Heat and Both, never a Cool-only request.
static inline bool therm_raise_lower_valid(unsigned mode, int32_t heat, int32_t lo, int32_t hi) {
    return (mode == 0 || mode == 2) && therm_setpoint_valid(heat, lo, hi);
}
#endif
