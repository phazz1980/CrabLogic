#ifndef TR4_AUTHORITY_H
#define TR4_AUTHORITY_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#define TR4_ANCHOR_BYTES 56u
#define TR4_RECORD_BYTES 4096u
typedef enum {
 TR4_J_PREPARED,TR4_J_BACKUP_DURABLE,TR4_J_RECOVERY_OWNED,TR4_J_RECOVERY_STAGED,
 TR4_J_RECOVERY_READY,TR4_J_MAIN_WRITING,TR4_J_MAIN_STAGED,TR4_J_MAIN_TRIAL,
 TR4_J_MAIN_CONFIRMED,TR4_J_HANDOFF,TR4_J_RESTORING,TR4_J_COMPLETE,
 TR4_J_ABORT_HANDOFF,TR4_J_ABORT_RESTORING,TR4_J_ABORTED
} tr4_jphase;
typedef struct {uint8_t slot;uint64_t generation;uint32_t revision;uint8_t sha256[32];} tr4_anchor;
typedef struct {
 uint64_t generation,boot_id;uint32_t revision,backup_bytes;
 uint8_t id[16],binding[32],backup_sha256[32];tr4_jphase phase;
} tr4_journal;
typedef struct {
 uint64_t generation,journal_boot_id,local_boot_id;uint32_t revision;
 uint8_t id[16],binding[32];tr4_jphase phase;
} tr4_operation;
/* The independent protected backend supplies the exact current authenticated
   anchor and an operation authorization bound to current local boot, not
   host-provided claims. All calls under its exclusive lock. */
typedef struct {
 bool (*protected_anchor)(void *,uint8_t out[TR4_ANCHOR_BYTES]);
 bool (*mirror_anchor)(void *,uint8_t out[TR4_ANCHOR_BYTES]);
 bool (*read_sector)(void *,uint8_t slot,size_t offset,uint8_t *out,size_t bytes);
 bool (*authorize_local)(void *,const tr4_journal *,const tr4_operation *);
} tr4_authority_io;
bool tr4_decode_anchor(const uint8_t *,size_t,tr4_anchor *);
bool tr4_decode_record(const uint8_t *,size_t,const tr4_anchor *,tr4_journal *);
/* A trusted Empty never authorizes a record. No fallback to other slot.
   On failure out is zeroed and must not be used. Scratch is exactly 4096 B. */
bool tr4_read_authorized(const tr4_authority_io *,void *,const tr4_operation *,uint8_t scratch[TR4_RECORD_BYTES],tr4_journal *);
#endif
