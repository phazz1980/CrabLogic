#include "journal.h"
#include "manifest.h"
#include <stdio.h>
#include <inttypes.h>
#include <string.h>
uint32_t tr4_lab_crc32(const uint8_t *p,size_t n){
 uint32_t c=UINT32_MAX;for(size_t i=0;i<n;i++){c^=p[i];for(unsigned j=0;j<8;j++)c=(c>>1)^((0u-(c&1u))&0xedb88320u);}return ~c;
}
static void le(uint8_t *p,uint64_t x,size_t n){for(size_t i=0;i<n;i++){p[i]=(uint8_t)x;x>>=8;}}
bool tr4_lab_encode_anchor(const tr4_anchor *a,uint8_t out[56]){
 if(!a||!out||(a->slot!=1&&a->slot!=2)||!a->generation)return false;
 memset(out,0,56);memcpy(out,"CTA1",4);out[4]=a->slot;le(out+8,a->generation,8);le(out+16,a->revision,4);
 memcpy(out+20,a->sha256,32);le(out+52,tr4_lab_crc32(out,52),4);return true;
}
static bool array(char *out,size_t cap,size_t *at,const uint8_t *p,size_t n){
 if(*at>=cap)return false;
 int k=snprintf(out+*at,cap-*at,"[");
 if(k<0||(size_t)k>=cap-*at)return false;
 *at+=(size_t)k;
 for(size_t i=0;i<n;i++){
  k=snprintf(out+*at,cap-*at,"%s%u",i?",":"",(unsigned)p[i]);if(k<0||(size_t)k>=cap-*at)return false;
 *at+=(size_t)k;
 }
 k=snprintf(out+*at,cap-*at,"]");if(k<0||(size_t)k>=cap-*at)return false;
 *at+=(size_t)k;return true;
}
#define APPEND(...) do {int k=snprintf(payload+at,cap-at,__VA_ARGS__);if(k<0||(size_t)k>=cap-at)return false;at+=(size_t)k;}while(0)
bool tr4_lab_next_record(const tr4_anchor *a,const tr4_journal *j,tr4_jphase target,uint64_t boot,
 uint8_t out[4096],tr4_anchor *next,tr4_journal *nj){
 if(!a||!j||!out||!next||!nj||a->generation!=j->generation||a->revision!=j->revision||
 (a->slot!=1&&a->slot!=2)||j->revision==UINT32_MAX||!boot||boot<j->boot_id)return false;
 const char *phase=NULL;uint64_t next_boot=j->boot_id;
 if(j->phase==TR4_J_PREPARED&&target==TR4_J_BACKUP_DURABLE)phase="backup_durable";
 else if(j->phase==TR4_J_BACKUP_DURABLE&&target==TR4_J_RECOVERY_OWNED)phase="recovery_owned";
 else if(j->phase==TR4_J_RECOVERY_OWNED&&target==TR4_J_RECOVERY_STAGED)phase="recovery_staged";
 else if(j->phase==TR4_J_RECOVERY_STAGED&&target==TR4_J_RECOVERY_READY){phase="recovery_ready";next_boot=boot;}
 else if(j->phase==TR4_J_RECOVERY_READY&&target==TR4_J_MAIN_WRITING){phase="main_writing";next_boot=boot;}
 else if(j->phase==TR4_J_MAIN_WRITING&&target==TR4_J_MAIN_STAGED)phase="main_staged";
 else if(j->phase==TR4_J_MAIN_STAGED&&target==TR4_J_MAIN_TRIAL)phase="main_trial";
 else if(j->phase==TR4_J_MAIN_TRIAL&&target==TR4_J_MAIN_CONFIRMED&&boot>j->boot_id){phase="main_confirmed";next_boot=boot;}
 else if(j->phase==TR4_J_MAIN_CONFIRMED&&target==TR4_J_HANDOFF){phase="handoff";next_boot=boot;}
 else if(j->phase==TR4_J_HANDOFF&&target==TR4_J_RESTORING)phase="restoring";
 else if(j->phase==TR4_J_RESTORING&&target==TR4_J_COMPLETE)phase="complete";
 else return false;
 memset(out,255,4096);char *payload=(char *)out+40;const size_t cap=2049;size_t at=0;
 APPEND("{\"schema\":1,\"tx\":{\"generation\":%" PRIu64 ",\"id\":",j->generation);
 if(!array(payload,cap,&at,j->id,16))return false;
 APPEND("},\"revision\":%" PRIu32 ",\"binding\":",j->revision+1);
 if(!array(payload,cap,&at,j->binding,32))return false;
 APPEND(",\"backup\":{\"bytes\":%" PRIu32 ",\"sha256\":",j->backup_bytes);
 if(!array(payload,cap,&at,j->backup_sha256,32))return false;
 APPEND("},\"boot_id\":%" PRIu64 ",\"phase\":\"%s\"}",next_boot,phase);
 memcpy(out,"CRJ1",4);out[4]=1;out[5]=0;out[6]=40;out[7]=0;le(out+8,j->generation,8);le(out+16,j->revision+1,4);
 memcpy(out+20,j->id,16);le(out+36,at,4);le(out+40+at,tr4_lab_crc32(out,40+at),4);
 *next=(tr4_anchor){.slot=a->slot==1?2:1,.generation=j->generation,.revision=j->revision+1};
 return tr4_sha256(out,4096,next->sha256)&&tr4_decode_record(out,4096,next,nj)&&nj->phase==target&&nj->boot_id==next_boot;
}
