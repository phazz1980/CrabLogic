#include "receiver.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CHECK(x) do{if(!(x)){fprintf(stderr,"check failed line %d\n",__LINE__);return 1;}}while(0)
typedef struct{uint8_t b[TR4_MANIFEST_MAX+1];size_t n;} raw;
static bool file(const char *dir,const char *name,raw *r){
 char path[512];int k=snprintf(path,sizeof(path),"%s/%s",dir,name);
 if(k<0||(size_t)k>=sizeof(path))return false;
 FILE *f=fopen(path,"rb");if(!f)return false;r->n=fread(r->b,1,sizeof(r->b),f);
 bool ok=!ferror(f)&&(r->n<sizeof(r->b)?feof(f):fgetc(f)==EOF);fclose(f);return ok;
}
static bool policy(const char *dir,tr4_policy *p){
 memset(p,0,sizeof(*p));
 strcpy_s(p->board,sizeof(p->board),"test-board");strcpy_s(p->chip,sizeof(p->chip),"esp32c6");
 strcpy_s(p->cpu,sizeof(p->cpu),"rv32imc");strcpy_s(p->profile,sizeof(p->profile),"full");
 strcpy_s(p->runtime,sizeof(p->runtime),"idf53");strcpy_s(p->base_version,sizeof(p->base_version),"1.0.0-rc.2+001");
 strcpy_s(p->main_key.id,sizeof(p->main_key.id),"release");strcpy_s(p->rec_key.id,sizeof(p->rec_key.id),"recovery");
 p->base_sequence=1;p->base_epoch=1;p->flash_bytes=TR4_FLASH_BYTES;
 p->main_offset=TR4_MAIN_OFFSET;p->main_bytes=TR4_MAIN_BYTES;p->rec_offset=TR4_REC_OFFSET;p->rec_bytes=TR4_REC_BYTES;
 p->metadata_free=4096;p->metadata_required=256;p->authenticated=p->core_right=p->components_right=p->base_valid=true;
 raw r;
 if(!file(dir,"base.fixture",&r)||r.n!=32)return false;
 memcpy(p->base_digest,r.b,32);
 if(!file(dir,"binding.fixture",&r)||r.n!=32)return false;
 memcpy(p->expected_binding,r.b,32);
 if(!file(dir,"main.pub",&r)||r.n!=65)return false;
 memcpy(p->main_key.public_key,r.b,65);
 if(!file(dir,"recovery.pub",&r)||r.n!=65)return false;
 memcpy(p->rec_key.public_key,r.b,65);return true;
}
typedef enum {NONE,LOAD_FAIL,AUTH_FAIL,AUTH_STALE,BEGIN_FAIL,WRITE_FAIL,WRITE_SECOND,FINISH_FAIL,READ_FAIL,READ_CORRUPT,STAGE_FAIL,STAGE_STALE,TRIAL_FAIL,TRIAL_STALE,SELECT_FAIL} fault;
typedef struct{
 tr4_rx_snapshot snap;
 uint8_t bytes[8192];
 uint32_t expected,written;
 unsigned auth,begin,writes,finish,reads,stage,trial,select,abort,violations;
 fault fail;
} mem;
typedef struct{
 uint8_t b[2*TR4_MANIFEST_MAX+TR4_RX_HEADER_BYTES+128+8192+1];
 size_t n,at,limit,fragment;
 bool error;
} wire;
static int read_wire(void *ctx,uint8_t *out,size_t cap){
 wire *w=ctx;
 if(w->error)return -1;
 if(w->at>=w->n)return 0;
 size_t n=w->n-w->at;if(n>cap)n=cap;if(n>w->fragment)n=w->fragment;
 memcpy(out,w->b+w->at,n);w->at+=n;return (int)n;
}
static bool expired(void *ctx){wire *w=ctx;return w->limit&&w->at>=w->limit;}
static bool load(void *ctx,tr4_rx_snapshot *out){mem*m=ctx;if(m->fail==LOAD_FAIL)return false;*out=m->snap;return true;}
static bool equal_tx(const tr4_transaction*a,const tr4_transaction*b){return a->generation==b->generation&&a->revision==b->revision&&!memcmp(a->id,b->id,16);}
static bool auth(void *ctx,const tr4_transaction*t,const tr4_plan*p,tr4_transaction*o){
 mem*m=ctx;m->auth++;
 if(!equal_tx(t,&m->snap.tx)||memcmp(p->binding,m->snap.policy.expected_binding,32))m->violations++;
 if(m->fail==AUTH_FAIL)return false;
 *o=*t;if(m->snap.phase==TR4_RECOVERY_READY&&m->fail!=AUTH_STALE)o->revision++;
 m->snap.tx=*o;return true;
}
static bool begin(void *ctx,uint32_t size){
 mem*m=ctx;m->begin++;if(m->auth!=1||size>sizeof(m->bytes))m->violations++;
 m->expected=size;return m->fail!=BEGIN_FAIL;
}
static bool write_image(void *ctx,uint32_t off,const uint8_t*b,size_t n){
 mem*m=ctx;m->writes++;
 if(m->begin!=1||off!=m->written||n>TR4_RX_CHUNK||off+n>m->expected){m->violations++;return false;}
 if(m->fail==WRITE_FAIL||(m->fail==WRITE_SECOND&&m->writes==2)){memcpy(m->bytes+off,b,n/2);return false;}
 memcpy(m->bytes+off,b,n);m->written+=(uint32_t)n;return true;
}
static bool finish(void *ctx){mem*m=ctx;m->finish++;if(m->expected!=m->written)m->violations++;return m->fail!=FINISH_FAIL;}
static bool readback(void *ctx,uint32_t off,uint8_t*b,size_t n){
 mem*m=ctx;m->reads++;
 if(m->finish!=1||off+n>m->written){m->violations++;return false;}
 if(m->fail==READ_FAIL)return false;
 memcpy(b,m->bytes+off,n);if(m->fail==READ_CORRUPT)b[0]^=1;return true;
}
static void abort_write(void*ctx){((mem*)ctx)->abort++;}
static bool staged(void*ctx,const tr4_transaction*t,const tr4_plan*p,tr4_transaction*o){
 mem*m=ctx;m->stage++;if(!m->reads||!equal_tx(t,&m->snap.tx)||memcmp(p->binding,m->snap.policy.expected_binding,32))m->violations++;
 if(m->fail==STAGE_FAIL)return false;*o=*t;if(m->fail!=STAGE_STALE)o->revision++;m->snap.tx=*o;return true;
}
static bool trial(void*ctx,const tr4_transaction*t,const tr4_plan*p,tr4_transaction*o){
 mem*m=ctx;m->trial++;if(m->stage!=1||!equal_tx(t,&m->snap.tx)||memcmp(p->binding,m->snap.policy.expected_binding,32))m->violations++;
 if(m->fail==TRIAL_FAIL)return false;*o=*t;if(m->fail!=TRIAL_STALE)o->revision++;m->snap.tx=*o;return true;
}
static bool select_main(void*ctx,const tr4_transaction*t,const tr4_plan*p){
 mem*m=ctx;m->select++;if(m->trial!=1||!equal_tx(t,&m->snap.tx)||memcmp(p->binding,m->snap.policy.expected_binding,32))m->violations++;
 return m->fail!=SELECT_FAIL;
}
static const tr4_rx_io IO={read_wire,expired};
static const tr4_rx_backend BACKEND={load,auth,begin,write_image,finish,readback,abort_write,staged,trial,select_main};
static void le(uint8_t*p,uint64_t x,size_t n){for(size_t i=0;i<n;i++){p[i]=(uint8_t)x;x>>=8;}}
static bool frame(const char*dir,wire*w){
 static raw main,ms,rec,rs,img;
 if(!file(dir,"main.json",&main)||!file(dir,"main.sig",&ms)||!file(dir,"recovery.json",&rec)||
    !file(dir,"recovery.sig",&rs)||!file(dir,"main.payload",&img)||ms.n!=64||rs.n!=64)return false;
 memset(w,0,sizeof(*w));memcpy(w->b,"TR4RX1\0\0",8);
 le(w->b+8,main.n,4);le(w->b+12,rec.n,4);le(w->b+16,img.n,4);le(w->b+20,2,8);
 memset(w->b+28,1,16);le(w->b+44,4,4);w->n=48;
 raw *parts[]={&main,&ms,&rec,&rs,&img};
 for(size_t i=0;i<5;i++){memcpy(w->b+w->n,parts[i]->b,parts[i]->n);w->n+=parts[i]->n;}
 w->fragment=7;return true;
}
static void reset(mem*m,const tr4_policy*p){
 memset(m,0,sizeof(*m));m->snap.policy=*p;m->snap.tx.generation=2;m->snap.tx.revision=4;
 memset(m->snap.tx.id,1,16);m->snap.phase=TR4_RECOVERY_READY;
}
static bool no_write(const mem*m){return !m->begin&&!m->writes&&!m->finish&&!m->select&&!m->violations;}
int main(int argc,char**argv){
 CHECK(argc==3||argc==4);tr4_policy p;CHECK(policy(argv[1],&p));
 static mem m;static wire w;
 reset(&m,&p);CHECK(frame(argv[1],&w));
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_OK);
 CHECK(m.auth==1&&m.begin==1&&m.finish==1&&m.stage==1&&m.trial==1&&m.select==1&&!m.abort&&!m.violations);
 CHECK(m.snap.tx.revision==7);
 reset(&m,&p);CHECK(frame(argv[1],&w));m.snap.phase=TR4_MAIN_WRITING;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_OK&&m.snap.tx.revision==6);
 /* Malformed lengths, stale tx, invalid signature/truncated headers. */
 const size_t offsets[]={0,8,12,16,20,28,44};
 for(size_t i=0;i<sizeof(offsets)/sizeof(offsets[0]);i++){
  reset(&m,&p);CHECK(frame(argv[1],&w));w.b[offsets[i]]^=0x80;
  CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 }
 reset(&m,&p);CHECK(frame(argv[1],&w));le(w.b+8,TR4_MANIFEST_MAX+1,4);
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 reset(&m,&p);CHECK(frame(argv[1],&w));le(w.b+16,TR4_MAIN_BYTES+1,4);
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 reset(&m,&p);CHECK(frame(argv[1],&w));
 size_t first_len=(size_t)w.b[8]|((size_t)w.b[9]<<8)|((size_t)w.b[10]<<16)|((size_t)w.b[11]<<24);
 w.b[48+first_len]^=1; /* actual signature tamper */
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_VERIFY&&no_write(&m)&&!m.auth);
 reset(&m,&p);CHECK(frame(argv[1],&w));w.n=48+first_len+63;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_IO&&no_write(&m)&&!m.auth);
 reset(&m,&p);CHECK(frame(argv[1],&w));w.n=48+3;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 reset(&m,&p);CHECK(frame(argv[1],&w));w.limit=52;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 reset(&m,&p);CHECK(frame(argv[1],&w));m.snap.policy.main_key=m.snap.policy.rec_key;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 reset(&m,&p);CHECK(frame(argv[1],&w));m.snap.policy.expected_binding[0]^=1;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 reset(&m,&p);CHECK(frame(argv[1],&w));m.snap.tx.revision=UINT32_MAX;le(w.b+44,UINT32_MAX,4);
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 for(fault f=LOAD_FAIL;f<=AUTH_STALE;f++){
  reset(&m,&p);CHECK(frame(argv[1],&w));m.fail=f;
  CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&no_write(&m));
 }
 /* Post-authorization faults may write partial main, NEVER select. */
 for(fault f=BEGIN_FAIL;f<=TRIAL_STALE;f++){
  if(f==WRITE_SECOND)continue;
  reset(&m,&p);CHECK(frame(argv[1],&w));m.fail=f;
  CHECK(tr4_receive(&IO,&w,&BACKEND,&m)!=TR4_RX_OK&&m.begin==1&&!m.select&&m.abort==1&&!m.violations);
 }
 reset(&m,&p);CHECK(frame(argv[1],&w));m.fail=SELECT_FAIL;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_SELECT&&m.select==1&&m.abort==1&&!m.violations);
 reset(&m,&p);CHECK(frame(argv[1],&w));w.b[w.n-1]^=1;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_IMAGE&&!m.finish&&!m.select&&m.abort==1);
 reset(&m,&p);CHECK(frame(argv[1],&w));w.b[w.n++]=0;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_IMAGE&&!m.finish&&!m.select&&m.abort==1);
 reset(&m,&p);CHECK(frame(argv[1],&w));w.n--;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_IO&&!m.finish&&!m.select&&m.abort==1);
 reset(&m,&p);CHECK(frame(argv[1],&w));w.limit=w.n-2;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_IO&&m.begin==1&&!m.select&&m.abort==1);
 /* Independent Rust signed 6144B synthetic payload exercises all 3 chunks. */
 CHECK(policy(argv[2],&p));reset(&m,&p);CHECK(frame(argv[2],&w));
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_OK&&m.written==6144&&m.writes==3&&m.reads==3&&!m.violations);
 reset(&m,&p);CHECK(frame(argv[2],&w));m.fail=WRITE_SECOND;
 CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_WRITE&&m.written==2048&&m.writes==2&&!m.select&&m.abort==1&&!m.violations);
 /* Optional actual Rust host sender frame. Independently constructed C
    frame() must match every byte, then run real receiver on Rust bytes. */
 if(argc==4){
  static raw external;CHECK(file(argv[3],"sender.frame",&external));
  reset(&m,&p);CHECK(frame(argv[2],&w));
  CHECK(external.n==w.n&&!memcmp(external.b,w.b,w.n));
  memcpy(w.b,external.b,external.n);w.n=external.n;
  CHECK(tr4_receive(&IO,&w,&BACKEND,&m)==TR4_RX_OK&&m.written==6144&&m.writes==3&&m.reads==3&&!m.violations);
  puts("Rust host sender frame bit-identical and accepted by C receiver");
 }
 puts("integrated signed receiver framing/authorization, partial writes, readback and journal tests passed");
 return 0;
}
