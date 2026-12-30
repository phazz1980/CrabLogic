#ifndef TR4_PRODUCTION_HANDOFF_H
#define TR4_PRODUCTION_HANDOFF_H
#include "authority.h"
#define TR4_HANDOFF_BYTES 300u
#define TR4_PROVISION_MAX 8192u
/* No credentials are copied to the handoff. This record must be matched to
   the independently authenticated journal, verified signed plan and image. */
typedef struct { uint32_t bytes; uint8_t sha256[32]; } tr4_handoff_image;
typedef struct {
 uint64_t generation,boot_floor,clock_floor,old_sequence;
 uint32_t old_epoch;
 uint8_t id[16],binding[32],config_sha256[32];
 tr4_handoff_image old,main,recovery;
 char old_version[64];
} tr4_handoff;
bool tr4_handoff_decode(const uint8_t *,size_t,tr4_handoff *);
bool tr4_handoff_matches_journal(const tr4_handoff *,const tr4_journal *);
/* Views into an owned zeroizable blob; never persist or log these views.
   The actual provider must validate P-256 keys, derive the device public
   key, verify the pinned bootloader and use mTLS. CRC alone is not trust. */
typedef struct {const uint8_t *data;size_t len;} tr4_field;
typedef struct {
 uint8_t mac[6];uint16_t port;uint32_t bootloader_bytes;
 const uint8_t *bootloader_sha256,*authority,*release,*recovery,*device_signing;
 tr4_field host,server_name,ca,cert,key;
} tr4_provision_view;
bool tr4_provision_decode(const uint8_t *,size_t,const uint8_t actual_mac[6],tr4_provision_view *);
#endif
