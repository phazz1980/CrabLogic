#ifndef TR4_GRANT_H
#define TR4_GRANT_H
#include "authority.h"
#include "manifest.h"
#define TR4_GRANT_BODY 188u
#define TR4_GRANT_BYTES 252u
#define TR4_GRANT_NONCE 32u
#define TR4_GRANT_TTL_US UINT64_C(30000000)
typedef enum {
 TR4_GRANT_READ=1,TR4_GRANT_MAIN_WRITE=2,TR4_GRANT_MAIN_STAGED=3,
 TR4_GRANT_MAIN_TRIAL=4,TR4_GRANT_SELECT_MAIN=5,TR4_GRANT_MAIN_CONFIRM=6,
 TR4_GRANT_BACKUP_DURABLE=7,TR4_GRANT_RECOVERY_OWN=8,TR4_GRANT_RECOVERY_STAGE=9,
 TR4_GRANT_SELECT_RECOVERY=10,TR4_GRANT_RECOVERY_CONFIRM=11,
 TR4_GRANT_HANDOFF=12,TR4_GRANT_RESTORE_OWN=13,TR4_GRANT_RESTORE_COMPLETE=14
} tr4_grant_op;
typedef struct {
 /* Device-provisioned roles; not obtained from request/reply or flash
    under unauthenticated control. Authority cannot equal image roles. */
 uint8_t authority[65],main[65],recovery[65];
 uint8_t board_hash[32];
} tr4_grant_pins;
typedef struct {
 tr4_grant_op op;tr4_anchor anchor;tr4_operation operation;
} tr4_grant_expected;
typedef struct {
 /* RAM only. Single owner under same provider lock; do not copy, persist,
    reuse or restore it. Boot reset invalidates all pending challenges. */
 bool active;
 uint64_t created_us,deadline_us;
 uint8_t body[TR4_GRANT_BODY];
 uint8_t authority[65];
 tr4_jphase phase;
 uint8_t previous_nonce[TR4_GRANT_NONCE];
} tr4_grant_session;
typedef bool (*tr4_nonce_source)(void *,uint8_t out[TR4_GRANT_NONCE]);
/* Initialized session starts all zero. begin refuses replacement of an
   outstanding challenge. Cancel on timeout, discontinuity or reset.
   local monotonic clock and nonce source must be trusted, entropy live. */
bool tr4_grant_begin(tr4_grant_session *,const tr4_grant_pins *,const tr4_grant_expected *,
    uint64_t now_us,tr4_nonce_source,void *,uint8_t request[TR4_GRANT_BODY]);
/* Verifies exact original bytes and signature with locally pinned role.
   An attempt consumes the challenge even on malformed input or wrong key.
   Success is permission for one named operation, never durable CAS proof.
   Fresh current local state is checked during verify; caller holds the lock through the authorized operation. */
bool tr4_grant_verify(tr4_grant_session *,const tr4_grant_pins *,const tr4_grant_expected *,const uint8_t *reply,size_t n,uint64_t now_us);
void tr4_grant_cancel(tr4_grant_session *);
#endif
