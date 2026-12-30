#ifndef TR4_HANDSHAKE_H
#define TR4_HANDSHAKE_H
#include "grant.h"
#include "provider.h"
#define TR4_DEVICE_BODY_MAX 473u
#define TR4_DEVICE_BODY_CURRENT 304u
typedef struct {uint32_t bytes;uint8_t sha256[32];} tr4_attest_image;
typedef struct {
 tr4_attest_image recovery_image;
 uint8_t running,selected; /* app slots A=1, B=2 */
 bool confirmed,maintenance,authenticated,core,components;
} tr4_attest_observation;
typedef enum {TR4_PREP_NONE=0,TR4_PREP_WRITE=2,TR4_PREP_STAGED=3,TR4_PREP_TRIAL=4,TR4_PREP_CONFIRM=5,TR4_PREP_BACKUP=6,TR4_PREP_OWN=7,TR4_PREP_REC_STAGED=8,TR4_PREP_REC_CONFIRM=9,TR4_PREP_HANDOFF=10,TR4_PREP_RESTORE_OWN=11,TR4_PREP_RESTORE_COMPLETE=12} tr4_prepared_kind;
typedef struct {
 tr4_anchor anchor;
 uint64_t generation;uint32_t revision;uint8_t id[16];
 tr4_prepared_kind kind;
 tr4_attest_image image,backup;
 uint64_t sequence;uint32_t security_epoch;
 uint64_t boot_id;uint8_t running,selected;bool confirmed;
} tr4_prepared;
typedef struct {
 tr4_grant_pins pins;tr4_grant_expected expected;
 uint8_t device_public_key[65];
 tr4_attest_observation observation;
} tr4_handshake_state;
typedef bool (*tr4_sign_digest)(void *,const uint8_t digest[32],uint8_t sig[64]);
/* Encode exact Rust AuthenticatedDevice::signing_bytes. No side effects;
   prepared evidence must be supplied by independently trusted readback
   (no prepared evidence in read-only handshake). Output zero on failure. */
bool tr4_device_body(const tr4_handshake_state *,const uint8_t request[188],const uint8_t challenge[32],
    const tr4_prepared *,uint8_t body[TR4_DEVICE_BODY_MAX],size_t *len);
bool tr4_device_sign(const tr4_handshake_state *,const uint8_t request[188],const uint8_t challenge[32],const tr4_prepared *,
    tr4_sign_digest,void *,uint8_t body[TR4_DEVICE_BODY_MAX],size_t *len,uint8_t sig[64]);
typedef struct {
 // Transport must be independently authenticated to the pinned authority;
 // bounded calls, no implicit reconnect/retry/credential export.
 bool (*authenticated_authority)(void *,const uint8_t authority[65]);
 bool (*challenge)(void *,const uint8_t request[188],uint8_t challenge[32],size_t *n);
 bool (*report)(void *,const uint8_t *body,size_t n,const uint8_t sig[64],uint8_t reply[252],size_t *reply_len,bool *frame_end);
} tr4_handshake_io;
typedef struct {
 // Trusted local observer obtains real current state, measurement and rights;
 // not network-provided. Exclusive provider lock across full exchange.
 bool (*observe)(void *,tr4_handshake_state *);
 tr4_nonce_source nonce;
 bool (*clock_us)(void *,uint64_t *);
 tr4_sign_digest sign;
} tr4_handshake_local;
typedef struct {
 tr4_grant_session grant;
 uint8_t previous_challenge[32];
} tr4_handshake_session;
/* No prepared/mutation path. A grant is one permission for exact operation,
   not CAS evidence. Caller holds the lock through consumption of result. */
bool tr4_handshake(tr4_handshake_session *,const tr4_handshake_io *,void *,
    const tr4_handshake_local *,void *,tr4_grant_op wanted,tr4_handshake_state *out);
/* Adapter compatible with existing receiver's provider interface.
   Read only: returns snapshot after Current handshake + local read proof;
   endpoint and every mutation intentionally deny until durable CAS exists. */
typedef struct {
 tr4_handshake_session handshake;
 const tr4_handshake_io *io;void *ioctx;
 const tr4_handshake_local *local;void *localctx;
 bool (*snapshot)(void *,const tr4_handshake_state *,tr4_rx_snapshot *);
 bool (*local_preflight)(void *); /* geometry/NVS/confirmed ota_1/phase; no network */
 bool preflight_ok,post_connected;
} tr4_handshake_provider;
bool tr4_handshake_provider_preflight(tr4_handshake_provider *);
// Explicitly call after local preflight and external transport connection.
bool tr4_handshake_provider_post_connect(tr4_handshake_provider *);
bool tr4_handshake_provider_init(tr4_handshake_provider *,tr4_device_provider *);
#endif
