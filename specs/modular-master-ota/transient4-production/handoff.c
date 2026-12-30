#include "handoff.h"
#include <string.h>
static uint64_t le(const uint8_t *p,size_t n){uint64_t x=0;for(size_t i=0;i<n;i++)x|=(uint64_t)p[i]<<(8*i);return x;}
static bool nz(const uint8_t *p,size_t n){uint8_t any=0;for(size_t i=0;i<n;i++)any|=p[i];return any!=0;}
static uint32_t crc32(const uint8_t *p,size_t n){uint32_t c=UINT32_MAX;for(size_t i=0;i<n;i++){c^=p[i];for(unsigned j=0;j<8;j++)c=(c>>1)^((0u-(c&1u))&0xedb88320u);}return ~c;}
static bool alnum(uint8_t c){return (c>='0'&&c<='9')||(c>='a'&&c<='z')||(c>='A'&&c<='Z');}
static bool version(const uint8_t *b){size_t i=0;while(i<64&&b[i]){uint8_t c=b[i++];if(!alnum(c)&&c!='.'&&c!='-'&&c!='+'&&c!='_')return false;}return i>0&&i<64&&!nz(b+i,64-i);}
static bool image(const uint8_t *b,tr4_handoff_image *out,uint32_t cap){uint32_t n=(uint32_t)le(b,4);if(!n||n>cap||n%16||!nz(b+4,32))return false;out->bytes=n;memcpy(out->sha256,b+4,32);return true;}
bool tr4_handoff_decode(const uint8_t *b,size_t n,tr4_handoff *out){
 if(!out){return false;}
 memset(out,0,sizeof(*out));
 if(!b||n!=TR4_HANDOFF_BYTES||memcmp(b,"TR4HOF1\0",8)||crc32(b,296)!=(uint32_t)le(b+296,4))return false;
 tr4_handoff t={0};t.generation=le(b+8,8);memcpy(t.id,b+16,16);memcpy(t.binding,b+32,32);
 t.boot_floor=le(b+64,8);t.clock_floor=le(b+72,8);t.old_sequence=le(b+80,8);t.old_epoch=(uint32_t)le(b+88,4);
 if(!t.generation||!nz(t.id,16)||!nz(t.binding,32)||!t.boot_floor||t.boot_floor==UINT64_MAX||t.clock_floor<1577836800ULL||t.clock_floor>=4102444800ULL||!t.old_sequence||!t.old_epoch||
 !image(b+92,&t.old,0x260000u)||!image(b+128,&t.main,0x260000u)||!image(b+164,&t.recovery,0xc0000u)||
 (!memcmp(t.old.sha256,t.main.sha256,32)&&t.old.bytes!=t.main.bytes)||!memcmp(t.old.sha256,t.recovery.sha256,32)||!memcmp(t.main.sha256,t.recovery.sha256,32)||!nz(b+200,32)||!version(b+232))return false;
 memcpy(t.config_sha256,b+200,32);memcpy(t.old_version,b+232,64);*out=t;return true;
}
bool tr4_handoff_matches_journal(const tr4_handoff *h,const tr4_journal *j){return h&&j&&h->generation==j->generation&&!memcmp(h->id,j->id,16)&&!memcmp(h->binding,j->binding,32)&&j->phase>=TR4_J_BACKUP_DURABLE&&j->phase<=TR4_J_RESTORING;}
static bool field(const uint8_t **b,size_t *n,size_t max,tr4_field *out){if(*n<2)return false;size_t len=(size_t)le(*b,2);*b+=2;*n-=2;if(!len||len>max||len>*n)return false;out->data=*b;out->len=len;*b+=len;*n-=len;return true;}
static bool dns(tr4_field f){for(size_t i=0;i<f.len;i++)if(!alnum(f.data[i])&&f.data[i]!='.'&&f.data[i]!='-')return false;return true;}
static bool pem(tr4_field f,const char *prefix){size_t n=strlen(prefix);if(f.len<n||memcmp(f.data,prefix,n))return false;for(size_t i=0;i<f.len;i++){uint8_t c=f.data[i];if(c>=127||c<9||c==11||c==12||(c>=14&&c<32))return false;}return true;}
bool tr4_provision_decode(const uint8_t *b,size_t n,const uint8_t mac[6],tr4_provision_view *out){
 if(!out){return false;}
 memset(out,0,sizeof(*out));
 if(!b||!mac||n<305||n>TR4_PROVISION_MAX||memcmp(b,"TR4PRV1\0",8)||le(b+8,4)!=n||crc32(b,n-4)!=(uint32_t)le(b+n-4,4)||memcmp(b+12,mac,6)||!nz(mac,6)||(mac[0]&1))return false;
 tr4_provision_view t={0};memcpy(t.mac,mac,6);t.port=(uint16_t)le(b+18,2);t.bootloader_bytes=(uint32_t)le(b+20,4);t.bootloader_sha256=b+24;t.authority=b+56;t.release=b+121;t.recovery=b+186;t.device_signing=b+251;
 if(!t.port||!t.bootloader_bytes||t.bootloader_bytes>0x8000u||!nz(t.bootloader_sha256,32)||t.authority[0]!=4||t.release[0]!=4||t.recovery[0]!=4||!nz(t.device_signing,32)||!memcmp(t.authority,t.release,65)||!memcmp(t.authority,t.recovery,65)||!memcmp(t.release,t.recovery,65))return false;
 const uint8_t *p=b+283;size_t left=n-287;
 if(!field(&p,&left,63,&t.host)||!field(&p,&left,63,&t.server_name)||!field(&p,&left,4096,&t.ca)||!field(&p,&left,4096,&t.cert)||!field(&p,&left,4096,&t.key)||left||
 !dns(t.host)||!dns(t.server_name)||!pem(t.ca,"-----BEGIN CERTIFICATE-----")||!pem(t.cert,"-----BEGIN CERTIFICATE-----")||!(pem(t.key,"-----BEGIN PRIVATE KEY-----")||pem(t.key,"-----BEGIN EC PRIVATE KEY-----")))return false;
 *out=t;return true;
}
