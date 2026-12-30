#include "control_wire.h"
#include <string.h>
static bool read_exact(tr4_control_stream *s,uint8_t *p,size_t n){if(!s||!s->read)return false;while(n){int r=s->read(s->ctx,p,n);if(r<=0||(size_t)r>n)return false;p+=r;n-=(size_t)r;}return true;}
static bool write_exact(tr4_control_stream *s,const uint8_t *p,size_t n){if(!s||!s->write)return false;while(n){int r=s->write(s->ctx,p,n);if(r<=0||(size_t)r>n)return false;p+=r;n-=(size_t)r;}return true;}
static bool nonzero(const uint8_t *p,size_t n){uint8_t v=0;while(n--)v|=*p++;return v!=0;}
static uint64_t le(const uint8_t *p,size_t n){uint64_t v=0;for(size_t i=0;i<n;i++)v|=(uint64_t)p[i]<<(8*i);return v;}
static void put(uint8_t *p,uint64_t v,size_t n){for(size_t i=0;i<n;i++)p[i]=(uint8_t)(v>>(8*i));}
static bool request_ok(const uint8_t r[188]){return r&&!memcmp(r,"TR4GRT1\0",8)&&r[8]>=1&&r[8]<=14&&(r[9]==1||r[9]==2)&&!nonzero(r+10,6)&&le(r+16,8)&&nonzero(r+28,16)&&le(r+140,8)&&nonzero(r+148,32);}
bool tr4_control_route(tr4_control_stream *s,uint8_t purpose){uint8_t h[9];if(purpose<1||purpose>7)return false;memcpy(h,"TR4SES1\0",8);h[8]=purpose;return write_exact(s,h,sizeof(h));}
bool tr4_control_request(tr4_control_stream *s,const uint8_t r[188],uint8_t c[32]){
 if(!c){return false;}
 memset(c,0,32);uint8_t h[41];
 if(!request_ok(r)||!write_exact(s,r,188)||!read_exact(s,h,sizeof(h))||memcmp(h,"TR4CHL1\0",8)||h[8]!=0||!nonzero(h+9,32))return false;
 memcpy(c,h+9,32);return true;
}
bool tr4_control_report(tr4_control_stream *s,const uint8_t *b,size_t n,const uint8_t sig[64]){
 uint8_t h[10];if(!b||!sig||n<TR4_DEVICE_BODY_CURRENT||n>TR4_DEVICE_BODY_MAX||memcmp(b,"TR4DEV1\0",8))return false;
 memcpy(h,"TR4PRF1\0",8);put(h+8,n,2);
 return write_exact(s,h,sizeof(h))&&write_exact(s,b,n)&&write_exact(s,sig,64);
}
bool tr4_control_result_prefix(tr4_control_stream *s,uint8_t *reply,size_t n){
 if(!reply||!n||n>TR4_CONTROL_RESULT_MAX){return false;}
 memset(reply,0,n);uint8_t h[10];
 if(!s||!s->finish_write||!s->finish_write(s->ctx)||!read_exact(s,h,sizeof(h))||memcmp(h,"TR4RES1\0",8)||le(h+8,2)!=n||!read_exact(s,reply,n)){memset(reply,0,n);return false;}return true;
}
bool tr4_control_result(tr4_control_stream *s,uint8_t *reply,size_t n){
 uint8_t extra;if(!tr4_control_result_prefix(s,reply,n))return false;
 if(s->read(s->ctx,&extra,1)!=0){memset(reply,0,n);return false;}return true;
}
bool tr4_control_commit_body(const uint8_t r[188],const tr4_anchor *a,uint8_t out[TR4_COMMIT_BODY]){
 if(!out){return false;}
 memset(out,0,TR4_COMMIT_BODY);if(!request_ok(r)||!a||(a->slot!=1&&a->slot!=2)||a->slot==r[9]||!nonzero(a->sha256,32))return false;
 uint64_t gen=le(r+16,8);uint32_t rev=(uint32_t)le(r+24,4);
 bool same=gen==a->generation&&rev!=UINT32_MAX&&a->revision==rev+1;
 bool next=gen!=UINT64_MAX&&a->generation==gen+1&&a->revision==0;
 if(!same&&!next)return false;
 memcpy(out,"TR4ACK1\0",8);if(!tr4_sha256(r,188,out+8)){memset(out,0,TR4_COMMIT_BODY);return false;}
 out[40]=a->slot;put(out+48,a->generation,8);put(out+56,a->revision,4);memcpy(out+64,a->sha256,32);return true;
}
bool tr4_control_verify_commit(const uint8_t r[188],const tr4_anchor *a,const uint8_t key[65],const uint8_t *reply,size_t n){
 uint8_t expected[TR4_COMMIT_BODY],hash[32];return key&&reply&&n==TR4_COMMIT_BYTES&&tr4_control_commit_body(r,a,expected)&&!memcmp(reply,expected,sizeof(expected))&&tr4_sha256(expected,sizeof(expected),hash)&&tr4_verify_p256(key,hash,reply+sizeof(expected));
}
