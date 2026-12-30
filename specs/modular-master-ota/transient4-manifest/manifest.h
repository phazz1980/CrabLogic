#ifndef TR4_MANIFEST_H
#define TR4_MANIFEST_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#define TR4_MANIFEST_MAX (32u*1024u)
#define TR4_NAME_MAX 64u
#define TR4_LAYOUT "transient4-v1"
#define TR4_MAIN_OFFSET 0x10000u
#define TR4_MAIN_BYTES 0x260000u
#define TR4_REC_OFFSET 0x270000u
#define TR4_REC_BYTES 0xc0000u
#define TR4_FLASH_BYTES 0x400000u

typedef struct {
    char version[65],build_id[65],file[65];
    uint32_t abi,service_abi,size;
    uint8_t digest[32];
} tr4_core;
typedef struct {
    char release[65],chip[65],cpu[65],layout[65],profile[65],runtime[65],key_id[65];
    uint64_t sequence;
    uint32_t epoch,flash_min;
    tr4_core core;
} tr4_manifest;
typedef struct {
    /* Independently pinned local trust role; never load IDs/keys from wire. */
    char id[65];
    uint8_t public_key[65]; /* uncompressed SEC1 P-256 */
} tr4_key;
typedef struct {
    uint32_t abi_min,abi_max,service_abi;
} tr4_installed;
typedef struct {
    /* Trusted local original inventory and durable authorization, NOT
       caller/network assertions. This pure checkpoint cannot establish trust. */
    char board[65],chip[65],cpu[65],profile[65],runtime[65],base_version[65];
    uint8_t base_digest[32],expected_binding[32];
    uint64_t base_sequence;
    uint32_t base_epoch,flash_bytes,main_offset,main_bytes,rec_offset,rec_bytes;
    uint32_t metadata_required,metadata_free;
    bool authenticated,core_right,components_right,base_valid;
    size_t installed_count;
    tr4_installed installed[64];
    tr4_key main_key,rec_key;
} tr4_policy;
typedef struct {
    tr4_manifest main_manifest,rec_manifest;
    uint8_t binding[32];
} tr4_plan;
/* Unauthenticated data parsing only, not authorization. */
bool tr4_parse(const uint8_t *bytes,size_t n,tr4_manifest *out);
/* Authenticates exact original bytes, two independent role keys, trusted
   base and durable expected binding. Output zeroed on any failure. */
bool tr4_authorize_pair(const tr4_policy *policy,
    const uint8_t *main_bytes,size_t main_len,const uint8_t *main_sig,size_t main_sig_len,
    const uint8_t *rec_bytes,size_t rec_len,const uint8_t *rec_sig,size_t rec_sig_len,
    tr4_plan *out);
bool tr4_image_matches(const tr4_core *core,const uint8_t *image,size_t size);
bool tr4_sha256(const uint8_t *data,size_t len,uint8_t out[32]);
bool tr4_verify_p256(const uint8_t key[65],const uint8_t hash[32],const uint8_t sig[64]);
#endif
