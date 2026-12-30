#include "lab.h"
#include "journal.h"
#include "esp_mac.h"
#include "esp_ota_ops.h"
#include "esp_image_format.h"
#include "esp_flash.h"
#include "esp_timer.h"
#include "esp_system.h"
#include "esp_random.h"
#include "esp_rom_crc.h"
#include "nvs.h"
#include "nvs_flash.h"
#include "mbedtls/ecp.h"
#include "hash_stream.h"
#include "lwip/sockets.h"
#include "lwip/inet.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <fcntl.h>
#include <errno.h>
#include <unistd.h>
#include <inttypes.h>
#if TR4_MTLS_RECOVERY
#include <sys/time.h>
#endif
static const char *TAG="transient4-lab";
#include "esp_log.h"
#if TR4_PRODUCTION_RECOVERY
#include "bootloader_random.h"
#define OTA_BOOT_NS "ota_ctrl"
#define MAIN_KEY_ID "crab-main"
#define REC_KEY_ID "crab-recovery"
#else
#define OTA_BOOT_NS "tr4lab"
#define MAIN_KEY_ID "lab-main"
#define REC_KEY_ID "lab-recovery"
#endif
static uint64_t le(const uint8_t *p,size_t n){uint64_t x=0;for(size_t i=0;i<n;i++)x|=(uint64_t)p[i]<<(8*i);return x;}
static void put(uint8_t *p,uint64_t x,size_t n){for(size_t i=0;i<n;i++){p[i]=(uint8_t)x;x>>=8;}}
static void wipe(void *ptr,size_t n){volatile uint8_t *p=ptr;while(n--)*p++=0;}
static bool nz(const uint8_t *p,size_t n){uint8_t x=0;for(size_t i=0;i<n;i++)x|=p[i];return x!=0;}
#if !TR4_PRODUCTION_RECOVERY
static bool text(const uint8_t *p,size_t n){
 const uint8_t *end=memchr(p,0,n);if(!end||end==p)return false;
 for(const uint8_t *q=p;q<end;q++)if(*q<33||*q>126)return false;
 return !nz(end,n-(size_t)(end-p));
}
static bool private_endpoint(const char *text){
 struct in_addr ip;if(inet_pton(AF_INET,text,&ip)!=1)return false;
 uint32_t v=ntohl(ip.s_addr);
 return (v>>24)==10||(v>>20)==0xac1||(v>>16)==0xc0a8||(v>>16)==0xa9fe;
}
#endif
static bool public_pins(const tr4_lab *l){
 const uint8_t *keys[]={l->pins.authority,l->pins.main,l->pins.recovery,l->device_public};
 mbedtls_ecp_group group;mbedtls_ecp_point q;mbedtls_ecp_group_init(&group);mbedtls_ecp_point_init(&q);
 bool ok=mbedtls_ecp_group_load(&group,MBEDTLS_ECP_DP_SECP256R1)==0;
 for(size_t i=0;ok&&i<4;i++){
  ok=keys[i][0]==4&&mbedtls_ecp_point_read_binary(&group,&q,keys[i],65)==0&&mbedtls_ecp_check_pubkey(&group,&q)==0;
  for(size_t j=0;ok&&j<i;j++)ok=memcmp(keys[i],keys[j],65)!=0;
 }
 mbedtls_ecp_point_free(&q);mbedtls_ecp_group_free(&group);return ok;
}
typedef struct {const char *name;uint8_t type,subtype;uint32_t address,size;} geometry;
static const geometry rows[]={
 {"nvs",1,2,0x9000,0x6000},{"phy_init",1,1,0xf000,0x1000},
 {"ota_0",0,16,0x10000,0x260000},{"ota_1",0,17,0x270000,0xc0000},
 {"otadata",1,0,0x330000,0x2000},{"ota_jrn_a",0x42,1,0x332000,0x1000},
 {"ota_jrn_b",0x42,2,0x333000,0x1000},{"ota_anchor",1,2,0x334000,0x6000},
 {"crabmod",0x40,0,0x33a000,0xa5000},{"zb_storage",1,0x81,0x3df000,0x10000},
 {"zb_fct",1,0x81,0x3ef000,0x1000},{"coredump",1,3,0x3f0000,0x10000}
};
static const esp_partition_t *part(size_t i){
 const geometry *r=&rows[i];const esp_partition_t *p=esp_partition_find_first(r->type,r->subtype,r->name);
 return p&&p->address==r->address&&p->size==r->size&&!p->encrypted&&!p->readonly?p:NULL;
}
static bool geometry_ok(void){
 uint32_t s=0,p=0;esp_err_t configured=esp_flash_get_size(NULL,&s),physical=esp_flash_get_physical_size(NULL,&p);
 if(configured!=ESP_OK||physical!=ESP_OK||s!=0x400000||p!=0x400000){
  ESP_LOGE(TAG,"geometry: configured=%" PRIu32 " physical=%" PRIu32 " rc=%d/%d",s,p,(int)configured,(int)physical);return false;
 }
 for(size_t i=0;i<sizeof(rows)/sizeof(rows[0]);i++)if(!part(i)){
  ESP_LOGE(TAG,"geometry: partition %s absent or mismatched",rows[i].name);return false;
 }
 size_t count=0;esp_partition_iterator_t it=esp_partition_find(ESP_PARTITION_TYPE_ANY,ESP_PARTITION_SUBTYPE_ANY,NULL);
 while(it){count++;it=esp_partition_next(it);}
 if(count!=sizeof(rows)/sizeof(rows[0])){ESP_LOGE(TAG,"geometry: partition count=%u",(unsigned)count);return false;}
 return true;
}
static bool recovery_state(esp_ota_img_states_t *state){
 const esp_partition_t *p=part(3),*running=esp_ota_get_running_partition(),*selected=esp_ota_get_boot_partition();
 if(!p||running!=p||selected!=p){
  ESP_LOGE(TAG,"boot: recovery slot mismatch running=%" PRIx32 " selected=%" PRIx32,running?running->address:0,selected?selected->address:0);return false;
 }
 esp_err_t rc=esp_ota_get_state_partition(p,state);
 if(rc!=ESP_OK){ESP_LOGE(TAG,"boot: recovery state query rc=%d",(int)rc);return false;}
 return true;
}
static bool recovery_confirmed(void){esp_ota_img_states_t s;return recovery_state(&s)&&s==ESP_OTA_IMG_VALID;}
static bool main_confirmed(void){
 const esp_partition_t *p=part(2);esp_ota_img_states_t state;
 return p&&esp_ota_get_running_partition()==p&&esp_ota_get_boot_partition()==p&&esp_ota_get_state_partition(p,&state)==ESP_OK&&state==ESP_OTA_IMG_VALID;
}
static bool digest_partition(const esp_partition_t *p,uint32_t n,uint8_t scratch[4096],const uint8_t expected[32]){
 if(!p||!n||n>p->size)return false;
 tr4_stream_hash h={0};uint8_t digest[32];bool ok=tr4_hash_start(&h);
 for(uint32_t off=0;ok&&off<n;){
  size_t len=n-off>4096?4096:n-off;
  ok=esp_partition_read(p,off,scratch,len)==ESP_OK&&tr4_hash_update(&h,scratch,len);off+=(uint32_t)len;
 }
 ok=ok&&tr4_hash_finish(&h,digest)&&!memcmp(digest,expected,32);tr4_hash_free(&h);return ok;
}
static bool mirror_read(uint8_t out[56]){
 nvs_handle_t h;size_t n=56;if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READONLY,&h)!=ESP_OK)return false;
 bool ok=nvs_get_blob(h,"anchor",out,&n)==ESP_OK&&n==56;nvs_close(h);return ok;
}
static bool journal_read(tr4_lab *l,tr4_anchor *a,tr4_journal *j){
 uint8_t b[56];if(!mirror_read(b)||!tr4_decode_anchor(b,56,a)||!a->slot)return false;
 const esp_partition_t *p=part(a->slot==1?5:6);
 bool ok=p&&esp_partition_read(p,0,l->scratch,4096)==ESP_OK&&tr4_decode_record(l->scratch,4096,a,j);
#if TR4_PRODUCTION_RECOVERY
 ok=ok&&tr4_handoff_matches_journal(&l->handoff,j);
#endif
 return ok;
}
static bool mirror_commit(const tr4_anchor *old,const tr4_anchor *next){
 uint8_t a[56],b[56],actual[56];
 if(!tr4_lab_encode_anchor(old,a)||!tr4_lab_encode_anchor(next,b)||!mirror_read(actual)||memcmp(a,actual,56))return false;
 nvs_handle_t h;if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READWRITE,&h)!=ESP_OK)return false;
 bool ok=nvs_set_blob(h,"anchor",b,56)==ESP_OK&&nvs_commit(h)==ESP_OK;nvs_close(h);
 return ok&&mirror_read(actual)&&!memcmp(actual,b,56);
}
// Diagnostic and fail-closed guard: never ask NVS to initialize dedicated
// lab storage if raw SPI reads cannot even see a valid page header.
// Existing namespace/data are not logged. Region digest is read-only.
#if !TR4_PRODUCTION_RECOVERY
static bool anchor_diagnostic(tr4_lab *l,const char *label){
 const esp_partition_t *p=part(7);
 if(!p)return false;
 tr4_stream_hash hash={0};uint8_t digest[32];char hex[65];const char digits[]="0123456789abcdef";
 unsigned populated=0,valid=0;uint32_t first_state=0,first_crc=0;uint8_t first_version=0;bool first_valid=false;
 if(!tr4_hash_start(&hash)){ESP_LOGE(TAG,"anchor %s hash allocation failed",label);return false;}
 bool ok=true;
 for(size_t off=0;off<0x6000;off+=4096){
  esp_err_t rc=esp_partition_read_raw(p,off,l->scratch,4096);
  if(rc!=ESP_OK){ESP_LOGE(TAG,"anchor %s raw read page=%u rc=%d",label,(unsigned)(off/4096),(int)rc);ok=false;break;}
  if(!tr4_hash_update(&hash,l->scratch,4096)){ok=false;break;}
  bool erased=true;for(size_t i=0;i<4096;i++)if(l->scratch[i]!=0xff){erased=false;break;}
  if(!erased)populated++;
  uint32_t state=(uint32_t)le(l->scratch,4),crc=(uint32_t)le(l->scratch+28,4);
  bool valid_header=(state==0xfffffffeu||state==0xfffffffcu||state==0xfffffff8u)&&
      l->scratch[8]==0xfe&&esp_rom_crc32_le(0xffffffff,l->scratch+4,24)==crc;
  if(valid_header)valid++;
  if(!off){first_state=state;first_crc=crc;first_version=l->scratch[8];first_valid=valid_header;}
 }
 ok=ok&&tr4_hash_finish(&hash,digest);tr4_hash_free(&hash);
 if(!ok){ESP_LOGE(TAG,"anchor %s hash/read failed",label);return false;}
 for(size_t i=0;i<32;i++){hex[i*2]=digits[digest[i]>>4];hex[i*2+1]=digits[digest[i]&15];}hex[64]=0;
 ESP_LOGW(TAG,"anchor %s pages=%u valid=%u first_state=%08" PRIx32 " v=%02x crc=%08" PRIx32 " header_ok=%u sha=%s",
     label,populated,valid,first_state,(unsigned)first_version,first_crc,(unsigned)first_valid,hex);
 if(!valid){ESP_LOGE(TAG,"anchor %s no valid NVS header; stop without NVS init",label);return false;}
 return true;
}
#if TR4_MTLS_RECOVERY
static bool load_tls_blob(nvs_handle_t h,const char *name,uint8_t **out,size_t *len){
 size_t n=0;if(nvs_get_blob(h,name,NULL,&n)!=ESP_OK||n<2||n>4096)return false;
 uint8_t *p=malloc(n);if(!p)return false;
 if(nvs_get_blob(h,name,p,&n)!=ESP_OK||n<2||p[n-1]!=0||memchr(p,0,n-1)){wipe(p,n);free(p);return false;}
 *out=p;*len=n;return true;
}
static bool load_tls_seed(tr4_lab *l){
 nvs_handle_t h;if(nvs_open_from_partition("ota_anchor",OTA_BOOT_NS,NVS_READONLY,&h)!=ESP_OK)return false;
 size_t n=sizeof(l->tls_name);uint64_t clock=0;
 bool ok=load_tls_blob(h,"tls_ca",&l->tls_ca,&l->tls_ca_len)&&load_tls_blob(h,"tls_cert",&l->tls_certificate,&l->tls_certificate_len)&&load_tls_blob(h,"tls_key",&l->tls_key,&l->tls_key_len)&&nvs_get_str(h,"tls_name",l->tls_name,&n)==ESP_OK&&n>1&&n<=sizeof(l->tls_name)&&nvs_get_u64(h,"tls_time",&clock)==ESP_OK&&clock>0&&clock<=INT64_MAX;
 nvs_close(h);if(!ok)return false;
 /* Explicit synthetic lab trust: pre-provisioned disposable certificate
    validity clock. Production requires independently trusted time. */
 struct timeval tv={.tv_sec=(time_t)clock,.tv_usec=0};return (uint64_t)tv.tv_sec==clock&&settimeofday(&tv,NULL)==0;
}
#endif
#endif /* !TR4_PRODUCTION_RECOVERY */
#if TR4_PRODUCTION_RECOVERY
static bool raw_digest(tr4_lab *l,uint32_t offset,uint32_t count,const uint8_t expected[32]){
 tr4_stream_hash hash={0};uint8_t actual[32];bool ok=count&&tr4_hash_start(&hash);
 for(uint32_t at=0;ok&&at<count;){size_t n=count-at>4096?4096:count-at;ok=esp_flash_read(NULL,l->scratch,offset+at,n)==ESP_OK&&tr4_hash_update(&hash,l->scratch,n);at+=(uint32_t)n;}
 ok=ok&&tr4_hash_finish(&hash,actual)&&!memcmp(actual,expected,32);tr4_hash_free(&hash);return ok;
}
static bool copy_field(tr4_field f,uint8_t **out,size_t *len){uint8_t *b=malloc(f.len+1);if(!b)return false;memcpy(b,f.data,f.len);b[f.len]=0;*out=b;*len=f.len+1;return true;}
static int entropy_rng(void *unused,unsigned char *out,size_t n){(void)unused;esp_fill_random(out,n);return 0;}
static bool derive_device(tr4_lab *l,const uint8_t key[32]){
 if(mbedtls_pk_setup(&l->device_key,mbedtls_pk_info_from_type(MBEDTLS_PK_ECKEY))||mbedtls_ecp_read_key(MBEDTLS_ECP_DP_SECP256R1,mbedtls_pk_ec(l->device_key),key,32))return false;
 mbedtls_ecp_group group;mbedtls_ecp_point q;mbedtls_mpi d;size_t n=0;
 mbedtls_ecp_group_init(&group);mbedtls_ecp_point_init(&q);mbedtls_mpi_init(&d);
 bool ok=mbedtls_ecp_export(mbedtls_pk_ec(l->device_key),&group,&d,NULL)==0;
 // Only early recovery before RF or ADC initialization; SDK enables and
 // then removes its hardware entropy source for blinded multiplication.
 if(ok){bootloader_random_enable();ok=mbedtls_ecp_mul(&group,&q,&d,&group.G,entropy_rng,NULL)==0;bootloader_random_disable();}
 ok=ok&&mbedtls_ecp_point_write_binary(&group,&q,MBEDTLS_ECP_PF_UNCOMPRESSED,&n,l->device_public,65)==0&&n==65;
 mbedtls_mpi_free(&d);mbedtls_ecp_point_free(&q);mbedtls_ecp_group_free(&group);return ok;
}
static bool production_seed(tr4_lab *l){
 // This is the exact same dedicated enrollment used by the normal Rust
 // master. No lab key, synthetic retain marker or credential duplication.
 static const uint8_t table_sha[32]={0x4e,0x8b,0x03,0x92,0x66,0x0d,0xe7,0x95,0xec,0xbd,0x6a,0xdd,0x2b,0xdc,0xb8,0xa0,0x71,0x31,0x9d,0x60,0xb1,0x9d,0x30,0x8e,0x7d,0x7b,0x50,0xfe,0xf2,0x29,0xbf,0x7c};
 static const uint8_t boot_sha[32]={0x26,0x66,0xf6,0x44,0x5d,0xa6,0x81,0xc5,0xff,0x81,0x61,0xe1,0x55,0xfa,0x65,0x13,0x15,0x7e,0x1f,0x17,0x06,0x2e,0xeb,0x90,0xbd,0x29,0xed,0x82,0x84,0x87,0x00,0xd0};
 if(!raw_digest(l,0x8000,3072,table_sha)||!raw_digest(l,0,22368,boot_sha)||nvs_flash_init_partition("ota_anchor")!=ESP_OK)return false;
 nvs_handle_t h;if(nvs_open_from_partition("ota_anchor",OTA_BOOT_NS,NVS_READONLY,&h)!=ESP_OK)return false;
 uint8_t *blob=NULL,raw[TR4_HANDOFF_BYTES],mac[6];size_t n=0,rn=sizeof raw;uint64_t boot=0;tr4_provision_view p;
 bool ok=nvs_get_blob(h,"provision",NULL,&n)==ESP_OK&&n>0&&n<=TR4_PROVISION_MAX&&nvs_get_blob(h,"handoff",raw,&rn)==ESP_OK&&rn==sizeof raw&&nvs_get_u64(h,"boot",&boot)==ESP_OK;
 if(ok){blob=malloc(n);size_t got=n;ok=blob&&nvs_get_blob(h,"provision",blob,&got)==ESP_OK&&got==n;}nvs_close(h);
 ok=ok&&esp_read_mac(mac,ESP_MAC_EFUSE_FACTORY)==ESP_OK&&tr4_provision_decode(blob,n,mac,&p)&&p.bootloader_bytes==22368&&!memcmp(p.bootloader_sha256,boot_sha,32)&&tr4_handoff_decode(raw,sizeof raw,&l->handoff)&&boot>=l->handoff.boot_floor;
 if(ok){
  const tr4_handoff *s=&l->handoff;
  ok=snprintf(l->board,sizeof l->board,"c6-%02x%02x%02x%02x%02x%02x",mac[0],mac[1],mac[2],mac[3],mac[4],mac[5])==15;
  memcpy(l->base_version,s->old_version,sizeof s->old_version);memcpy(l->base_digest,s->old.sha256,32);
  l->base_sequence=s->old_sequence;l->base_epoch=s->old_epoch;l->boot_floor=s->boot_floor;
  l->old_image.bytes=s->old.bytes;memcpy(l->old_image.sha256,s->old.sha256,32);
  l->main.bytes=s->main.bytes;memcpy(l->main.sha256,s->main.sha256,32);
  l->recovery.bytes=s->recovery.bytes;memcpy(l->recovery.sha256,s->recovery.sha256,32);
  memcpy(l->pins.authority,p.authority,65);memcpy(l->pins.main,p.release,65);memcpy(l->pins.recovery,p.recovery,65);
  memcpy(l->address,p.host.data,p.host.len);memcpy(l->tls_name,p.server_name.data,p.server_name.len);l->port=p.port;
  ok=ok&&derive_device(l,p.device_signing)&&public_pins(l)&&tr4_sha256((const uint8_t *)l->board,strlen(l->board),l->pins.board_hash)&&
   copy_field(p.ca,&l->tls_ca,&l->tls_ca_len)&&copy_field(p.cert,&l->tls_certificate,&l->tls_certificate_len)&&copy_field(p.key,&l->tls_key,&l->tls_key_len);
 }
 if(blob){wipe(blob,n);free(blob);}wipe(raw,sizeof raw);
 // Time provenance is checked by the production entry before networking.
 tr4_anchor a;tr4_journal j;ok=ok&&journal_read(l,&a,&j)&&tr4_handoff_matches_journal(&l->handoff,&j);
 l->initialized=ok;return ok;
}
#endif
bool tr4_lab_seed(tr4_lab *l){
 if(!l)return false;
 memset(l,0,sizeof(*l));mbedtls_pk_init(&l->device_key);
 if(!geometry_ok())return false;
 if(!esp_flash_default_chip||esp_flash_default_chip->read_mode!=SPI_FLASH_DIO){ESP_LOGE(TAG,"seed: runtime flash mode is not DIO");return false;}
#if TR4_PRODUCTION_RECOVERY
 return production_seed(l);
#else
 ESP_LOGW(TAG,"seed runtime flash mode DIO=%d",(int)esp_flash_default_chip->read_mode);
 if(!anchor_diagnostic(l,"pre-default"))return false;
 esp_err_t rc=nvs_flash_init();
 ESP_LOGW(TAG,"seed default init rc=%d",(int)rc);
 if(!anchor_diagnostic(l,"post-default")||rc!=ESP_OK){ESP_LOGE(TAG,"seed: default NVS init");return false;}
 rc=nvs_flash_init_partition("ota_anchor");
 ESP_LOGW(TAG,"seed authority init rc=%d",(int)rc);
 if(!anchor_diagnostic(l,"post-anchor")||rc!=ESP_OK){ESP_LOGE(TAG,"seed: authority NVS init");return false;}
 nvs_handle_t h;rc=nvs_open_from_partition("ota_anchor","tr4lab",NVS_READONLY,&h);
 if(rc!=ESP_OK){ESP_LOGE(TAG,"seed: provision namespace missing rc=%d",(int)rc);return false;}
 uint8_t b[544],d[32];size_t n=sizeof(b),dn=sizeof(d);
 bool ok=nvs_get_blob(h,"seed",b,&n)==ESP_OK&&n==sizeof(b)&&nvs_get_blob(h,"device",d,&dn)==ESP_OK&&dn==sizeof(d);
 nvs_close(h);
 if(!ok||memcmp(b,"TR4LABS1",8)||tr4_lab_crc32(b,540)!=(uint32_t)le(b+540,4)||!text(b+8,65)||!text(b+73,65)||!text(b+442,16)){ESP_LOGE(TAG,"seed: missing/corrupt provision record");wipe(d,sizeof(d));return false;}
 memcpy(l->board,b+8,65);memcpy(l->base_version,b+73,65);memcpy(l->base_digest,b+138,32);
 l->base_sequence=le(b+170,8);l->base_epoch=(uint32_t)le(b+178,4);
 memcpy(l->pins.authority,b+182,65);memcpy(l->pins.main,b+247,65);memcpy(l->pins.recovery,b+312,65);memcpy(l->device_public,b+377,65);
 memcpy(l->address,b+442,16);l->port=(uint16_t)le(b+458,2);
 l->recovery.bytes=(uint32_t)le(b+460,4);memcpy(l->recovery.sha256,b+464,32);
 l->main.bytes=(uint32_t)le(b+496,4);memcpy(l->main.sha256,b+500,32);l->boot_floor=le(b+532,8);
 uint8_t mac[6];char board[32];
 ok=esp_read_mac(mac,ESP_MAC_EFUSE_FACTORY)==ESP_OK&&snprintf(board,sizeof(board),"c6-%02x%02x%02x%02x%02x%02x",mac[0],mac[1],mac[2],mac[3],mac[4],mac[5])==15&&
 !strcmp(board,l->board);
 if(!ok){ESP_LOGE(TAG,"seed: factory board identity mismatch");wipe(d,sizeof(d));return false;}
 ok=private_endpoint(l->address)&&l->port&&public_pins(l)&&l->boot_floor&&l->base_sequence&&l->base_epoch&&nz(l->base_digest,32)&&
 l->recovery.bytes&&l->recovery.bytes%16==0&&l->recovery.bytes<=TR4_REC_BYTES&&l->main.bytes&&l->main.bytes%16==0&&l->main.bytes<=TR4_MAIN_BYTES&&nz(l->recovery.sha256,32)&&nz(l->main.sha256,32)&&
 tr4_sha256((const uint8_t *)l->board,strlen(l->board),l->pins.board_hash)&&
 mbedtls_pk_setup(&l->device_key,mbedtls_pk_info_from_type(MBEDTLS_PK_ECKEY))==0&&
 mbedtls_ecp_read_key(MBEDTLS_ECP_DP_SECP256R1,mbedtls_pk_ec(l->device_key),d,32)==0;
 wipe(d,sizeof(d));wipe(b,sizeof(b));
#if TR4_MTLS_RECOVERY
 if(ok)ok=load_tls_seed(l);
#endif
 l->initialized=ok;
 if(!ok)ESP_LOGE(TAG,"seed: invalid endpoint, image bounds or role key");
 return ok;
#endif
}
static bool saved_config_matches(tr4_lab *l){
#if TR4_PRODUCTION_RECOVERY
 nvs_handle_t h;uint8_t digest[32],raw[512];size_t n=sizeof raw;
 // The managed master and crab_config_load use the dedicated OTA partition.
 if(nvs_open_from_partition("ota_anchor","crab_recovery",NVS_READONLY,&h)!=ESP_OK)return false;
 bool ok=nvs_get_blob(h,"config",raw,&n)==ESP_OK&&n>0&&n<=sizeof raw&&tr4_sha256(raw,n,digest)&&!memcmp(digest,l->handoff.config_sha256,32);nvs_close(h);wipe(raw,sizeof raw);return ok;
#else
 (void)l;
 nvs_handle_t h;uint32_t marker=0;uint8_t expected[32],digest[32],raw[512];size_t n=32;
 if(nvs_open("tr4lab",NVS_READONLY,&h)!=ESP_OK)return false;
 bool ok=nvs_get_u32(h,"retain",&marker)==ESP_OK&&marker==0x4c414231u&&
 nvs_get_blob(h,"cfgsha",expected,&n)==ESP_OK&&n==32;nvs_close(h);
 if(!ok||nvs_open("crab_recovery",NVS_READONLY,&h)!=ESP_OK)return false;
 n=sizeof(raw);ok=nvs_get_blob(h,"config",raw,&n)==ESP_OK&&n>0&&n<=sizeof(raw)&&
 tr4_sha256(raw,n,digest)&&!memcmp(digest,expected,32);nvs_close(h);
 wipe(raw,sizeof(raw));return ok;
#endif
}
static bool bump_boot(tr4_lab *l,const tr4_journal *j){
 nvs_handle_t h;uint64_t old=0,newboot=0,actual=0;
 if(nvs_open_from_partition("ota_anchor",OTA_BOOT_NS,NVS_READWRITE,&h)!=ESP_OK)return false;
 bool ok=nvs_get_u64(h,"boot",&old)==ESP_OK&&old>=l->boot_floor&&old>=j->boot_id&&old!=UINT64_MAX;
 if(ok){newboot=old+1;ok=nvs_set_u64(h,"boot",newboot)==ESP_OK&&nvs_commit(h)==ESP_OK;}nvs_close(h);
 if(!ok||nvs_open_from_partition("ota_anchor",OTA_BOOT_NS,NVS_READONLY,&h)!=ESP_OK)return false;
 ok=nvs_get_u64(h,"boot",&actual)==ESP_OK&&actual==newboot;nvs_close(h);
 if(ok)l->boot=newboot;
 return ok;
}
bool tr4_lab_old_boot(tr4_lab *l){
 if(!l||!l->initialized||!geometry_ok()||!main_confirmed()||!saved_config_matches(l))return false;
 const esp_partition_t *p=part(2);const esp_partition_pos_t pos={.offset=p->address,.size=p->size};esp_image_metadata_t meta={0};
 if(esp_image_verify(ESP_IMAGE_VERIFY_SILENT,&pos,&meta)!=ESP_OK||!digest_partition(p,meta.image_len,l->scratch,l->base_digest))return false;
 tr4_anchor a;tr4_journal j;
 if(!journal_read(l,&a,&j)||j.phase>TR4_J_RECOVERY_STAGED||!bump_boot(l,&j))return false;
 l->old_image.bytes=meta.image_len;memcpy(l->old_image.sha256,l->base_digest,32);l->old_main=true;return true;
}
bool tr4_lab_boot(tr4_lab *l){
 if(!l||!l->initialized||!geometry_ok())return false;
 if(!saved_config_matches(l)){ESP_LOGE(TAG,"boot: retain/config marker missing or mismatch");return false;}
 esp_ota_img_states_t state;tr4_anchor a;tr4_journal j;
 if(!recovery_state(&state))return false;
 if(state!=ESP_OTA_IMG_PENDING_VERIFY&&state!=ESP_OTA_IMG_VALID){ESP_LOGE(TAG,"boot: recovery state=%d not pending/valid",(int)state);return false;}
 if(!digest_partition(part(3),l->recovery.bytes,l->scratch,l->recovery.sha256)){ESP_LOGE(TAG,"boot: recovery image digest mismatch");return false;}
 if(!journal_read(l,&a,&j)){ESP_LOGE(TAG,"boot: journal mirror/sector invalid");return false;}
 if(!(j.phase>=TR4_J_RECOVERY_STAGED&&j.phase<=TR4_J_MAIN_TRIAL)){ESP_LOGE(TAG,"boot: journal phase=%d denied",(int)j.phase);return false;}
 // Local seed and current image verified before accepting valid recovery.
 // Initial lab provisioning is explicitly trusted, not physical anti-rollback.
 if(state==ESP_OTA_IMG_PENDING_VERIFY&&esp_ota_mark_app_valid_cancel_rollback()!=ESP_OK){ESP_LOGE(TAG,"boot: recovery confirmation failed");return false;}
 if(!recovery_confirmed()){ESP_LOGE(TAG,"boot: recovery not confirmed");return false;}
 if(!bump_boot(l,&j)){ESP_LOGE(TAG,"boot: counter commit/readback failed");return false;}return true;
}
bool tr4_lab_main_boot(tr4_lab *l,uint64_t boot){
 if(!l||!l->initialized||!boot||!geometry_ok()||!main_confirmed()||!saved_config_matches(l)||!digest_partition(part(2),l->main.bytes,l->scratch,l->main.sha256))return false;
 tr4_anchor a;tr4_journal j;
 if(!journal_read(l,&a,&j)||!(j.phase>=TR4_J_MAIN_TRIAL&&j.phase<=TR4_J_COMPLETE)||boot<l->boot_floor||boot<j.boot_id||(j.phase==TR4_J_MAIN_TRIAL&&boot==j.boot_id))return false;
 nvs_handle_t h;uint64_t stored=0;uint8_t m[40];size_t n=sizeof(m);
 if(nvs_open_from_partition("ota_anchor",OTA_BOOT_NS,NVS_READONLY,&h)!=ESP_OK)return false;
 bool ok=nvs_get_u64(h,"boot",&stored)==ESP_OK&&stored==boot;nvs_close(h);
 if(!ok||nvs_open("tr4lab",NVS_READONLY,&h)!=ESP_OK)return false;
 ok=nvs_get_blob(h,"mainok",m,&n)==ESP_OK&&n==sizeof(m)&&le(m,8)==boot&&!memcmp(m+8,l->main.sha256,32);nvs_close(h);
 if(ok){l->boot=boot;l->main_confirmation=true;}return ok;
}
void tr4_lab_close(tr4_lab *l){if(l){
#if TR4_MTLS_RECOVERY
 tr4_sdk_control_close(&l->transfer_tls);
 if(l->tls_ca){wipe(l->tls_ca,l->tls_ca_len);free(l->tls_ca);}
 if(l->tls_certificate){wipe(l->tls_certificate,l->tls_certificate_len);free(l->tls_certificate);}
 if(l->tls_key){wipe(l->tls_key,l->tls_key_len);free(l->tls_key);}
#endif
 mbedtls_pk_free(&l->device_key);wipe(l,sizeof(*l));}}
static bool nonce(void *ctx,uint8_t out[32]){tr4_lab *l=ctx;if(!l->radio||!l->network)return false;esp_fill_random(out,32);return true;}
static mbedtls_pk_context *borrow(void *ctx){tr4_lab*l=ctx;return l->initialized?&l->device_key:NULL;}
static void release(void *ctx,mbedtls_pk_context *key){(void)ctx;(void)key;}
static bool entropy(void *ctx){tr4_lab*l=ctx;return l->radio&&l->network;}
static bool sign_device(void *ctx,const uint8_t digest[32],uint8_t sig[64]){
 tr4_esp_signer signer={ctx,borrow,release,entropy};return tr4_esp_sign_digest(&signer,digest,sig);
}
static bool same_anchor(const tr4_anchor *a,const tr4_anchor *b){
 return a->slot==b->slot&&a->generation==b->generation&&a->revision==b->revision&&!memcmp(a->sha256,b->sha256,32);
}
static bool observe(tr4_lab *l,tr4_grant_op op,const tr4_anchor *a,const tr4_journal *j,tr4_handshake_state *out){
 if(!l->network||!geometry_ok()||l->boot<j->boot_id||a->generation!=j->generation||a->revision!=j->revision)return false;
 if(l->old_main){
  if(j->phase>TR4_J_RECOVERY_STAGED||!(op==TR4_GRANT_READ||op==TR4_GRANT_BACKUP_DURABLE||op==TR4_GRANT_RECOVERY_OWN||op==TR4_GRANT_RECOVERY_STAGE||op==TR4_GRANT_SELECT_RECOVERY)||!main_confirmed()||!digest_partition(part(2),l->old_image.bytes,l->scratch,l->base_digest))return false;
 }else if(l->main_confirmation){
  if(!(op==TR4_GRANT_READ||op==TR4_GRANT_MAIN_CONFIRM||op==TR4_GRANT_HANDOFF||op==TR4_GRANT_RESTORE_OWN||op==TR4_GRANT_RESTORE_COMPLETE)||!(j->phase>=TR4_J_MAIN_TRIAL&&j->phase<=TR4_J_COMPLETE)||
   (j->phase==TR4_J_MAIN_TRIAL&&l->boot<=j->boot_id)||!main_confirmed()||!digest_partition(part(2),l->main.bytes,l->scratch,l->main.sha256))return false;
 }else if(!recovery_confirmed()||!digest_partition(part(3),l->recovery.bytes,l->scratch,l->recovery.sha256))return false;
 memset(out,0,sizeof(*out));out->pins=l->pins;memcpy(out->device_public_key,l->device_public,65);
 out->expected.op=op;out->expected.anchor=*a;out->expected.operation.generation=j->generation;out->expected.operation.revision=j->revision;
 out->expected.operation.journal_boot_id=j->boot_id;out->expected.operation.local_boot_id=l->boot;out->expected.operation.phase=j->phase;
 memcpy(out->expected.operation.id,j->id,16);memcpy(out->expected.operation.binding,j->binding,32);
 out->observation=l->old_main?(tr4_attest_observation){l->old_image,1,1,true,true,true,true,true}:l->main_confirmation?(tr4_attest_observation){l->main,1,1,true,true,true,true,true}:(tr4_attest_observation){l->recovery,2,2,true,true,true,true,true};return true;
}
static int open_tcp(tr4_lab *l){
 struct sockaddr_in peer={.sin_family=AF_INET,.sin_port=htons(l->port)};
 if(!l->network||inet_pton(AF_INET,l->address,&peer.sin_addr)!=1)return -1;
 int fd=socket(AF_INET,SOCK_STREAM,IPPROTO_TCP);if(fd<0)return -1;
 if(fd>=FD_SETSIZE)goto fail;
 int flags=fcntl(fd,F_GETFL,0);if(flags<0||fcntl(fd,F_SETFL,flags|O_NONBLOCK)<0)goto fail;
 if(connect(fd,(struct sockaddr*)&peer,sizeof(peer))<0){
  if(errno!=EINPROGRESS)goto fail;
  fd_set wfds;FD_ZERO(&wfds);FD_SET(fd,&wfds);struct timeval wait={.tv_sec=10};
  if(select(fd+1,NULL,&wfds,NULL,&wait)!=1||!FD_ISSET(fd,&wfds))goto fail;
  int err=0;socklen_t n=sizeof(err);if(getsockopt(fd,SOL_SOCKET,SO_ERROR,&err,&n)||err)goto fail;
 }
 if(fcntl(fd,F_SETFL,flags)<0)goto fail;
 struct timeval timeout={.tv_sec=10};
 if(setsockopt(fd,SOL_SOCKET,SO_RCVTIMEO,&timeout,sizeof(timeout))||setsockopt(fd,SOL_SOCKET,SO_SNDTIMEO,&timeout,sizeof(timeout)))goto fail;
 return fd;
fail:close(fd);return -1;
}
static bool timely(const tr4_grant_session *s){
 int64_t now=esp_timer_get_time();return now>=0&&(uint64_t)now>=s->created_us&&(uint64_t)now<s->deadline_us;
}
static bool exact(int fd,tr4_grant_session *s,uint8_t *b,size_t n,bool sending){
 while(n){
  if(!timely(s))return false;
  int k=sending?send(fd,b,n,0):recv(fd,b,n,0);
  if(k<=0||(size_t)k>n||!timely(s))return false;
  b+=k;n-=(size_t)k;
 }
 return true;
}
static bool anchored_sector(tr4_lab *l,const tr4_anchor *a,tr4_journal *j){
 const esp_partition_t *p=part(a->slot==1?5:6);
 bool ok=p&&esp_partition_read(p,0,l->scratch,4096)==ESP_OK&&tr4_decode_record(l->scratch,4096,a,j);
#if TR4_PRODUCTION_RECOVERY
 ok=ok&&tr4_handoff_matches_journal(&l->handoff,j);
#endif
 return ok;
}
/* 1=grant, 2=advance, 3=transfer. For reconciliation a candidate already
   verified as exact local successor may be independently checked by mode1. */
static bool exchange_raw(tr4_lab *l,unsigned mode,tr4_grant_op op,const tr4_anchor *a,const tr4_journal *j,
 const tr4_prepared *prepared,const tr4_journal *next,int *stream){
 tr4_handshake_state s;uint8_t hello[204]={0},host[96],signed_host[244],body[TR4_DEVICE_BODY_MAX],sig[64],digest[32],length[4],reply[345];
 size_t n=0;int fd=-1;bool ok=false;int64_t now=esp_timer_get_time();
 if(stream)*stream=-1;
 if(now<0||!observe(l,op,a,j,&s)||!tr4_grant_begin(&l->grant,&l->pins,&s.expected,(uint64_t)now,nonce,l,hello+16))goto done;
 memcpy(hello,"TR4LAB1\0",8);hello[8]=(uint8_t)mode;
 fd=open_tcp(l);if(fd<0||!exact(fd,&l->grant,hello,sizeof(hello),true)||!exact(fd,&l->grant,host,sizeof(host),false)||
 !nz(host,32)||!memcmp(host,l->prior_challenge,32))goto done;
 memcpy(signed_host,"TR4HOST1",8);memcpy(signed_host+8,hello,204);memcpy(signed_host+212,host,32);
 if(!tr4_sha256(signed_host,sizeof(signed_host),digest)||!tr4_verify_p256(l->pins.authority,digest,host+32))goto done;
 memcpy(l->prior_challenge,host,32);
 tr4_journal current;
 if(!timely(&l->grant)||!anchored_sector(l,a,&current)||current.revision!=j->revision||current.phase!=j->phase||
 !observe(l,op,a,&current,&s)||!tr4_device_sign(&s,hello+16,host,prepared,sign_device,l,body,&n,sig))goto done;
 put(length,n,4);
 if(!exact(fd,&l->grant,length,4,true)||!exact(fd,&l->grant,body,n,true)||!exact(fd,&l->grant,sig,64,true)||
 !exact(fd,&l->grant,length,4,false))goto done;
 size_t received=(size_t)le(length,4);
 if(received!=(mode==2?345u:252u)||!exact(fd,&l->grant,reply,received,false))goto done;
 if(mode<3){uint8_t extra;if(recv(fd,&extra,1,0)!=0||!timely(&l->grant))goto done;}
 if(!anchored_sector(l,a,&current)||!observe(l,op,a,&current,&s)||!timely(&l->grant))goto done;
 if(mode==2){
  if(!prepared||!next)goto done;
  uint8_t expect[281];memcpy(expect,"TR4CAS1\0",8);memcpy(expect+8,hello+16,188);memcpy(expect+196,host,32);
  expect[228]=prepared->anchor.slot;put(expect+229,prepared->anchor.generation,8);put(expect+237,prepared->anchor.revision,4);
  memcpy(expect+241,prepared->anchor.sha256,32);put(expect+273,next->boot_id,8);
  ok=!memcmp(expect,reply,sizeof(expect))&&tr4_sha256(reply,sizeof(expect),digest)&&tr4_verify_p256(l->pins.authority,digest,reply+sizeof(expect));
 }else{
  now=esp_timer_get_time();ok=now>=0&&tr4_grant_verify(&l->grant,&l->pins,&s.expected,reply,received,(uint64_t)now);
 }
 if(ok&&mode>=3&&mode<=6&&stream){*stream=fd;fd=-1;}
done:
 if(fd>=0)close(fd);
 tr4_grant_cancel(&l->grant);return ok;
}
#if TR4_MTLS_RECOVERY
/* New mTLS control protocol. Receiver-only mode1=grant,2=CAS,3=main
   image. Never fall back to old raw transport. Confidential archive is
   handled separately by the Rust main runtime, not this compact image. */
#if TR4_MQTT_TRANSPORT && TR4_PRODUCTION_RECOVERY
#include "proxy_esp.h"
#include "shared_config.h"
const char crmt_recovery_capability[]="CRAB_MQTT_OTA_RECOVERY_V1";
static void close_mqtt_proxy(void *p){crmt_proxy_stop(p);}
// Signed route is appended to the same atomic NVS offer. Legacy exact
// 416-byte offers are LAN. Any other length/signature/transaction is denied.
static int route_session(tr4_lab*l,const tr4_journal*j,uint8_t session[16]){
 uint8_t offer[560],hash[32],board[32];size_t n=sizeof offer;
 nvs_handle_t h;if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READONLY,&h)!=ESP_OK)return -1;
 bool ok=nvs_get_blob(h,"next_plan",offer,&n)==ESP_OK;nvs_close(h);
 if(!ok)return -1;
 if(n==416)return 0;
 const uint8_t *r=offer+416;
 if(n!=sizeof offer||memcmp(r,"CRMRT1\0\0",8)||!tr4_sha256((const uint8_t*)l->board,strlen(l->board),board)||memcmp(board,r+8,32)||le(r+40,8)!=j->generation||memcmp(r+48,j->id,16)||!tr4_sha256(r,80,hash)||!tr4_verify_p256(l->device_public,hash,r+80))return -1;
 bool present=false;for(unsigned i=64;i<80;i++)present|=r[i]!=0;if(!present)return -1;
 memcpy(session,r+64,16);return 1;
}
int tr4_lab_mqtt_session(tr4_lab*l,uint8_t session[16]){
 tr4_anchor a;tr4_journal j;return journal_read(l,&a,&j)?route_session(l,&j,session):-1;
}
static bool route_endpoint(tr4_lab*l,const tr4_journal*j,tr4_tls_endpoint*endpoint,crmt_proxy**proxy){
 uint8_t session[16],hash[32],raw[512];size_t n;bool ok;nvs_handle_t h;
 int route=route_session(l,j,session);if(route<0)return false;if(!route)return true;
 if(nvs_open_from_partition("ota_anchor","crab_recovery",NVS_READONLY,&h)!=ESP_OK)return false;
 n=sizeof raw;crab_shared_config c={0};
 ok=nvs_get_blob(h,"config",raw,&n)==ESP_OK&&n<=sizeof raw&&tr4_sha256(raw,n,hash)&&!memcmp(hash,l->handoff.config_sha256,32)&&crab_config_decode(raw,n,&c)&&c.mqtt_complete&&c.mqtt_port&&c.broker[0];
 nvs_close(h);wipe(raw,sizeof raw);
 if(!ok){wipe(&c,sizeof c);return false;}
 uint16_t port=0;crmt_proxy_config cfg={.broker=c.broker,.user=c.user,.password=c.mqtt_password,.board=l->board,.port=c.mqtt_port,.keepalive=(uint16_t)(c.mqtt_keep_alive>600?600:c.mqtt_keep_alive<5?5:c.mqtt_keep_alive),.purpose=1,.key_ctx=l,.sign=sign_device};
 memcpy(cfg.session,session,16);*proxy=crmt_proxy_open(&cfg,&port);wipe(&c,sizeof c);
 if(!*proxy||!port){crmt_proxy_stop(*proxy);*proxy=NULL;return false;}
 endpoint->host="127.0.0.1";endpoint->port=port;return true;
}
#endif
static bool exchange_mtls(tr4_lab *l,unsigned mode,tr4_grant_op op,const tr4_anchor *a,const tr4_journal *j,const tr4_prepared *prepared,const tr4_journal *next,int *stream){
 tr4_handshake_state state;uint8_t request[188],challenge[32],body[TR4_DEVICE_BODY_MAX],signature[64],reply[TR4_GRANT_BYTES];size_t n=0;
 tr4_sdk_control_tls local={0};tr4_control_stream io={0};tr4_sdk_control_tls *tls=mode==3?&l->transfer_tls:&local;
 tr4_tls_endpoint endpoint={l->address,l->tls_name,l->port,l->tls_ca,l->tls_certificate,l->tls_key,l->tls_ca_len,l->tls_certificate_len,l->tls_key_len};
 bool ok=false;int64_t now=esp_timer_get_time();if(stream)*stream=-1;
 if(mode<1||mode>3||now<0||!observe(l,op,a,j,&state)||!tr4_grant_begin(&l->grant,&l->pins,&state.expected,(uint64_t)now,nonce,l,request))goto done;
#if TR4_MQTT_TRANSPORT && TR4_PRODUCTION_RECOVERY
 crmt_proxy *proxy=NULL;
 if(!route_endpoint(l,j,&endpoint,&proxy))goto done;
 if(!tr4_sdk_control_open(tls,&endpoint,&io)){crmt_proxy_stop(proxy);goto done;}
 if(proxy){tls->transport=proxy;tls->transport_close=close_mqtt_proxy;tls->deadline_us=esp_timer_get_time()+INT64_C(600000000);}
#else
 if(!tr4_sdk_control_open(tls,&endpoint,&io))goto done;
#endif
 if(!tr4_control_route(&io,(uint8_t)mode)||!tr4_control_request(&io,request,challenge)||!timely(&l->grant)||!memcmp(challenge,l->prior_challenge,32))goto done;
 memcpy(l->prior_challenge,challenge,32);tr4_journal observed;
 if(!anchored_sector(l,a,&observed)||observed.phase!=j->phase||observed.revision!=j->revision||!observe(l,op,a,&observed,&state)||!tr4_device_sign(&state,request,challenge,prepared,sign_device,l,body,&n,signature)||!timely(&l->grant)||!tr4_control_report(&io,body,n,signature))goto done;
 size_t expected=mode==2?TR4_COMMIT_BYTES:TR4_GRANT_BYTES;
 if(!(mode==3?tr4_control_result_prefix(&io,reply,expected):tr4_control_result(&io,reply,expected))||!timely(&l->grant)||!anchored_sector(l,a,&observed)||!observe(l,op,a,&observed,&state))goto done;
 if(mode==2){ok=prepared&&next&&tr4_control_verify_commit(request,&prepared->anchor,l->pins.authority,reply,expected);}
 else {now=esp_timer_get_time();ok=now>=0&&tr4_grant_verify(&l->grant,&l->pins,&state.expected,reply,expected,(uint64_t)now);}
 if(ok&&mode==3){l->transfer_stream=io;if(stream)*stream=1;}
done:
 if(mode!=3||!ok)tr4_sdk_control_close(tls);
 tr4_grant_cancel(&l->grant);wipe(reply,sizeof(reply));return ok;
}
#endif
static bool exchange(tr4_lab *l,unsigned mode,tr4_grant_op op,const tr4_anchor *a,const tr4_journal *j,const tr4_prepared *prepared,const tr4_journal *next,int *stream){
#if TR4_MTLS_RECOVERY
 return exchange_mtls(l,mode,op,a,j,prepared,next,stream);
#else
 return exchange_raw(l,mode,op,a,j,prepared,next,stream);
#endif
}
static bool current(tr4_lab *l,tr4_grant_op op,tr4_anchor *a,tr4_journal *j){
 return journal_read(l,a,j)&&exchange(l,1,op,a,j,NULL,NULL,NULL);
}
static bool prepare_record(tr4_lab *l,const tr4_anchor *a,const tr4_journal *j,tr4_jphase target,tr4_anchor *next,tr4_journal *nj){
 if((l->old_main?(target<TR4_J_BACKUP_DURABLE||target>TR4_J_RECOVERY_STAGED||!main_confirmed()):l->main_confirmation?(target<TR4_J_MAIN_CONFIRMED||target>TR4_J_COMPLETE||!main_confirmed()):!recovery_confirmed())||!tr4_lab_next_record(a,j,target,l->boot,l->prepared,next,nj))return false;
 const esp_partition_t *p=part(next->slot==1?5:6);
 uint8_t raw[56],old[56];if(!p||!mirror_read(raw)||!tr4_lab_encode_anchor(a,old)||memcmp(raw,old,56))return false;
 if(esp_partition_erase_range(p,0,4096)!=ESP_OK||esp_partition_read(p,0,l->scratch,4096)!=ESP_OK)return false;
 for(size_t i=0;i<4096;i++)if(l->scratch[i]!=255)return false;
 for(size_t off=0;off<4096;off+=256)if(esp_partition_write(p,off,l->prepared+off,256)!=ESP_OK)return false;
 return esp_partition_read(p,0,l->scratch,4096)==ESP_OK&&!memcmp(l->scratch,l->prepared,4096)&&tr4_decode_record(l->scratch,4096,next,nj);
}
/* Explicit lab fault build only. Mark exactly one injected software
 * reset per boundary in private dedicated NVS, never default user NVS. */
#ifndef TR4_LAB_RESET_RESTORE
#define TR4_LAB_RESET_RESTORE 0
#endif
bool tr4_lab_fault_reset(uint8_t bit){
#if TR4_LAB_RESET_RESTORE
 nvs_handle_t h;uint8_t done=0,actual=0;
 if(nvs_open_from_partition("ota_anchor",OTA_BOOT_NS,NVS_READWRITE,&h)!=ESP_OK)return false;
 esp_err_t err=nvs_get_u8(h,"faults",&done);
 if(err!=ESP_OK&&err!=ESP_ERR_NVS_NOT_FOUND){nvs_close(h);return false;}
 if(done&bit){nvs_close(h);return true;}
 done|=bit;bool ok=nvs_set_u8(h,"faults",done)==ESP_OK&&nvs_commit(h)==ESP_OK;nvs_close(h);
 if(!ok||nvs_open_from_partition("ota_anchor",OTA_BOOT_NS,NVS_READONLY,&h)!=ESP_OK)return false;
 ok=nvs_get_u8(h,"faults",&actual)==ESP_OK&&actual==done;nvs_close(h);
 if(!ok)return false;
 ESP_LOGW(TAG,"LAB_FAULT_SOFTWARE_RESET boundary=%u",(unsigned)bit);fflush(stdout);esp_restart();
 return false;
#else
 (void)bit;return true;
#endif
}
static bool advance(tr4_lab *l,tr4_grant_op op,const tr4_anchor *a,const tr4_journal *j,tr4_jphase target,tr4_prepared_kind kind,tr4_anchor *next,tr4_journal *nj){
 /* Caller obtained fresh named grant before this inactive-sector-only write. */
 if(!prepare_record(l,a,j,target,next,nj))return false;
 tr4_prepared p={.anchor=*next,.generation=j->generation,.revision=j->revision,.kind=kind};
 memcpy(p.id,j->id,16);
 if(kind==TR4_PREP_WRITE){p.image=l->recovery;p.boot_id=l->boot;p.running=p.selected=2;p.confirmed=true;}
 else if(kind==TR4_PREP_STAGED)p.image=l->main;
 else if(kind==TR4_PREP_CONFIRM){p.image=l->main;p.boot_id=l->boot;p.confirmed=true;}
 else if(kind==TR4_PREP_BACKUP){p.image.bytes=j->backup_bytes;memcpy(p.image.sha256,j->backup_sha256,32);}
 else if(kind==TR4_PREP_REC_STAGED)p.image=l->recovery;
 else if(kind==TR4_PREP_REC_CONFIRM){p.image=l->recovery;p.boot_id=l->boot;p.confirmed=true;}
 else if(kind==TR4_PREP_HANDOFF){p.image=l->main;p.backup.bytes=j->backup_bytes;memcpy(p.backup.sha256,j->backup_sha256,32);p.boot_id=l->boot;p.running=p.selected=1;p.confirmed=true;p.sequence=l->base_sequence+1;p.security_epoch=l->base_epoch+1;}
 else if(kind==TR4_PREP_RESTORE_COMPLETE){p.image.bytes=j->backup_bytes;memcpy(p.image.sha256,j->backup_sha256,32);}
 bool committed=exchange(l,2,op,a,j,&p,nj,NULL);
 // A lost CAS ack is not success. Check exact already-read-back successor
 // with a fresh independently signed Current grant; only then mirror CAS.
 if(!committed)committed=exchange(l,1,TR4_GRANT_READ,next,nj,NULL,NULL,NULL);
 tr4_journal verify;
 if(!committed||!anchored_sector(l,next,&verify))return false;
 if(l->main_confirmation&&op==TR4_GRANT_HANDOFF&&!tr4_lab_fault_reset(1))return false;
 return mirror_commit(a,next);
}
bool tr4_lab_confirm_main(tr4_lab *l){
 tr4_anchor a,next,expected;tr4_journal j,nj,check;
 if(!l||!l->main_confirmation||!journal_read(l,&a,&j))return false;
 if(j.phase<TR4_J_MAIN_TRIAL||j.phase>TR4_J_COMPLETE||j.revision==UINT32_MAX)return false;
 if(exchange(l,1,TR4_GRANT_READ,&a,&j,NULL,NULL,NULL)){
  return j.phase!=TR4_J_MAIN_TRIAL||advance(l,TR4_GRANT_MAIN_CONFIRM,&a,&j,TR4_J_MAIN_CONFIRMED,TR4_PREP_CONFIRM,&next,&nj);
 }
 if(j.phase==TR4_J_COMPLETE)return false;
 // A cut after authority CAS but before local mirror: exact legal successor only.
 next=(tr4_anchor){.slot=a.slot==1?2:1,.generation=j.generation,.revision=j.revision+1};
 const esp_partition_t *p=part(next.slot==1?5:6);
 if(!p||esp_partition_read(p,0,l->scratch,4096)!=ESP_OK||!tr4_sha256(l->scratch,4096,next.sha256)||
  !tr4_decode_record(l->scratch,4096,&next,&nj)||nj.phase!=(tr4_jphase)(j.phase+1)||nj.boot_id>l->boot||
  !tr4_lab_next_record(&a,&j,nj.phase,nj.boot_id,l->prepared,&expected,&check)||!same_anchor(&next,&expected))return false;
 return exchange(l,1,TR4_GRANT_READ,&next,&nj,NULL,NULL,NULL)&&mirror_commit(&a,&next);
}
static bool plan_matches(tr4_lab *l,const tr4_plan *p,const tr4_journal *j){
 return p&&!memcmp(p->binding,j->binding,32)&&p->main_manifest.core.size==l->main.bytes&&
 p->rec_manifest.core.size==l->recovery.bytes&&!memcmp(p->main_manifest.core.digest,l->main.sha256,32)&&
 !memcmp(p->rec_manifest.core.digest,l->recovery.sha256,32);
}
static bool tx_matches(const tr4_transaction *tx,const tr4_journal *j){
 return tx&&tx->generation==j->generation&&tx->revision==j->revision&&!memcmp(tx->id,j->id,16);
}
static void tx_out(const tr4_journal *j,tr4_transaction *out){out->generation=j->generation;out->revision=j->revision;memcpy(out->id,j->id,16);}
static bool load(void *v,tr4_rx_snapshot *out){
 tr4_lab *l=v;tr4_anchor a;tr4_journal j;memset(out,0,sizeof(*out));
 if(!current(l,TR4_GRANT_READ,&a,&j)||!(j.phase==TR4_J_RECOVERY_READY||j.phase==TR4_J_MAIN_WRITING))return false;
 tx_out(&j,&out->tx);out->phase=j.phase==TR4_J_RECOVERY_READY?TR4_RECOVERY_READY:TR4_MAIN_WRITING;
 tr4_policy *p=&out->policy;
 memcpy(p->board,l->board,65);memcpy(p->base_version,l->base_version,65);memcpy(p->base_digest,l->base_digest,32);
 strcpy(p->chip,"esp32c6");strcpy(p->cpu,"rv32imc");strcpy(p->profile,"full");strcpy(p->runtime,"idf53");
 strcpy(p->main_key.id,MAIN_KEY_ID);strcpy(p->rec_key.id,REC_KEY_ID);
 memcpy(p->main_key.public_key,l->pins.main,65);memcpy(p->rec_key.public_key,l->pins.recovery,65);
 memcpy(p->expected_binding,j.binding,32);p->base_sequence=l->base_sequence;p->base_epoch=l->base_epoch;
 p->flash_bytes=TR4_FLASH_BYTES;p->main_offset=TR4_MAIN_OFFSET;p->main_bytes=TR4_MAIN_BYTES;p->rec_offset=TR4_REC_OFFSET;p->rec_bytes=TR4_REC_BYTES;
 p->metadata_free=4096;p->metadata_required=256;p->authenticated=p->core_right=p->components_right=p->base_valid=true;
 return true;
}
static bool endpoint(void *v,char ip[16],uint16_t *port){tr4_lab*l=v;memcpy(ip,l->address,16);*port=l->port;return l->initialized;}
static bool authorize_write(void *v,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *out){
 tr4_lab*l=v;tr4_anchor a,next;tr4_journal j,nj;
 if(!journal_read(l,&a,&j)||!tx_matches(tx,&j)||!plan_matches(l,plan,&j)||
 !(j.phase==TR4_J_RECOVERY_READY||j.phase==TR4_J_MAIN_WRITING)||!exchange(l,1,TR4_GRANT_MAIN_WRITE,&a,&j,NULL,NULL,NULL))return false;
 if(j.phase==TR4_J_MAIN_WRITING){tx_out(&j,out);return true;}
 if(!advance(l,TR4_GRANT_MAIN_WRITE,&a,&j,TR4_J_MAIN_WRITING,TR4_PREP_WRITE,&next,&nj))return false;
 tx_out(&nj,out);ESP_LOGW(TAG,"journal MainWriting rev=%" PRIu32,nj.revision);return true;
}
static bool stage(void *v,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *out){
 tr4_lab*l=v;tr4_anchor a,next;tr4_journal j,nj;
 if(!journal_read(l,&a,&j)||!tx_matches(tx,&j)||!plan_matches(l,plan,&j)||j.phase!=TR4_J_MAIN_WRITING||
 !digest_partition(part(2),l->main.bytes,l->scratch,l->main.sha256)||!exchange(l,1,TR4_GRANT_MAIN_STAGED,&a,&j,NULL,NULL,NULL)||
 !advance(l,TR4_GRANT_MAIN_STAGED,&a,&j,TR4_J_MAIN_STAGED,TR4_PREP_STAGED,&next,&nj))return false;
 tx_out(&nj,out);ESP_LOGW(TAG,"journal MainStaged rev=%" PRIu32,nj.revision);return true;
}
static bool trial(void *v,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *out){
 tr4_lab*l=v;tr4_anchor a,next;tr4_journal j,nj;
 if(!journal_read(l,&a,&j)||!tx_matches(tx,&j)||!plan_matches(l,plan,&j)||j.phase!=TR4_J_MAIN_STAGED||
 !digest_partition(part(2),l->main.bytes,l->scratch,l->main.sha256)||!exchange(l,1,TR4_GRANT_MAIN_TRIAL,&a,&j,NULL,NULL,NULL)||
 !advance(l,TR4_GRANT_MAIN_TRIAL,&a,&j,TR4_J_MAIN_TRIAL,TR4_PREP_TRIAL,&next,&nj))return false;
 tx_out(&nj,out);ESP_LOGW(TAG,"journal MainTrial rev=%" PRIu32,nj.revision);return true;
}
static bool select_trial(void *v,const tr4_transaction *tx,const tr4_plan *plan){
 tr4_lab*l=v;tr4_anchor a;tr4_journal j;
 return journal_read(l,&a,&j)&&tx_matches(tx,&j)&&plan_matches(l,plan,&j)&&j.phase==TR4_J_MAIN_TRIAL&&
 digest_partition(part(2),l->main.bytes,l->scratch,l->main.sha256)&&exchange(l,1,TR4_GRANT_SELECT_MAIN,&a,&j,NULL,NULL,NULL);
}
bool tr4_lab_provider_init(tr4_lab *l,tr4_device_provider *p){
 if(!l||!p||!l->initialized||!l->boot)return false;
 *p=(tr4_device_provider){l,endpoint,load,authorize_write,stage,trial,select_trial};return true;
}
int tr4_lab_open_transfer(tr4_lab *l){
#if TR4_MTLS_RECOVERY
 (void)l;return -1;
#else
 tr4_anchor a;tr4_journal j;int fd=-1;
 return journal_read(l,&a,&j)&&(j.phase==TR4_J_RECOVERY_READY||j.phase==TR4_J_MAIN_WRITING)&&exchange(l,3,TR4_GRANT_READ,&a,&j,NULL,NULL,&fd)?fd:-1;
#endif
}
#if TR4_MTLS_RECOVERY
bool tr4_lab_open_tls_transfer(tr4_lab *l,tr4_control_stream **out){
 if(!out){return false;}
 *out=NULL;tr4_anchor a;tr4_journal j;int flag=-1;
 if(!journal_read(l,&a,&j)||(j.phase!=TR4_J_RECOVERY_READY&&j.phase!=TR4_J_MAIN_WRITING)||!exchange(l,3,TR4_GRANT_READ,&a,&j,NULL,NULL,&flag)||flag!=1)return false;
 *out=&l->transfer_stream;return true;
}
#endif


bool tr4_lab_reconcile(tr4_lab *l){
 tr4_anchor a,candidate,expected;tr4_journal j,nj,check;
 if(!journal_read(l,&a,&j))return false;
 if(exchange(l,1,TR4_GRANT_READ,&a,&j,NULL,NULL,NULL))return true;
 if(j.revision==UINT32_MAX)return false;
 if(l->old_main){if(j.phase>=TR4_J_RECOVERY_STAGED)return false;}
 else if(j.phase<TR4_J_RECOVERY_STAGED||j.phase>=TR4_J_MAIN_TRIAL)return false;
 candidate=(tr4_anchor){.slot=a.slot==1?2:1,.generation=j.generation,.revision=j.revision+1};
 const esp_partition_t *p=part(candidate.slot==1?5:6);
 if(!p||esp_partition_read(p,0,l->scratch,4096)!=ESP_OK||!tr4_sha256(l->scratch,4096,candidate.sha256)||
 !tr4_decode_record(l->scratch,4096,&candidate,&nj)||
 !tr4_lab_next_record(&a,&j,(tr4_jphase)(j.phase+1),nj.boot_id?nj.boot_id:l->boot,l->prepared,&expected,&check)||
 !same_anchor(&candidate,&expected))return false;
 // The candidate is only an exact legal successor, not authoritative until
 // the host signs fresh Current for its full digest/phase/revision.
 return exchange(l,1,TR4_GRANT_READ,&candidate,&nj,NULL,NULL,NULL)&&mirror_commit(&a,&candidate);
}
int tr4_lab_resume(tr4_lab *l){
 tr4_anchor a,next;tr4_journal j,nj;
 if(!journal_read(l,&a,&j))return -1;
 if(j.phase==TR4_J_RECOVERY_READY||j.phase==TR4_J_MAIN_WRITING)return 0;
 if(!(j.phase==TR4_J_MAIN_STAGED||j.phase==TR4_J_MAIN_TRIAL)||!digest_partition(part(2),l->main.bytes,l->scratch,l->main.sha256))return -1;
 if(j.phase==TR4_J_MAIN_STAGED){
  if(!exchange(l,1,TR4_GRANT_MAIN_TRIAL,&a,&j,NULL,NULL,NULL)||!advance(l,TR4_GRANT_MAIN_TRIAL,&a,&j,TR4_J_MAIN_TRIAL,TR4_PREP_TRIAL,&next,&nj))return -1;
  a=next;j=nj;
 }
 const esp_partition_t *main=part(2);esp_ota_img_states_t state;
 if(!main||!recovery_confirmed()||(esp_ota_get_state_partition(main,&state)==ESP_OK&&(state==ESP_OTA_IMG_INVALID||state==ESP_OTA_IMG_ABORTED))||
 !exchange(l,1,TR4_GRANT_SELECT_MAIN,&a,&j,NULL,NULL,NULL)||esp_ota_set_boot_partition(main)!=ESP_OK)return -1;
 return 1;
}

/* First-stage bench deliberately supports only a proven empty module pool.
 * No module data is destroyed or claimed backed up implicitly. */
static bool range_empty(tr4_lab *l,size_t idx,uint32_t from,uint32_t to){
 const esp_partition_t *p=part(idx);if(!p||from>to||to>p->size||from%4096||to%4096)return false;
 for(uint32_t off=from;off<to;off+=4096){
  if(esp_partition_read(p,off,l->scratch,4096)!=ESP_OK)return false;
  for(size_t i=0;i<4096;i++)if(l->scratch[i]!=0xff)return false;
 }
 return true;
}
static bool snapshot_hash(const tr4_journal *j,const uint8_t *b){
 uint8_t digest[32],zero=0;
 if(j->backup_bytes==0)return tr4_sha256(&zero,0,digest)&&!memcmp(j->backup_sha256,digest,32);
 if(j->backup_bytes!=8192||!b)return false;
 // Never export arbitrary real module bytes in this unencrypted lab. Only the
 // known exact synthetic fixture independently matching the signed digest.
 for(size_t i=0;i<8192;i++)if(b[i]!=(uint8_t)((i*37+11)%251))return false;
 return tr4_sha256(b,8192,digest)&&!memcmp(j->backup_sha256,digest,32);
}
static bool read_snapshot(tr4_lab *l,const tr4_journal *j,uint8_t b[8192]){
 const esp_partition_t *permanent=part(8),*lease=part(3);
 if(!permanent||!lease)return false;
 if(j->backup_bytes==0)return snapshot_hash(j,NULL)&&range_empty(l,8,0,permanent->size)&&range_empty(l,3,0,lease->size);
 return j->backup_bytes==8192&&esp_partition_read(permanent,0,b,4096)==ESP_OK&&esp_partition_read(lease,4096,b+4096,4096)==ESP_OK&&snapshot_hash(j,b)&&
 range_empty(l,8,4096,permanent->size)&&range_empty(l,3,0,4096)&&range_empty(l,3,8192,lease->size);
}
static bool permanent_fixture(tr4_lab *l,const tr4_journal *j){
 const esp_partition_t *p=part(8);if(!p)return false;
 if(j->backup_bytes==0)return snapshot_hash(j,NULL)&&range_empty(l,8,0,p->size);
 if(j->backup_bytes!=8192||esp_partition_read(p,0,l->scratch,4096)!=ESP_OK)return false;
 for(size_t i=0;i<4096;i++)if(l->scratch[i]!=(uint8_t)((i*37+11)%251))return false;
 return range_empty(l,8,4096,p->size);
}
static bool stream_read(int fd,int64_t deadline,uint8_t *b,size_t n){
 while(n){
  if(esp_timer_get_time()>=deadline)return false;
  int k=recv(fd,b,n,0);if(k<=0||(size_t)k>n||esp_timer_get_time()>=deadline)return false;
  b+=k;n-=(size_t)k;
 }
 return true;
}
static bool snapshot_still_present(tr4_lab *l,const tr4_journal *j){
 uint8_t *b=malloc(8192);if(!b)return false;
 bool ok=read_snapshot(l,j,b);wipe(b,8192);free(b);return ok;
}
static bool upload_snapshot(tr4_lab *l,const tr4_anchor *a,const tr4_journal *j){
 uint8_t *b=malloc(8192);if(!b)return false;
 bool ok=false;int fd=-1;
 if(!read_snapshot(l,j,b))goto done;
 if(j->backup_bytes==0){ok=true;goto done;}
 if(!exchange(l,5,TR4_GRANT_BACKUP_DURABLE,a,j,NULL,NULL,&fd))goto done;
 int64_t deadline=esp_timer_get_time()+INT64_C(30000000);
 for(size_t off=0;off<8192;){
  if(esp_timer_get_time()>=deadline)goto done;
  int n=send(fd,b+off,8192-off,0);if(n<=0||(size_t)n>8192-off)goto done;off+=(size_t)n;
 }
 uint8_t receipt[8],extra;
 if(shutdown(fd,SHUT_WR)!=0||!stream_read(fd,deadline,receipt,sizeof(receipt))||memcmp(receipt,"TR4BOK1\0",8)||
  recv(fd,&extra,1,0)!=0||esp_timer_get_time()>=deadline)goto done;
 // The receipt alone is not authority. Actual CAS still requires the
 // independently persisted and verified upload at the host.
 ok=true;ESP_LOGW(TAG,"stage1 synthetic backup uploaded 8192 bytes");
done:
 if(fd>=0)close(fd);
 wipe(b,8192);free(b);return ok;
}
static void fill_old_policy(tr4_lab *l,const tr4_journal *j,tr4_policy *p){
 memset(p,0,sizeof(*p));
 memcpy(p->board,l->board,65);memcpy(p->base_version,l->base_version,65);memcpy(p->base_digest,l->base_digest,32);
 strcpy(p->chip,"esp32c6");strcpy(p->cpu,"rv32imc");strcpy(p->profile,"full");strcpy(p->runtime,"idf53");
 strcpy(p->main_key.id,MAIN_KEY_ID);strcpy(p->rec_key.id,REC_KEY_ID);
 memcpy(p->main_key.public_key,l->pins.main,65);memcpy(p->rec_key.public_key,l->pins.recovery,65);
 memcpy(p->expected_binding,j->binding,32);p->base_sequence=l->base_sequence;p->base_epoch=l->base_epoch;
 p->flash_bytes=TR4_FLASH_BYTES;p->main_offset=TR4_MAIN_OFFSET;p->main_bytes=TR4_MAIN_BYTES;p->rec_offset=TR4_REC_OFFSET;p->rec_bytes=TR4_REC_BYTES;
 p->metadata_free=4096;p->metadata_required=256;p->authenticated=p->core_right=p->components_right=p->base_valid=true;
}
static bool receive_recovery(tr4_lab *l,const tr4_anchor *a,const tr4_journal *j){
 bool ok=false,active=false;int fd=-1;esp_ota_handle_t ota=0;tr4_stream_hash hash={0};
 uint8_t head[48],ms[64],rs[64],digest[32],*m=NULL,*r=NULL;
 tr4_policy *policy=NULL;tr4_plan *plan=NULL;
 const esp_partition_t *rec=part(3);
 if(!l->old_main||!main_confirmed()||!rec||esp_ota_get_next_update_partition(part(2))!=rec||
  j->phase!=TR4_J_RECOVERY_OWNED||!permanent_fixture(l,j)||
  !exchange(l,4,TR4_GRANT_RECOVERY_STAGE,a,j,NULL,NULL,&fd))goto done;
 int64_t deadline=esp_timer_get_time()+INT64_C(120000000);
 if(!stream_read(fd,deadline,head,sizeof(head))||memcmp(head,"TR4RS1\0\0",8))goto done;
 uint32_t mn=(uint32_t)le(head+8,4),rn=(uint32_t)le(head+12,4),size=(uint32_t)le(head+16,4);
 if(!mn||mn>TR4_MANIFEST_MAX||!rn||rn>TR4_MANIFEST_MAX||size!=l->recovery.bytes||!size||size%16||size>rec->size||
  le(head+20,8)!=j->generation||memcmp(head+28,j->id,16)||le(head+44,4)!=j->revision)goto done;
 m=malloc(mn);r=malloc(rn);policy=calloc(1,sizeof(*policy));plan=calloc(1,sizeof(*plan));
 if(!m||!r||!policy||!plan||!stream_read(fd,deadline,m,mn)||!stream_read(fd,deadline,ms,64)||
  !stream_read(fd,deadline,r,rn)||!stream_read(fd,deadline,rs,64))goto done;
 fill_old_policy(l,j,policy);
 if(!tr4_authorize_pair(policy,m,mn,ms,64,r,rn,rs,64,plan)||!plan_matches(l,plan,j)||
  !main_confirmed()||!tr4_hash_start(&hash)||esp_ota_begin(rec,size,&ota)!=ESP_OK)goto done;
 active=true;
 for(uint32_t off=0;off<size;){
  size_t n=size-off>2048?2048:size-off;
  if(!stream_read(fd,deadline,l->scratch,n)||!tr4_hash_update(&hash,l->scratch,n)||esp_ota_write(ota,l->scratch,n)!=ESP_OK)goto done;
  off+=(uint32_t)n;
  if(off==16384&&!tr4_lab_fault_reset(4))goto done;
 }
 uint8_t extra;
 if(esp_timer_get_time()>=deadline||recv(fd,&extra,1,0)!=0||esp_timer_get_time()>=deadline||
  !tr4_hash_finish(&hash,digest)||memcmp(digest,l->recovery.sha256,32))goto done;
 active=false;
 if(esp_ota_end(ota)!=ESP_OK)goto done;
 ok=digest_partition(rec,size,l->scratch,l->recovery.sha256)&&main_confirmed();
done:
 if(active)esp_ota_abort(ota);
 tr4_hash_free(&hash);if(fd>=0)close(fd);free(m);free(r);free(policy);free(plan);
 return ok;
}
bool tr4_lab_stage1(tr4_lab *l){
 tr4_anchor a,next;tr4_journal j,nj;
 if(!l||!l->old_main||!tr4_lab_reconcile(l)||!journal_read(l,&a,&j)||!permanent_fixture(l,&j))return false;
 if(j.phase==TR4_J_PREPARED){
  if(!upload_snapshot(l,&a,&j)||!exchange(l,1,TR4_GRANT_BACKUP_DURABLE,&a,&j,NULL,NULL,NULL)||
   !advance(l,TR4_GRANT_BACKUP_DURABLE,&a,&j,TR4_J_BACKUP_DURABLE,TR4_PREP_BACKUP,&next,&nj))return false;
  a=next;j=nj;ESP_LOGW(TAG,"stage1 BackupDurable rev=%" PRIu32,j.revision);
 }
 if(j.phase==TR4_J_BACKUP_DURABLE){
  if(!snapshot_still_present(l,&j)||!exchange(l,1,TR4_GRANT_RECOVERY_OWN,&a,&j,NULL,NULL,NULL)||
   !advance(l,TR4_GRANT_RECOVERY_OWN,&a,&j,TR4_J_RECOVERY_OWNED,TR4_PREP_OWN,&next,&nj))return false;
  a=next;j=nj;ESP_LOGW(TAG,"stage1 RecoveryOwned rev=%" PRIu32,j.revision);
 }
 if(j.phase==TR4_J_RECOVERY_OWNED){
  if(!receive_recovery(l,&a,&j)||!exchange(l,1,TR4_GRANT_RECOVERY_STAGE,&a,&j,NULL,NULL,NULL)||
   !advance(l,TR4_GRANT_RECOVERY_STAGE,&a,&j,TR4_J_RECOVERY_STAGED,TR4_PREP_REC_STAGED,&next,&nj))return false;
  a=next;j=nj;ESP_LOGW(TAG,"stage1 RecoveryStaged rev=%" PRIu32,j.revision);
 }
 const esp_partition_t *rec=part(3);
 if(j.phase!=TR4_J_RECOVERY_STAGED||!main_confirmed()||!digest_partition(rec,l->recovery.bytes,l->scratch,l->recovery.sha256)||
  !exchange(l,1,TR4_GRANT_SELECT_RECOVERY,&a,&j,NULL,NULL,NULL)||esp_ota_set_boot_partition(rec)!=ESP_OK)return false;
 ESP_LOGW(TAG,"stage1 selected recovery");return true;
}
bool tr4_lab_recovery_ready(tr4_lab *l){
 tr4_anchor a,next;tr4_journal j,nj;
 if(!l||l->old_main||l->main_confirmation||!journal_read(l,&a,&j)||!recovery_confirmed())return false;
 if(j.phase>=TR4_J_RECOVERY_READY&&j.phase<=TR4_J_MAIN_TRIAL)return true;
 if(j.phase!=TR4_J_RECOVERY_STAGED||!advance(l,TR4_GRANT_RECOVERY_CONFIRM,&a,&j,TR4_J_RECOVERY_READY,TR4_PREP_REC_CONFIRM,&next,&nj))return false;
 ESP_LOGW(TAG,"stage1 RecoveryReady rev=%" PRIu32,nj.revision);return true;
}

/* Handoff: SDK explicitly erases previous app and its inactive OTA
 * select record; never permit body restoration until durable ownership.
 * A cut between app erase and OTA record erase can retry this operation. */
static bool recovery_header_safe(tr4_lab *l){
 const esp_partition_t *p=part(3);esp_ota_img_states_t state;
 if(!p||!main_confirmed()||!range_empty(l,3,0,4096))return false;
 const esp_partition_pos_t pos={.offset=p->address,.size=p->size};esp_image_metadata_t meta={0};
 return esp_ota_get_state_partition(p,&state)==ESP_ERR_NOT_FOUND&&
  esp_image_verify(ESP_IMAGE_VERIFY_SILENT,&pos,&meta)!=ESP_OK&&!esp_ota_check_rollback_is_possible();
}
static bool invalidate_recovery(tr4_lab *l){
 const esp_partition_t *p=part(3);esp_ota_img_states_t state;
 if(!p||!main_confirmed()||esp_ota_get_app_partition_count()!=2)return false;
 esp_err_t rc=esp_ota_get_state_partition(p,&state);
 if(rc==ESP_OK){
  if(state!=ESP_OTA_IMG_VALID||esp_ota_erase_last_boot_app_partition()!=ESP_OK)return false;
 }else if(rc!=ESP_ERR_NOT_FOUND)return false;
 return range_empty(l,3,0,p->size)&&recovery_header_safe(l);
}
static bool receive_snapshot(tr4_lab *l,const tr4_anchor *a,const tr4_journal *j,uint8_t b[8192]){
 if(j->backup_bytes==0)return snapshot_hash(j,NULL);
 if(j->backup_bytes!=8192)return false;
 int fd=-1;bool ok=false;
 if(!exchange(l,6,TR4_GRANT_RESTORE_COMPLETE,a,j,NULL,NULL,&fd))return false;
 int64_t deadline=esp_timer_get_time()+INT64_C(30000000);uint8_t extra;
 ok=stream_read(fd,deadline,b,8192)&&recv(fd,&extra,1,0)==0&&esp_timer_get_time()<deadline&&snapshot_hash(j,b);
 close(fd);return ok;
}
static bool restore_snapshot(tr4_lab *l,const tr4_anchor *a,const tr4_journal *j){
 bool ok=false;uint8_t *b=malloc(8192);
 const esp_partition_t *lease=part(3),*permanent=part(8);
 if(!b||!lease||!permanent||j->phase!=TR4_J_RESTORING||!recovery_header_safe(l)||!receive_snapshot(l,a,j,b))goto done;
 // External immutable snapshot verified before any destructive restore.
 if(esp_partition_erase_range(lease,4096,lease->size-4096)!=ESP_OK)goto done;
 if(!tr4_lab_fault_reset(2))goto done;
 if(j->backup_bytes==8192){
  if(esp_partition_read(permanent,0,l->scratch,4096)!=ESP_OK)goto done;
  if(memcmp(l->scratch,b,4096)&&(esp_partition_erase_range(permanent,0,4096)!=ESP_OK||esp_partition_write(permanent,0,b,4096)!=ESP_OK))goto done;
  if(esp_partition_write(lease,4096,b+4096,4096)!=ESP_OK)goto done;
 }
 ok=recovery_header_safe(l)&&read_snapshot(l,j,b);
done:
 if(b){wipe(b,8192);free(b);}return ok;
}
bool tr4_lab_reclaim(tr4_lab *l){
 tr4_anchor a,next;tr4_journal j,nj;
 if(!l||!l->main_confirmation||l->base_sequence!=1||l->base_epoch!=1||!journal_read(l,&a,&j)||!main_confirmed())return false;
 if(j.phase==TR4_J_MAIN_CONFIRMED){
  if(!exchange(l,1,TR4_GRANT_HANDOFF,&a,&j,NULL,NULL,NULL)||!invalidate_recovery(l)||
   !advance(l,TR4_GRANT_HANDOFF,&a,&j,TR4_J_HANDOFF,TR4_PREP_HANDOFF,&next,&nj))return false;
  a=next;j=nj;ESP_LOGW(TAG,"Recovery retired, Handoff rev=%" PRIu32,j.revision);
 }
 if(!recovery_header_safe(l))return false;
 if(j.phase==TR4_J_HANDOFF){
  if(!exchange(l,1,TR4_GRANT_RESTORE_OWN,&a,&j,NULL,NULL,NULL)||
   !advance(l,TR4_GRANT_RESTORE_OWN,&a,&j,TR4_J_RESTORING,TR4_PREP_RESTORE_OWN,&next,&nj))return false;
  a=next;j=nj;ESP_LOGW(TAG,"Restoring rev=%" PRIu32,j.revision);
 }
 if(j.phase==TR4_J_RESTORING){
  if(!restore_snapshot(l,&a,&j)||!exchange(l,1,TR4_GRANT_RESTORE_COMPLETE,&a,&j,NULL,NULL,NULL)||
   !advance(l,TR4_GRANT_RESTORE_COMPLETE,&a,&j,TR4_J_COMPLETE,TR4_PREP_RESTORE_COMPLETE,&next,&nj))return false;
  a=next;j=nj;ESP_LOGW(TAG,"Restored synthetic backup bytes=%" PRIu32 " Complete rev=%" PRIu32,j.backup_bytes,j.revision);
 }
 return j.phase==TR4_J_COMPLETE&&recovery_header_safe(l)&&snapshot_still_present(l,&j)&&exchange(l,1,TR4_GRANT_READ,&a,&j,NULL,NULL,NULL);
}
