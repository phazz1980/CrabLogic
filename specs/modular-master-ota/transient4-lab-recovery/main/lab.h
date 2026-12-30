#ifndef TR4_LAB_PROVIDER_H
#define TR4_LAB_PROVIDER_H
#include "handshake.h"
#include "esp_handshake.h"
#include "esp_partition.h"
#include "mbedtls/pk.h"
#ifndef TR4_MTLS_RECOVERY
#define TR4_MTLS_RECOVERY 0
#endif
#if TR4_MTLS_RECOVERY
#include "control_tls_esp.h"
#endif
#ifndef TR4_PRODUCTION_RECOVERY
#define TR4_PRODUCTION_RECOVERY 0
#endif
#if TR4_PRODUCTION_RECOVERY
#if !TR4_MTLS_RECOVERY
#error Production recovery requires mTLS
#endif
#include "handoff.h"
#endif
typedef struct {
 char board[65],base_version[65];
#if TR4_PRODUCTION_RECOVERY
 char address[64];tr4_handoff handoff;
#else
 char address[16];
#endif
 tr4_grant_pins pins;uint8_t device_public[65],base_digest[32];
 uint64_t base_sequence,boot_floor,boot;
 uint32_t base_epoch;uint16_t port;
 tr4_attest_image recovery,main,old_image;
 mbedtls_pk_context device_key;
 tr4_grant_session grant;uint8_t prior_challenge[32];
 bool radio,network,initialized,main_confirmation,old_main;
#if TR4_MTLS_RECOVERY
 uint8_t *tls_ca,*tls_certificate,*tls_key;size_t tls_ca_len,tls_certificate_len,tls_key_len;
 char tls_name[64];tr4_sdk_control_tls transfer_tls;tr4_control_stream transfer_stream;
#endif
 uint8_t scratch[4096],prepared[4096];
} tr4_lab;
bool tr4_lab_seed(tr4_lab *);
#if TR4_MQTT_TRANSPORT && TR4_PRODUCTION_RECOVERY
int tr4_lab_mqtt_session(tr4_lab *,uint8_t session[16]);
#endif
bool tr4_lab_boot(tr4_lab *);
/* New main only, after independent B health/SDK confirmation. */
bool tr4_lab_main_boot(tr4_lab *,uint64_t boot);
bool tr4_lab_confirm_main(tr4_lab *);
bool tr4_lab_reclaim(tr4_lab *);
bool tr4_lab_fault_reset(uint8_t bit);
bool tr4_lab_old_boot(tr4_lab *);
bool tr4_lab_stage1(tr4_lab *);
bool tr4_lab_recovery_ready(tr4_lab *);
void tr4_lab_close(tr4_lab *);
bool tr4_lab_provider_init(tr4_lab *,tr4_device_provider *);
int tr4_lab_open_transfer(tr4_lab *);
#if TR4_MTLS_RECOVERY
bool tr4_lab_open_tls_transfer(tr4_lab *,tr4_control_stream **);
#endif
 bool tr4_lab_reconcile(tr4_lab *);
 // return 1 selected main, 0 normal transfer needed, -1 fail closed
 int tr4_lab_resume(tr4_lab *);
#endif
