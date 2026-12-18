#include <assert.h>
#include "../thermostat_rules.h"

int main(void) {
    assert(therm_setpoint_valid(700, THERM_MIN, THERM_MAX) && therm_setpoint_valid(3000, THERM_MIN, THERM_MAX));
    assert(therm_setpoint_valid(2345, THERM_MIN, THERM_MAX));
    assert(therm_local_needs_write(2400, 2150, THERM_MIN, THERM_MAX));
    assert(!therm_local_needs_write(2400, 2400, THERM_MIN, THERM_MAX));
    assert(!therm_local_needs_write(THERM_NONE, 2150, THERM_MIN, THERM_MAX));
    assert(!therm_local_needs_write(6000, 2150, THERM_MIN, THERM_MAX));
    assert(therm_local_needs_write(6000, 2150, THERM_MIN, 6000));
    assert(!therm_setpoint_valid(699, THERM_MIN, THERM_MAX) && !therm_setpoint_valid(3001, THERM_MIN, THERM_MAX));
    assert(!therm_setpoint_valid(-32768, THERM_MIN, THERM_MAX) && !therm_setpoint_valid(65535, THERM_MIN, THERM_MAX));
    assert(!therm_setpoint_valid(6000, THERM_MIN, THERM_MAX));
    assert(therm_setpoint_valid(6000, 700, 6000) && !therm_setpoint_valid(6001, 700, 6000));
    assert(!therm_bounds_valid(6000, 500) && !therm_bounds_valid(500, 6501));
    assert(therm_raise_lower_valid(0, 2350, THERM_MIN, THERM_MAX));
    assert(therm_raise_lower_valid(2, 6000, THERM_MIN, 6000));
    assert(!therm_raise_lower_valid(0, 6000, THERM_MIN, THERM_MAX));
    assert(!therm_raise_lower_valid(1, 2350, THERM_MIN, THERM_MAX));
    assert(!therm_raise_lower_valid(3, 2350, THERM_MIN, THERM_MAX));
    assert(!therm_raise_lower_valid(0, 65535, THERM_MIN, THERM_MAX));
    assert(therm_mode_valid(0) && therm_mode_valid(4));
    assert(!therm_mode_valid(3) && !therm_mode_valid(5) && !therm_mode_valid(-1));
    assert(therm_measurement(-345) == -345 && therm_measurement(2345) == 2345);
    assert(therm_measurement(12501) == INT16_MIN && therm_measurement(-4001) == INT16_MIN);
}
