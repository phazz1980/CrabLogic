#include "handshake.h"
#include "journal.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <bcrypt.h>
static void file(const char *dir,const char *name,uint8_t *b,size_t n){
 char path[512];assert(snprintf(path,sizeof(path),"%s/%s",dir,name)>0);FILE *f=NULL;
 assert(!fopen_s(&f,path,"rb")&&f);assert(fread(b,1,n,f)==n&&fgetc(f)==EOF);fclose(f);
}
static size_t readall(const char *dir,const char *name,uint8_t *b,size_t cap){
 char path[512];assert(snprintf(path,sizeof(path),"%s/%s",dir,name)>0);FILE *f=NULL;
 assert(!fopen_s(&f,path,"rb")&&f);size_t n=fread(b,1,cap,f);assert(fgetc(f)==EOF);fclose(f);return n;
}
static void save(const char *dir,const char *name,const uint8_t *b,size_t n){
 char path[512];assert(snprintf(path,sizeof(path),"%s/%s",dir,name)>0);FILE *f=NULL;
 assert(!fopen_s(&f,path,"wb")&&f);assert(fwrite(b,1,n,f)==n);fclose(f);
}
static void anchor(const char *journals,const char *name,tr4_anchor *a){uint8_t raw[56];file(journals,name,raw,56);assert(tr4_decode_anchor(raw,56,a));}
static bool nonce(void *ctx,uint8_t out[32]){(void)ctx;memset(out,0x55,32);return true;}
static void state(tr4_handshake_state *s,const char *grants,const char *journals,const char *images,unsigned op,const char *name,tr4_jphase phase,uint64_t boot){
 memset(s,0,sizeof(*s));file(grants,"authority.pub",s->pins.authority,65);file(grants,"device.pub",s->device_public_key,65);
 file(images,"main.pub",s->pins.main,65);file(images,"recovery.pub",s->pins.recovery,65);
 assert(tr4_sha256((const uint8_t *)"test-board",10,s->pins.board_hash));anchor(journals,name,&s->expected.anchor);
 s->expected.op=(tr4_grant_op)op;s->expected.operation.phase=phase;s->expected.operation.generation=2;s->expected.operation.revision=s->expected.anchor.revision;
 memset(s->expected.operation.id,1,16);file(journals,"binding.fixture",s->expected.operation.binding,32);
 s->expected.operation.journal_boot_id=42;s->expected.operation.local_boot_id=boot;
 uint8_t image[1024];size_t n=readall(images,"recovery.payload",image,sizeof(image));s->observation.recovery_image.bytes=(uint32_t)n;
 assert(tr4_sha256(image,n,s->observation.recovery_image.sha256));s->observation.running=s->observation.selected=2;
 s->observation.confirmed=s->observation.maintenance=s->observation.authenticated=s->observation.core=s->observation.components=true;
}
static bool sign_test(void *raw,const uint8_t hash[32],uint8_t sig[64]){
 const uint8_t *public_key=raw;BCRYPT_ALG_HANDLE alg=NULL;BCRYPT_KEY_HANDLE key=NULL;
 struct {BCRYPT_ECCKEY_BLOB header;uint8_t xy[64],d[32];} blob;
 blob.header.dwMagic=BCRYPT_ECDSA_PRIVATE_P256_MAGIC;blob.header.cbKey=32;memcpy(blob.xy,public_key+1,64);memset(blob.d,10,32);
 DWORD n=0;if(BCryptOpenAlgorithmProvider(&alg,BCRYPT_ECDSA_P256_ALGORITHM,NULL,0)<0)return false;
 bool ok=BCryptImportKeyPair(alg,NULL,BCRYPT_ECCPRIVATE_BLOB,&key,(PUCHAR)&blob,sizeof(blob),0)>=0&&
 BCryptSignHash(key,NULL,(PUCHAR)hash,32,sig,64,&n,0)>=0&&n==64;
 SecureZeroMemory(&blob,sizeof(blob));if(key)BCryptDestroyKey(key);BCryptCloseAlgorithmProvider(alg,0);return ok;
}
typedef enum {NORMAL,NO_AUTH,BAD_CHALLENGE_LEN,ZERO_CHALLENGE,WRONG_NONCE_GRANT,WRONG_SIG_GRANT,SHORT_GRANT,LONG_GRANT,NO_END,BEFORE_SIGN_CHANGED,AFTER_SIGN_CHANGED,BEFORE_SIGN_ROLE,AFTER_SIGN_ROLE,CLOCK_EXPIRED,SIGN_DENY,BAD_PREFLIGHT,BAD_SNAPSHOT} fault;
typedef struct{
 tr4_handshake_state state;tr4_handshake_provider adapter;tr4_device_provider provider;
 const char *grants,*images;fault fail;unsigned observed,auth,challenge,report,signed_count,preflight,mutations,begin,writes,select;
 uint64_t now;
} fake;
static bool observe(void *v,tr4_handshake_state *s){
 fake *f=v;f->observed++;*s=f->state;
 if((f->fail==BEFORE_SIGN_CHANGED&&f->observed==2)||(f->fail==AFTER_SIGN_CHANGED&&f->observed==3))s->expected.operation.local_boot_id++;
 if((f->fail==BEFORE_SIGN_ROLE&&f->observed==2)||(f->fail==AFTER_SIGN_ROLE&&f->observed==3))s->pins.recovery[5]^=1;
 return true;
}
static bool auth(void *v,const uint8_t key[65]){fake *f=v;f->auth++;return f->fail!=NO_AUTH&&!memcmp(key,f->state.pins.authority,65);}
static bool challenge_cb(void *v,const uint8_t req[188],uint8_t c[32],size_t *n){
 fake *f=v;f->challenge++;uint8_t fixture[252];file(f->grants,"current.grant",fixture,252);assert(!memcmp(req,fixture,188));
 memset(c,f->fail==ZERO_CHALLENGE?0:0x66,32);*n=f->fail==BAD_CHALLENGE_LEN?31:32;return true;
}
static bool report(void *v,const uint8_t *body,size_t n,const uint8_t sig[64],uint8_t reply[252],size_t *len,bool *end){
 fake *f=v;f->report++;uint8_t expected[304],digest[32];file(f->grants,"dev-current.body",expected,sizeof(expected));
 assert(n==304&&!memcmp(body,expected,n)&&tr4_sha256(body,n,digest)&&tr4_verify_p256(f->state.device_public_key,digest,sig));
 file(f->grants,f->fail==WRONG_NONCE_GRANT?"nonce.grant":"current.grant",reply,252);
 if(f->fail==WRONG_SIG_GRANT)reply[251]^=1;
 *len=f->fail==SHORT_GRANT?251:f->fail==LONG_GRANT?253:252;*end=f->fail!=NO_END;
 if(f->fail==CLOCK_EXPIRED)f->now=TR4_GRANT_TTL_US+100;
 return true;
}
static bool clock_cb(void *v,uint64_t *n){fake *f=v;*n=f->now;return true;}
static bool sign_cb(void *v,const uint8_t hash[32],uint8_t sig[64]){fake *f=v;f->signed_count++;return f->fail!=SIGN_DENY&&sign_test(f->state.device_public_key,hash,sig);}
static bool candidate(void *v){fake *f=v;f->preflight++;return f->fail!=BAD_PREFLIGHT;}
static bool snapshot(void *v,const tr4_handshake_state *s,tr4_rx_snapshot *out){
 fake *f=v;out->tx.generation=s->expected.anchor.generation;out->tx.revision=s->expected.anchor.revision;memcpy(out->tx.id,s->expected.operation.id,16);
 out->phase=TR4_RECOVERY_READY;tr4_policy *p=&out->policy;
 strcpy_s(p->board,65,"test-board");strcpy_s(p->chip,65,"esp32c6");strcpy_s(p->cpu,65,"rv32imc");strcpy_s(p->profile,65,"full");
 strcpy_s(p->runtime,65,"idf53");strcpy_s(p->base_version,65,"1.0.0-rc.2+001");strcpy_s(p->main_key.id,65,"release");strcpy_s(p->rec_key.id,65,"recovery");
 p->base_sequence=1;p->base_epoch=1;p->flash_bytes=TR4_FLASH_BYTES;p->main_offset=TR4_MAIN_OFFSET;p->main_bytes=TR4_MAIN_BYTES;
 p->rec_offset=TR4_REC_OFFSET;p->rec_bytes=TR4_REC_BYTES;p->metadata_free=4096;p->metadata_required=256;
 p->authenticated=p->core_right=p->components_right=p->base_valid=true;
 file(f->images,"base.fixture",p->base_digest,32);memcpy(p->expected_binding,s->expected.operation.binding,32);
 memcpy(p->main_key.public_key,s->pins.main,65);memcpy(p->rec_key.public_key,s->pins.recovery,65);
 if(f->fail==BAD_SNAPSHOT)p->expected_binding[0]^=1;
 return true;
}
static const tr4_handshake_io io={auth,challenge_cb,report};
static const tr4_handshake_local local={observe,nonce,clock_cb,sign_cb};
static void reset(fake *f,const tr4_handshake_state *s,const char *grants,const char *images,fault fail){
 memset(f,0,sizeof(*f));f->state=*s;f->grants=grants;f->images=images;f->fail=fail;f->now=100;
 f->adapter.io=&io;f->adapter.ioctx=f;f->adapter.local=&local;f->adapter.localctx=f;
 f->adapter.snapshot=snapshot;f->adapter.local_preflight=candidate;
 assert(tr4_handshake_provider_init(&f->adapter,&f->provider));
}
typedef struct {uint8_t bytes[2*TR4_MANIFEST_MAX+8192];size_t n,at;} wire;
static int read_wire(void *v,uint8_t *out,size_t cap){wire *w=v;size_t n=w->n-w->at;if(n>cap)n=cap;if(n>7)n=7;memcpy(out,w->bytes+w->at,n);w->at+=n;return (int)n;}
static bool expired(void *v){(void)v;return false;}
static void put(uint8_t *p,uint64_t x,size_t n){for(size_t i=0;i<n;i++){p[i]=(uint8_t)x;x>>=8;}}
static void frame(wire *w,const char *images){
 memset(w,0,sizeof(*w));memcpy(w->bytes,"TR4RX1\0\0",8);w->n=48;
 size_t n=readall(images,"main.json",w->bytes+w->n,TR4_MANIFEST_MAX);put(w->bytes+8,n,4);w->n+=n;
 file(images,"main.sig",w->bytes+w->n,64);w->n+=64;
 n=readall(images,"recovery.json",w->bytes+w->n,TR4_MANIFEST_MAX);put(w->bytes+12,n,4);w->n+=n;
 file(images,"recovery.sig",w->bytes+w->n,64);w->n+=64;
 n=readall(images,"main.payload",w->bytes+w->n,8192);put(w->bytes+16,n,4);w->n+=n;put(w->bytes+20,2,8);memset(w->bytes+28,1,16);put(w->bytes+44,4,4);
}
static bool load_rx(void *v,tr4_rx_snapshot *out){fake *f=v;return f->provider.load(f->provider.ctx,out);}
static bool transition(void *v,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *out){fake *f=v;f->mutations++;return f->provider.authorize_write(f->provider.ctx,tx,plan,out);}
static bool begin(void *v,uint32_t n){(void)n;((fake*)v)->begin++;return false;}
static bool write_image(void *v,uint32_t off,const uint8_t *data,size_t n){(void)off;(void)data;(void)n;((fake*)v)->writes++;return false;}
static bool finish(void *v){(void)v;return false;}
static bool readback(void *v,uint32_t off,uint8_t *data,size_t n){(void)v;(void)off;(void)data;(void)n;return false;}
static void abort_rx(void *v){(void)v;}
static bool select_main(void *v,const tr4_transaction *tx,const tr4_plan *plan){(void)tx;(void)plan;((fake*)v)->select++;return false;}
static const tr4_rx_io rxio={read_wire,expired};
static const tr4_rx_backend rx={load_rx,transition,begin,write_image,finish,readback,abort_rx,transition,transition,select_main};
int main(int argc,char **argv){
 assert(argc==5);const char *grants=argv[1],*journals=argv[2],*images=argv[3],*output=argv[4];tr4_handshake_state s;tr4_grant_session g;
 static const char *names[]={"current","write","staged","trial"},*anchors[]={"ready.anchor","ready.anchor","writing.anchor","main_staged.anchor"},*next[]={"","writing.anchor","main_staged.anchor","trial.anchor"};
 static const tr4_jphase phases[]={TR4_J_RECOVERY_READY,TR4_J_RECOVERY_READY,TR4_J_MAIN_WRITING,TR4_J_MAIN_STAGED};
 const size_t lengths[]={304,425,414,378};uint8_t challenge[32];memset(challenge,0x66,32);
 for(unsigned i=0;i<4;i++){
  state(&s,grants,journals,images,i+1,anchors[i],phases[i],i?42:43);memset(&g,0,sizeof(g));uint8_t req[188],body[TR4_DEVICE_BODY_MAX],expected[TR4_DEVICE_BODY_MAX],sig[64],rs[64],digest[32];size_t n=0;
  assert(tr4_grant_begin(&g,&s.pins,&s.expected,100,nonce,NULL,req));
  tr4_prepared pr={0};if(i){
   anchor(journals,next[i],&pr.anchor);pr.kind=(tr4_prepared_kind)(i+1);pr.generation=2;pr.revision=s.expected.anchor.revision;memset(pr.id,1,16);
   if(i==1){pr.image=s.observation.recovery_image;pr.boot_id=42;pr.running=pr.selected=2;pr.confirmed=true;}
   if(i==2){uint8_t img[8192];size_t len=readall(images,"main.payload",img,sizeof(img));pr.image.bytes=(uint32_t)len;assert(tr4_sha256(img,len,pr.image.sha256));}
  }
  assert(tr4_device_sign(&s,req,challenge,i?&pr:NULL,sign_test,s.device_public_key,body,&n,sig)&&n==lengths[i]);
  char name[64];snprintf(name,sizeof(name),"dev-%s.body",names[i]);file(grants,name,expected,n);assert(!memcmp(body,expected,n));
  snprintf(name,sizeof(name),"dev-%s.sig",names[i]);file(grants,name,rs,64);assert(tr4_sha256(body,n,digest)&&tr4_verify_p256(s.device_public_key,digest,rs));
  snprintf(name,sizeof(name),"c-dev-%s.body",names[i]);save(output,name,body,n);snprintf(name,sizeof(name),"c-dev-%s.sig",names[i]);save(output,name,sig,64);
  if(i){
   tr4_prepared bad=pr;bad.anchor.revision++;assert(!tr4_device_body(&s,req,challenge,&bad,body,&n));
   bad=pr;bad.id[0]^=1;assert(!tr4_device_body(&s,req,challenge,&bad,body,&n));
   bad=pr;bad.anchor.slot=s.expected.anchor.slot;assert(!tr4_device_body(&s,req,challenge,&bad,body,&n));
   bad=pr;bad.kind=TR4_PREP_NONE;assert(!tr4_device_body(&s,req,challenge,&bad,body,&n));
   if(i==1){bad=pr;bad.boot_id++;assert(!tr4_device_body(&s,req,challenge,&bad,body,&n));bad=pr;bad.image.sha256[0]^=1;assert(!tr4_device_body(&s,req,challenge,&bad,body,&n));}
   if(i==2){bad=pr;bad.image.bytes=0;assert(!tr4_device_body(&s,req,challenge,&bad,body,&n));}
  }
  uint8_t invalid_req[188];memcpy(invalid_req,req,188);invalid_req[44]^=1;
  assert(!tr4_device_body(&s,invalid_req,challenge,i?&pr:NULL,body,&n));
  tr4_handshake_state untrusted=s;untrusted.observation.confirmed=false;
  assert(!tr4_device_body(&untrusted,req,challenge,i?&pr:NULL,body,&n));
  untrusted=s;memcpy(untrusted.device_public_key,s.pins.authority,65);
  assert(!tr4_device_body(&untrusted,req,challenge,i?&pr:NULL,body,&n));
 }
 /* Real Rust fixture for the fresh A-slot confirmation. */
 state(&s,grants,journals,images,6,"trial.anchor",TR4_J_MAIN_TRIAL,43);
 uint8_t main_img[8192],raw_record[4096],canonical[4096],request[188],actual[TR4_DEVICE_BODY_MAX],expected[423],signature[64],rustsig[64],hash[32];size_t main_n=readall(images,"main.payload",main_img,sizeof(main_img)),actual_n=0;
 s.observation.recovery_image.bytes=(uint32_t)main_n;assert(tr4_sha256(main_img,main_n,s.observation.recovery_image.sha256));s.observation.running=s.observation.selected=1;
 tr4_journal j,nj;file(journals,"trial.b",raw_record,4096);assert(tr4_decode_record(raw_record,4096,&s.expected.anchor,&j));
 tr4_prepared confirm={.kind=TR4_PREP_CONFIRM,.generation=j.generation,.revision=j.revision,.image=s.observation.recovery_image,.boot_id=43,.confirmed=true};memcpy(confirm.id,j.id,16);
 assert(tr4_lab_next_record(&s.expected.anchor,&j,TR4_J_MAIN_CONFIRMED,43,canonical,&confirm.anchor,&nj));
 assert(!tr4_lab_next_record(&s.expected.anchor,&j,TR4_J_MAIN_CONFIRMED,42,canonical,&confirm.anchor,&nj));
 memset(&g,0,sizeof(g));assert(tr4_grant_begin(&g,&s.pins,&s.expected,100,nonce,NULL,request));
 assert(tr4_device_sign(&s,request,challenge,&confirm,sign_test,s.device_public_key,actual,&actual_n,signature)&&actual_n==423);
 file(output,"dev-confirm.body",expected,423);assert(!memcmp(actual,expected,423));file(output,"dev-confirm.sig",rustsig,64);assert(tr4_sha256(actual,actual_n,hash)&&tr4_verify_p256(s.device_public_key,hash,rustsig));
 save(output,"c-dev-confirm.body",actual,actual_n);save(output,"c-dev-confirm.sig",signature,64);
 assert(!tr4_device_body(&s,request,challenge,NULL,actual,&actual_n));
 tr4_prepared wrong=confirm;wrong.boot_id=42;assert(!tr4_device_body(&s,request,challenge,&wrong,actual,&actual_n));
 wrong=confirm;wrong.image.sha256[0]^=1;assert(!tr4_device_body(&s,request,challenge,&wrong,actual,&actual_n));
 s.observation.running=2;assert(!tr4_device_body(&s,request,challenge,&confirm,actual,&actual_n));
 state(&s,grants,journals,images,1,"ready.anchor",TR4_J_RECOVERY_READY,43);static fake f;static wire w;tr4_rx_snapshot snap;
 reset(&f,&s,grants,images,NORMAL);assert(!f.provider.load(f.provider.ctx,&snap)&&!f.auth);
 assert(tr4_handshake_provider_preflight(&f.adapter)&&!f.auth);
 assert(!f.provider.load(f.provider.ctx,&snap)&&!f.auth);
 assert(tr4_handshake_provider_post_connect(&f.adapter)&&!f.auth);
 assert(f.provider.load(f.provider.ctx,&snap)&&f.auth==2&&f.challenge==1&&f.report==1&&snap.tx.revision==4);
 assert(!f.provider.load(f.provider.ctx,&snap)&&f.challenge==1); // repeated nonce
 for(fault fail=NO_AUTH;fail<=BAD_SNAPSHOT;fail++){
  reset(&f,&s,grants,images,fail);
  if(fail==BAD_PREFLIGHT){assert(!tr4_handshake_provider_preflight(&f.adapter)&&!tr4_handshake_provider_post_connect(&f.adapter));}
  else {assert(tr4_handshake_provider_preflight(&f.adapter)&&tr4_handshake_provider_post_connect(&f.adapter));}
  assert(!f.provider.load(f.provider.ctx,&snap)&&!snap.tx.generation);
  if(fail==BAD_PREFLIGHT)assert(!f.auth&&!f.challenge&&!f.signed_count&&!f.report);
  if(fail==NO_AUTH)assert(!f.challenge&&!f.signed_count);
  if(fail==BAD_CHALLENGE_LEN||fail==ZERO_CHALLENGE||fail==BEFORE_SIGN_CHANGED||fail==BEFORE_SIGN_ROLE)assert(!f.signed_count&&!f.report);
 }
 reset(&f,&s,grants,images,NORMAL);assert(tr4_handshake_provider_preflight(&f.adapter)&&tr4_handshake_provider_post_connect(&f.adapter));frame(&w,images);
 assert(tr4_receive(&rxio,&w,&rx,&f)==TR4_RX_JOURNAL&&f.mutations==1&&f.report==1&&!f.begin&&!f.writes&&!f.select);
 reset(&f,&s,grants,images,NO_AUTH);assert(tr4_handshake_provider_preflight(&f.adapter)&&tr4_handshake_provider_post_connect(&f.adapter));frame(&w,images);
 assert(tr4_receive(&rxio,&w,&rx,&f)==TR4_RX_POLICY&&!f.mutations&&!f.begin&&!f.writes&&!f.select);
 puts("Rust/C transcript parity 5 variants; CNG signing/verification, preflight-before-auth, fake IO grant and actual receiver no-write tests passed.");
}
