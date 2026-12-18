#include <assert.h>
#include "../thermostat_rules.h"

int main(void) {
    assert(therm_setpoint_valid(700) && therm_setpoint_valid(3000));
    assert(therm_setpoint_valid(2345));
    assert(!therm_setpoint_valid(699) && !therm_setpoint_valid(3001));
    assert(!therm_setpoint_valid(-32768) && !therm_setpoint_valid(65535));
    assert(therm_mode_valid(0) && therm_mode_valid(4));
    assert(!therm_mode_valid(3) && !therm_mode_valid(5) && !therm_mode_valid(-1));
    assert(therm_measurement(-345) == -345 && therm_measurement(2345) == 2345);
    assert(therm_measurement(12501) == INT16_MIN && therm_measurement(-4001) == INT16_MIN);
}
