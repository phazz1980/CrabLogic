#include "authority.h"
#include "hash_stream.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
typedef struct {
 uint8_t a[56],m[56],sectors[2][4096];unsigned reads,anchors;
 bool deny,fail_read,change_anchor;uint64_t live_boot;
} fixture;
static void load(const char *dir,const char *name,const char *suffix,uint8_t *out,size_t n){
 char path[512];assert(snprintf(path,sizeof(path),"%s/%s.%s",dir,name,suffix)>0);
 FILE *f=NULL;assert(!fopen_s(&f,path,"rb")&&f);
 assert(fread(out,1,n,f)==n&&fgetc(f)==EOF);fclose(f);
}
static bool pa(void *v,uint8_t *out){fixture *f=v;memcpy(out,f->a,56);if(f->change_anchor&&f->anchors++)out[20]^=1;return true;}
static bool ma(void *v,uint8_t *out){fixture *f=v;memcpy(out,f->m,56);return true;}
static bool sector(void *v,uint8_t slot,size_t off,uint8_t *out,size_t n){
 fixture *f=v;assert(slot==f->a[4]&&n==256&&off+n<=4096);f->reads++;
 if(f->fail_read&&off==256)return false;
 memcpy(out,f->sectors[slot-1]+off,n);return true;
}
static bool auth(void *v,const tr4_journal *j,const tr4_operation *o){
 fixture *f=v;return !f->deny&&o->local_boot_id==f->live_boot&&j->phase==o->phase;
}
static const tr4_authority_io io={pa,ma,sector,auth};
static uint32_t crc(const uint8_t *p,size_t n){
 uint32_t x=UINT32_MAX;for(size_t i=0;i<n;i++){x^=p[i];for(unsigned j=0;j<8;j++)x=(x>>1)^((0u-(x&1u))&0xedb88320u);}return ~x;
}
static void put32(uint8_t *p,uint32_t x){for(unsigned i=0;i<4;i++)p[i]=(uint8_t)(x>>(8*i));}
static uint32_t get32(const uint8_t *p){return (uint32_t)p[0]|((uint32_t)p[1]<<8)|((uint32_t)p[2]<<16)|((uint32_t)p[3]<<24);}
static void resign(fixture *f,bool repair_crc){
 uint8_t *b=f->sectors[f->a[4]-1];size_t end=40u+get32(b+36);
 if(repair_crc)put32(b+end,crc(b,end));
 tr4_stream_hash h={0};assert(tr4_hash_start(&h)&&tr4_hash_update(&h,b,4096)&&tr4_hash_finish(&h,f->a+20));tr4_hash_free(&h);
 put32(f->a+52,crc(f->a,52));memcpy(f->m,f->a,56);
}
static void mutate_json(fixture *f,const char *from,const char *to){
 uint8_t *b=f->sectors[f->a[4]-1];char json[2070];size_t n=get32(b+36);
 memcpy(json,b+40,n);json[n]=0;
 char *at=strstr(json,from);assert(at);
 size_t old=strlen(from),newlen=strlen(to);assert(n-old+newlen<=2048);
 memmove(at+newlen,at+old,strlen(at+old)+1);memcpy(at,to,newlen);
 n=n-old+newlen;memset(b+40,255,4096-40);memcpy(b+40,json,n);put32(b+36,(uint32_t)n);
 resign(f,true);
}
static void bad(fixture *f,tr4_operation *op,uint8_t *scratch){
 tr4_journal j;memset(&j,0xaa,sizeof(j));assert(!tr4_read_authorized(&io,f,op,scratch,&j));assert(!j.generation);
}
int main(int argc,char **argv){
 assert(argc==2);uint8_t scratch[4096];fixture f={0};tr4_journal j;tr4_anchor a;
 tr4_operation op={0};op.generation=2;op.journal_boot_id=42;op.local_boot_id=42;memset(op.id,1,16);load(argv[1],"binding","fixture",op.binding,32);
 static const char *names[]={"ready","writing","main_staged","trial"};
 for(unsigned i=0;i<4;i++){
  memset(&f,0,sizeof(f));f.live_boot=42;load(argv[1],names[i],"anchor",f.a,56);memcpy(f.m,f.a,56);
  load(argv[1],names[i],"a",f.sectors[0],4096);load(argv[1],names[i],"b",f.sectors[1],4096);
  op.revision=i+4;op.phase=(tr4_jphase)(TR4_J_RECOVERY_READY+i);
  assert(tr4_decode_anchor(f.a,56,&a)&&a.slot==(i%2?2:1));
  assert(tr4_read_authorized(&io,&f,&op,scratch,&j)&&f.reads==16&&j.backup_bytes==1&&j.phase==op.phase);
 }
  fixture original=f;
 tr4_authority_io unavailable=io;unavailable.protected_anchor=NULL;
 assert(!tr4_read_authorized(&unavailable,&f,&op,scratch,&j)&&!j.generation);
 unavailable=io;unavailable.authorize_local=NULL;
 assert(!tr4_read_authorized(&unavailable,&f,&op,scratch,&j)&&!j.generation);
 op.local_boot_id=43;bad(&f,&op,scratch);f.live_boot=43;
 assert(tr4_read_authorized(&io,&f,&op,scratch,&j));op.local_boot_id=42;
 f=original;f.deny=true;bad(&f,&op,scratch);
 f=original;f.m[20]^=1;bad(&f,&op,scratch);
 f=original;f.fail_read=true;bad(&f,&op,scratch);
 f=original;f.change_anchor=true;bad(&f,&op,scratch);
 f=original;op.revision--;bad(&f,&op,scratch);op.revision++;
 op.id[0]^=1;bad(&f,&op,scratch);op.id[0]^=1;
 op.binding[0]^=1;bad(&f,&op,scratch);op.binding[0]^=1;
 op.phase=TR4_J_MAIN_STAGED;bad(&f,&op,scratch);op.phase=TR4_J_MAIN_TRIAL;
 op.generation--;bad(&f,&op,scratch);op.generation++;
 op.journal_boot_id--;bad(&f,&op,scratch);op.journal_boot_id++;
 f=original;f.sectors[f.a[4]-1][40]^=1;bad(&f,&op,scratch);
 f=original;f.sectors[f.a[4]-1][4095]=0;resign(&f,true);bad(&f,&op,scratch);
 f=original;f.sectors[f.a[4]-1][20]^=1;resign(&f,true);bad(&f,&op,scratch);
 f=original;f.sectors[f.a[4]-1][40]^=1;resign(&f,false);bad(&f,&op,scratch);
 f=original;f.a[4]=3;put32(f.a+52,crc(f.a,52));memcpy(f.m,f.a,56);bad(&f,&op,scratch);
 f=original;f.a[8]^=1;put32(f.a+52,crc(f.a,52));memcpy(f.m,f.a,56);bad(&f,&op,scratch);
 f=original;f.a[16]^=1;put32(f.a+52,crc(f.a,52));memcpy(f.m,f.a,56);bad(&f,&op,scratch);
 f=original;load(argv[1],"empty","anchor",f.a,56);memcpy(f.m,f.a,56);
 assert(tr4_decode_anchor(f.a,56,&a)&&!a.slot);bad(&f,&op,scratch);
 f=original;assert(!tr4_decode_anchor(f.a,55,&a));assert(tr4_decode_anchor(f.a,56,&a));
 assert(!tr4_decode_record(f.sectors[a.slot-1],4095,&a,&j));
 static const char *mut[][2]={
  {"\"schema\":1","\"schema\":2"},{"\"schema\":1","\"schema\":1,\"schema\":1"},
  {"\"schema\":1","\"schema\":1,\"other\":1"},{"\"schema\":1","\"schema\":1,\"sch\\u0065ma\":1"},
  {"\"generation\":2","\"generation\":18446744073709551616"},
  {"\"revision\":7","\"revision\":4294967296"},{"\"boot_id\":42","\"boot_id\":0"},
  {"\"main_trial\"","\"future_phase\""},{"\"main_trial\"","\"main_trial\" "},
  {"\"main_trial\"","\"main_trial\" null"},{"\"bytes\":1","\"bytes\":-1"},
  {"\"id\":[1,","\"id\":[256,"},{"\"id\":[1,","\"id\":[1,1,"}
 };
 for(unsigned i=0;i<sizeof(mut)/sizeof(mut[0]);i++){
  f=original;mutate_json(&f,mut[i][0],mut[i][1]);
  if(i==8)assert(tr4_read_authorized(&io,&f,&op,scratch,&j));else bad(&f,&op,scratch);
 }
 puts("CTA1/CRJ1 actual Store fixtures; strict envelope, JSON, anchor, local operation and stale/tamper rejection passed.");
}
