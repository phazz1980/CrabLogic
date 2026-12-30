#include "manifest.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CHECK(x) do{if(!(x)){fprintf(stderr,"check failed at line %d\n",__LINE__);return 1;}}while(0)
typedef struct{uint8_t b[TR4_MANIFEST_MAX+1];size_t n;} raw;
static bool read_fixture(const char *dir,const char *name,raw *r){
 char path[512];if(snprintf(path,sizeof(path),"%s/%s",dir,name)<0)return false;
 FILE *f=fopen(path,"rb");if(!f)return false;r->n=fread(r->b,1,sizeof(r->b),f);bool ok=!ferror(f)&&(r->n<sizeof(r->b)?feof(f):fgetc(f)==EOF);fclose(f);return ok;
}
static bool load_policy(const char *dir,tr4_policy *p){
 memset(p,0,sizeof(*p));
 strcpy_s(p->board,sizeof(p->board),"test-board");strcpy_s(p->chip,sizeof(p->chip),"esp32c6");strcpy_s(p->cpu,sizeof(p->cpu),"rv32imc");strcpy_s(p->profile,sizeof(p->profile),"full");strcpy_s(p->runtime,sizeof(p->runtime),"idf53");
 strcpy_s(p->base_version,sizeof(p->base_version),"1.0.0-rc.2+001");strcpy_s(p->main_key.id,sizeof(p->main_key.id),"release");strcpy_s(p->rec_key.id,sizeof(p->rec_key.id),"recovery");
 p->base_sequence=1;p->base_epoch=1;p->flash_bytes=TR4_FLASH_BYTES;
 p->main_offset=TR4_MAIN_OFFSET;p->main_bytes=TR4_MAIN_BYTES;p->rec_offset=TR4_REC_OFFSET;p->rec_bytes=TR4_REC_BYTES;
 p->metadata_free=4096;p->metadata_required=256;p->authenticated=p->core_right=p->components_right=p->base_valid=true;
 raw r;
 if(!read_fixture(dir,"base.fixture",&r)||r.n!=32)return false;memcpy(p->base_digest,r.b,32);
 if(!read_fixture(dir,"binding.fixture",&r)||r.n!=32)return false;memcpy(p->expected_binding,r.b,32);
 if(!read_fixture(dir,"main.pub",&r)||r.n!=65)return false;memcpy(p->main_key.public_key,r.b,65);
 if(!read_fixture(dir,"recovery.pub",&r)||r.n!=65)return false;memcpy(p->rec_key.public_key,r.b,65);
 return true;
}
static bool pair(const tr4_policy *p,const raw *m,const raw *ms,const raw *r,const raw *rs,tr4_plan *plan){
 return tr4_authorize_pair(p,m->b,m->n,ms->b,ms->n,r->b,r->n,rs->b,rs->n,plan);
}
int main(int argc,char **argv){
 CHECK(argc==2);const char *dir=argv[1];
 tr4_policy p;CHECK(load_policy(dir,&p));
 static raw m,ms,r,rs,bad,bs,img;
 CHECK(read_fixture(dir,"main.json",&m)&&read_fixture(dir,"main.sig",&ms));
 CHECK(read_fixture(dir,"recovery.json",&r)&&read_fixture(dir,"recovery.sig",&rs));
 tr4_plan plan;
 CHECK(pair(&p,&m,&ms,&r,&rs,&plan));
 CHECK(!memcmp(plan.binding,p.expected_binding,32)&&plan.main_manifest.sequence==2&&plan.rec_manifest.sequence==2);
 CHECK(!strcmp(plan.main_manifest.release,"test-release")&&!strcmp(plan.main_manifest.core.version,"1.0.0-rc.10+01"));
 CHECK(read_fixture(dir,"main.payload",&img)&&tr4_image_matches(&plan.main_manifest.core,img.b,img.n));
 img.b[0]^=1;CHECK(!tr4_image_matches(&plan.main_manifest.core,img.b,img.n));img.b[0]^=1;
 CHECK(!tr4_image_matches(&plan.main_manifest.core,img.b,img.n-1));
 CHECK(read_fixture(dir,"recovery.payload",&img)&&tr4_image_matches(&plan.rec_manifest.core,img.b,img.n));
 CHECK(!pair(&p,&r,&rs,&m,&ms,&plan)); /* cross-role */
 CHECK(!pair(&p,&m,&rs,&r,&rs,&plan)); /* wrong signature */
 ms.b[0]^=1;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));ms.b[0]^=1;
 ms.n--;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));ms.n++;
 m.b[0]^=1;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));m.b[0]^=1;
 m.b[m.n++]=' ';CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));m.n--; /* no canonicalization */
 for(size_t i=0;i<m.n;i++) {tr4_manifest x;CHECK(!tr4_parse(m.b,i,&x));}
 tr4_manifest x;
 CHECK(!tr4_parse(m.b,TR4_MANIFEST_MAX+1,&x));
 uint8_t expected[32];memcpy(expected,p.expected_binding,32);p.expected_binding[0]^=1;
 CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));memcpy(p.expected_binding,expected,32);
 p.base_digest[0]^=1;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.base_digest[0]^=1;
 p.base_sequence=2;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.base_sequence=1;
 p.base_epoch=3;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.base_epoch=1;
 strcpy_s(p.board,sizeof(p.board),"different");CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));strcpy_s(p.board,sizeof(p.board),"test-board");
 p.base_valid=false;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.base_valid=true;
 p.authenticated=false;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.authenticated=true;
 p.core_right=false;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.core_right=true;
 p.components_right=false;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.components_right=true;
 p.rec_offset+=0x10000;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.rec_offset=TR4_REC_OFFSET;

 p.metadata_free=0;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.metadata_free=4096;
 p.installed_count=1;p.installed[0]=(tr4_installed){2,3,1};CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.installed_count=0;
 strcpy_s(p.base_version,sizeof(p.base_version),"1.0.0-rc.10+001");CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));strcpy_s(p.base_version,sizeof(p.base_version),"1.0.0-rc.2+001");
 tr4_key key=p.rec_key;p.rec_key=p.main_key;CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.rec_key=key;
 memcpy(p.rec_key.public_key,p.main_key.public_key,65);CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.rec_key=key;
 strcpy_s(p.rec_key.id,sizeof(p.rec_key.id),"release");CHECK(!pair(&p,&m,&ms,&r,&rs,&plan));p.rec_key=key;
 CHECK(read_fixture(dir,"main_max.json",&bad)&&bad.n==TR4_MANIFEST_MAX);
 CHECK(read_fixture(dir,"main_max.sig",&bs)&&bs.n==64);
 CHECK(read_fixture(dir,"main_max.binding",&img)&&img.n==32);
 memcpy(p.expected_binding,img.b,32);CHECK(pair(&p,&bad,&bs,&r,&rs,&plan));
 CHECK(read_fixture(dir,"too_long.json",&bad)&&bad.n==TR4_MANIFEST_MAX+1);
 CHECK(read_fixture(dir,"too_long.sig",&bs)&&bs.n==64);
 CHECK(!pair(&p,&bad,&bs,&r,&rs,&plan));memcpy(p.expected_binding,expected,32);

 const char *names[]={"duplicate","unknown","core_duplicate","core_unknown","overflow","u32_overflow","trailing","leading_zero","invalid_version","invalid_name","null_name","bad_digest","null_core","missing_field","trailing_comma","float_sequence","invalid_utf8",
 "wrong_chip","wrong_profile","wrong_runtime","wrong_layout","replay","epoch","downgrade","old_image","same_image","wrong_cpu","seq_mismatch","epoch_mismatch","too_large","component"};
 for(size_t i=0;i<sizeof(names)/sizeof(names[0]);i++){
  char fn[80];snprintf(fn,sizeof(fn),"%s.json",names[i]);CHECK(read_fixture(dir,fn,&bad));
  snprintf(fn,sizeof(fn),"%s.sig",names[i]);CHECK(read_fixture(dir,fn,&bs)&&bs.n==64);
  uint8_t h[32];CHECK(tr4_sha256(bad.b,bad.n,h)&&tr4_verify_p256(p.main_key.public_key,h,bs.b));
  if(i>=17){
   /* Match the *invalid* manifest bytes' synthetic raw binding to prove
      authorization rejection is semantic, not just digest mismatch. */
   snprintf(fn,sizeof(fn),"%s.binding",names[i]);CHECK(read_fixture(dir,fn,&img)&&img.n==32);
   memcpy(p.expected_binding,img.b,32);
  }
  CHECK(!pair(&p,&bad,&bs,&r,&rs,&plan));
  if(i<17||!strcmp(names[i],"component"))CHECK(!tr4_parse(bad.b,bad.n,&x));
  else CHECK(tr4_parse(bad.b,bad.n,&x));
  memcpy(p.expected_binding,expected,32);
 }
 CHECK(pair(&p,&m,&ms,&r,&rs,&plan));
 puts("C signed JSON, Rust journal binding, signed negatives, role/base/image checks passed.");return 0;
}
