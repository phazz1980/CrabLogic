#ifndef TR4_CONTROL_TLS_ESP_H
#define TR4_CONTROL_TLS_ESP_H
#include "control_wire.h"
#include "esp_tls.h"
#include "mbedtls/ssl.h"
typedef struct {
 const char *host,*server_name;uint16_t port;
 const uint8_t *ca,*certificate,*private_key;size_t ca_len,certificate_len,key_len;
} tr4_tls_endpoint;
typedef struct {
 esp_tls_t *tls;mbedtls_ssl_context *ssl;int64_t deadline_us;
 bool failed,sent_close,recv_close;
 void *transport;void (*transport_close)(void *);
} tr4_sdk_control_tls;
/* Context must be zero-initialized, then closed before reuse.
   Explicit provisioned client cert/CA and hostname. Actual local observer
   and pinned authority grant signature remain required independently. */
bool tr4_sdk_control_open(tr4_sdk_control_tls *,const tr4_tls_endpoint *,tr4_control_stream *);
void tr4_sdk_control_close(tr4_sdk_control_tls *);
#endif
