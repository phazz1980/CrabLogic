#ifndef CRAB_MQTT_PROXY_ESP_H
#define CRAB_MQTT_PROXY_ESP_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
typedef struct crmt_proxy crmt_proxy;
/* Signs an already hashed P-256 transcript with the enrolled DEVICE key. */
typedef bool (*crmt_sign)(void *ctx,const uint8_t digest[32],uint8_t sig[64]);
typedef struct {
 const char *broker,*user,*password,*board;
 uint16_t port,keepalive;
 uint8_t session[16],purpose;
 void *key_ctx;crmt_sign sign;
} crmt_proxy_config;
/* Only called from authenticated OTA worker; never from control scan.
 * Local TLS still must verify enrolled CA/certificate and hostname. */
crmt_proxy *crmt_proxy_open(const crmt_proxy_config*,uint16_t *loopback_port);
void crmt_proxy_stop(crmt_proxy*);
/* Time-only request on an already authenticated pending route. Caller MUST verify the signed statement and fresh nonce. */
bool crmt_time_request(const crmt_proxy_config*,const uint8_t board_hash[32],const uint8_t nonce[32],uint8_t proof[144],uint64_t *elapsed_ms);
#endif
