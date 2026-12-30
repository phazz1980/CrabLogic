#pragma once
#include "lab.h"
bool tr4_time_ready(const tr4_lab *lab);
bool tr4_time_bootstrap(const tr4_lab *lab);
#if TR4_MQTT_TRANSPORT && TR4_PRODUCTION_RECOVERY
#include "shared_config.h"
bool tr4_time_mqtt(const tr4_lab*,const crab_shared_config*,const uint8_t session[16]);
#endif
