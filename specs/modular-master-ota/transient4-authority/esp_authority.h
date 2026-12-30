#ifndef TR4_ESP_AUTHORITY_H
#define TR4_ESP_AUTHORITY_H
#include "authority.h"
/* The provider must originate outside replayable flash and hold serialization
   for the entire call. Neither NVS nor the journal is that provider. */
typedef struct {
 void *ctx;
 bool (*protected_anchor)(void *,uint8_t out[TR4_ANCHOR_BYTES]);
 bool (*authorize_local)(void *,const tr4_journal *,const tr4_operation *);
} tr4_protected_reader;
/* Requires provisioned provider and already initialized ota_anchor NVS.
   Read-only; no init, erase, write, key provisioning, boot selection. */
bool tr4_esp_read_authorized(const tr4_protected_reader *,const tr4_operation *,uint8_t scratch[TR4_RECORD_BYTES],tr4_journal *);
const tr4_protected_reader *tr4_esp_protected_reader(void);
#endif
