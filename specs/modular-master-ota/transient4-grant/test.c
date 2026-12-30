#include "grant.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
static void readfile(const char *dir,const char *name,uint8_t *b,size_t n){
 char path[512];assert(snprintf(path,sizeof(path),"%s/%s",dir,name)>0);FILE *f=NULL;
 assert(!fopen_s(&f,path,"rb")&&f);assert(fread(b,1,n,f)==n&&fgetc(f)==EOF);fclose(f);
}
static bool nonce(void *ctx,uint8_t *out){memset(out,*(uint8_t *)ctx,32);return true;}
static bool fail_nonce(void *ctx,uint8_t *out){(void)ctx;memset(out,0,32);return false;}
static void pin_load(tr4_grant_pins *p,const char *grants,const char *keys){
 readfile(grants,"authority.pub",p->authority,65);readfile(keys,"main.pub",p->main,65);readfile(keys,"recovery.pub",p->recovery,65);
 assert(tr4_sha256((const uint8_t *)"test-board",10,p->board_hash));
}
static void expected(tr4_grant_expected *e,const char *journals,const char *file,tr4_grant_op op,tr4_jphase phase){
 uint8_t a[56];memset(e,0,sizeof(*e));readfile(journals,file,a,56);assert(tr4_decode_anchor(a,56,&e->anchor));
 e->op=op;e->operation.phase=phase;e->operation.generation=e->anchor.generation;e->operation.revision=e->anchor.revision;
 e->operation.journal_boot_id=42;e->operation.local_boot_id=43;memset(e->operation.id,1,16);readfile(journals,"binding.fixture",e->operation.binding,32);
}
static void start(tr4_grant_session *s,const tr4_grant_pins *p,const tr4_grant_expected *e,uint8_t *body){
 uint8_t v=0x55;memset(s,0,sizeof(*s));assert(tr4_grant_begin(s,p,e,100,nonce,&v,body));
}
static void bad(const tr4_grant_pins *p,const tr4_grant_expected *e,const uint8_t *reply,size_t n,uint64_t t){
 tr4_grant_session s;uint8_t b[188];start(&s,p,e,b);
 assert(!tr4_grant_verify(&s,p,e,reply,n,t)&&!s.active);
 assert(!tr4_grant_verify(&s,p,e,reply,n,t));
}
int main(int argc,char **argv){
 assert(argc==4);
 const char *grants=argv[1],*journals=argv[2],*keys=argv[3];
 tr4_grant_pins p;pin_load(&p,grants,keys);
 tr4_grant_expected e;tr4_grant_session s;uint8_t body[188],reply[253],v=0x55;
 static const char *names[]={"current.grant","write.grant","staged.grant","trial.grant","select.grant"};
 static const char *anchors[]={"ready.anchor","ready.anchor","writing.anchor","main_staged.anchor","trial.anchor"};
 static const tr4_jphase phases[]={TR4_J_RECOVERY_READY,TR4_J_RECOVERY_READY,TR4_J_MAIN_WRITING,TR4_J_MAIN_STAGED,TR4_J_MAIN_TRIAL};
 for(unsigned i=0;i<5;i++){
  expected(&e,journals,anchors[i],(tr4_grant_op)(i+1),phases[i]);readfile(grants,names[i],reply,252);
  start(&s,&p,&e,body);assert(!memcmp(body,reply,188));
  assert(tr4_grant_verify(&s,&p,&e,reply,252,101)&&!s.active);
  assert(!tr4_grant_verify(&s,&p,&e,reply,252,102));
  assert(!tr4_grant_begin(&s,&p,&e,102,nonce,&v,body)); // immediate repeat
 }
 expected(&e,journals,"ready.anchor",TR4_GRANT_MAIN_WRITE,TR4_J_RECOVERY_READY);readfile(grants,"write.grant",reply,252);
 bad(&p,&e,reply,251,101);bad(&p,&e,reply,253,101);bad(&p,&e,NULL,0,101);
 bad(&p,&e,reply,252,99);bad(&p,&e,reply,252,100+TR4_GRANT_TTL_US);
 start(&s,&p,&e,body);assert(tr4_grant_verify(&s,&p,&e,reply,252,100+TR4_GRANT_TTL_US-1));
 start(&s,&p,&e,body);assert(!tr4_grant_begin(&s,&p,&e,101,nonce,&v,body));assert(tr4_grant_verify(&s,&p,&e,reply,252,101));
 start(&s,&p,&e,body);tr4_grant_cancel(&s);assert(!tr4_grant_verify(&s,&p,&e,reply,252,101));
 v=0x56;assert(tr4_grant_begin(&s,&p,&e,102,nonce,&v,body));assert(!tr4_grant_verify(&s,&p,&e,reply,252,103)); // old reply vs new nonce
 memset(&s,0,sizeof(s));v=0;assert(!tr4_grant_begin(&s,&p,&e,100,nonce,&v,body));assert(!s.active);
 assert(!tr4_grant_begin(&s,&p,&e,100,fail_nonce,NULL,body));assert(!s.active);
 v=0x55;assert(!tr4_grant_begin(&s,&p,&e,UINT64_MAX,nonce,&v,body));
 tr4_grant_pins wrong=p;memcpy(wrong.authority,p.main,65);assert(!tr4_grant_begin(&s,&wrong,&e,100,nonce,&v,body));
 memcpy(wrong.main,p.authority,65);bad(&wrong,&e,reply,252,101); // valid pinned curve but wrong signer
 wrong=p;memcpy(wrong.authority,p.recovery,65);assert(!tr4_grant_begin(&s,&wrong,&e,100,nonce,&v,body));
 memcpy(wrong.recovery,p.authority,65);bad(&wrong,&e,reply,252,101);
 start(&s,&p,&e,body);wrong=p;wrong.board_hash[0]^=1;assert(!tr4_grant_verify(&s,&wrong,&e,reply,252,101));
 start(&s,&p,&e,body);wrong=p;memcpy(wrong.authority,p.main,65);memcpy(wrong.main,p.authority,65);
 assert(!tr4_grant_verify(&s,&wrong,&e,reply,252,101));
 tr4_grant_expected stale=e;stale.operation.phase=TR4_J_MAIN_TRIAL;
 assert(!tr4_grant_begin(&s,&p,&stale,100,nonce,&v,body));
 stale=e;stale.op=TR4_GRANT_SELECT_MAIN;assert(!tr4_grant_begin(&s,&p,&stale,100,nonce,&v,body));
 stale=e;stale.anchor.revision++;assert(!tr4_grant_begin(&s,&p,&stale,100,nonce,&v,body));
 stale=e;stale.operation.local_boot_id=41;assert(!tr4_grant_begin(&s,&p,&stale,100,nonce,&v,body));
 start(&s,&p,&e,body);stale=e;stale.anchor.revision++;stale.operation.revision++;
 assert(!tr4_grant_verify(&s,&p,&stale,reply,252,101));
 start(&s,&p,&e,body);stale=e;stale.operation.local_boot_id++;
 assert(!tr4_grant_verify(&s,&p,&stale,reply,252,101));
 start(&s,&p,&e,body);stale=e;stale.operation.phase=TR4_J_MAIN_WRITING;
 assert(!tr4_grant_verify(&s,&p,&stale,reply,252,101));
 // Body unchanged, signature only tamper (cryptographic reject).
 reply[251]^=1;bad(&p,&e,reply,252,101);
 // Rust separately signs these intentionally wrong requests with authority key.
 static const char *wrong_names[]={"wrong_op.grant","slot.grant","reserved.grant","generation.grant",
 "revision.grant","tx.grant","anchor.grant","binding.grant","board.grant",
 "boot.grant","nonce.grant","journal_boot.grant"};
 for(unsigned i=0;i<sizeof(wrong_names)/sizeof(wrong_names[0]);i++){
  readfile(grants,wrong_names[i],reply,252);uint8_t digest[32];
  assert(tr4_sha256(reply,188,digest)&&tr4_verify_p256(p.authority,digest,reply+188));
  bad(&p,&e,reply,252,101);
 }
 puts("Rust Authority issuer -> CNG grant verifier: all five operations and signed wrong-state, nonce, role, clock, replay/length rejects passed.");
}
