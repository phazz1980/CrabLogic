#include "control_tls_esp.h"
#include "esp_timer.h"
#include <string.h>
static bool live(tr4_sdk_control_tls *s){return s&&s->tls&&s->ssl&&!s->failed&&esp_timer_get_time()<s->deadline_us;}
static int tls_read(void *ctx,uint8_t *b,size_t n){tr4_sdk_control_tls *s=ctx;if(!live(s)||!b||!n)return -1;if(s->recv_close)return 0;if(n>1024)n=1024;
 int rc=mbedtls_ssl_read(s->ssl,b,n);if(rc==MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY){s->recv_close=true;return 0;}if(rc<=0||(size_t)rc>n){s->failed=true;return -1;}return rc;}
static int tls_write(void *ctx,const uint8_t *b,size_t n){tr4_sdk_control_tls *s=ctx;if(!live(s)||!b||!n||s->sent_close||s->recv_close)return -1;if(n>1024)n=1024;
 int rc=mbedtls_ssl_write(s->ssl,b,n);if(rc<=0||(size_t)rc>n){s->failed=true;return -1;}return rc;}
static bool tls_finish(void *ctx){tr4_sdk_control_tls *s=ctx;if(!live(s)||s->sent_close||mbedtls_ssl_close_notify(s->ssl)!=0){if(s)s->failed=true;return false;}s->sent_close=true;return true;}
void tr4_sdk_control_close(tr4_sdk_control_tls *s){if(!s)return;if(s->tls)esp_tls_conn_destroy(s->tls);if(s->transport_close)s->transport_close(s->transport);memset(s,0,sizeof(*s));}
static bool pem(const uint8_t *p,size_t n){return p&&n>1&&n<=16385&&p[n-1]==0&&!memchr(p,0,n-1);}
bool tr4_sdk_control_open(tr4_sdk_control_tls *s,const tr4_tls_endpoint *e,tr4_control_stream *out){
 if(!s||!out){return false;}
 memset(out,0,sizeof(*out));if(s->tls)return false;memset(s,0,sizeof(*s));
 if(!e||!e->host||!e->server_name||!e->port||!pem(e->ca,e->ca_len)||!pem(e->certificate,e->certificate_len)||!pem(e->private_key,e->key_len))return false;
 size_t n=strnlen(e->host,64),name=strnlen(e->server_name,64);if(!n||n==64||!name||name==64)return false;
 esp_tls_cfg_t cfg={0};cfg.cacert_buf=e->ca;cfg.cacert_bytes=e->ca_len;cfg.clientcert_buf=e->certificate;cfg.clientcert_bytes=e->certificate_len;cfg.clientkey_buf=e->private_key;cfg.clientkey_bytes=e->key_len;cfg.common_name=e->server_name;cfg.timeout_ms=5000;
 int64_t now=esp_timer_get_time();if(now<0||now>INT64_MAX-INT64_C(120000000))return false;s->deadline_us=now+INT64_C(120000000);
 s->tls=esp_tls_init();if(!s->tls)return false;
 if(esp_tls_conn_new_sync(e->host,(int)n,e->port,&cfg,s->tls)!=1)goto fail;
 s->ssl=esp_tls_get_ssl_context(s->tls);if(!s->ssl||mbedtls_ssl_get_verify_result(s->ssl)!=0||!live(s))goto fail;
 out->ctx=s;out->read=tls_read;out->write=tls_write;out->finish_write=tls_finish;return true;
fail:tr4_sdk_control_close(s);return false;
}
