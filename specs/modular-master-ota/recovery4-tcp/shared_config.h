/* Device-local CRC1 NVS read format. Secrets must never be logged/exported. */
#ifndef CRAB_SHARED_CONFIG_H
#define CRAB_SHARED_CONFIG_H
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#define CRAB_CONFIG_MAX_BLOB 512
typedef struct {
    bool wifi_complete,mqtt_complete;
    uint8_t wifi_mode,prefix,mqtt_network,mqtt_slots;
    uint16_t mqtt_port;
    uint32_t mqtt_keep_alive;
    uint8_t ip[4],gateway[4];
    char ssid[33],password[65],ap_ssid[33],ap_password[65],
         broker[65],client_id[65],user[65],mqtt_password[65];
} crab_shared_config;
bool crab_config_decode(const uint8_t *bytes,size_t size,crab_shared_config *out);
#ifdef ESP_PLATFORM
/* Default NVS partition, read-only, no erase/reinitialize on error. */
bool crab_config_load(crab_shared_config *out);
#endif
#endif
