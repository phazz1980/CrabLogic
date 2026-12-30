#ifndef TR4_DEVICE_PROVIDER_H
#define TR4_DEVICE_PROVIDER_H
#include "receiver.h"
/* Real local trusted backend required; the linked checkpoint provider
   returns NULL and contains no test credentials/keys or authority. */
typedef struct {
    void *ctx;
    bool (*endpoint)(void *ctx,char ipv4[16],uint16_t *port);
    bool (*load)(void *ctx,tr4_rx_snapshot *out);
    bool (*authorize_write)(void *ctx,const tr4_transaction *,const tr4_plan *,tr4_transaction *);
    bool (*record_staged)(void *ctx,const tr4_transaction *,const tr4_plan *,tr4_transaction *);
    bool (*permit_trial)(void *ctx,const tr4_transaction *,const tr4_plan *,tr4_transaction *);
    bool (*confirm_trial)(void *ctx,const tr4_transaction *,const tr4_plan *);
} tr4_device_provider;
const tr4_device_provider *tr4_device_trusted_provider(void);
#endif
