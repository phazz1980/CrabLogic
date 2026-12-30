#include "esp_grant.h"
#include "esp_random.h"
#include "esp_timer.h"
static bool nonce(void *ctx,uint8_t b[32]){
 (void)ctx;esp_fill_random(b,32);return true;
}
bool tr4_esp_grant_begin(tr4_grant_session *s,const tr4_grant_pins *p,const tr4_grant_expected *e,
 bool entropy_active,uint8_t request[188]){
 if(!entropy_active)return false;
 int64_t now=esp_timer_get_time();
 return now>=0&&tr4_grant_begin(s,p,e,(uint64_t)now,nonce,NULL,request);
}
bool tr4_esp_grant_verify(tr4_grant_session *s,const tr4_grant_pins *p,const tr4_grant_expected *e,const uint8_t *reply,size_t n){
 int64_t now=esp_timer_get_time();
 if(now<0){tr4_grant_cancel(s);return false;}
 return tr4_grant_verify(s,p,e,reply,n,(uint64_t)now);
}
