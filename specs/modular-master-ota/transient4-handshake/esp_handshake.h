#ifndef TR4_ESP_HANDSHAKE_H
#define TR4_ESP_HANDSHAKE_H
#include "handshake.h"
#include "mbedtls/pk.h"
/* Provider loans an already provisioned key; no embedded or exported scalar.
   Provider confirms fresh active hardware entropy, releases borrowed context.
   No key loading/initialization from NVS by this code. */
typedef struct {
 void *ctx;
 mbedtls_pk_context *(*borrow)(void *);
 void (*release)(void *,mbedtls_pk_context *);
 bool (*entropy_active)(void *);
} tr4_esp_signer;
bool tr4_esp_sign_digest(void *,const uint8_t digest[32],uint8_t sig[64]);
/* Untrusted-local candidate only. Caller supplies fixed scratch. NVS
   partitions must already be initialized; no writes/erase/network. */
bool tr4_esp_preflight_candidate(uint8_t scratch[TR4_RECORD_BYTES]);
#endif
