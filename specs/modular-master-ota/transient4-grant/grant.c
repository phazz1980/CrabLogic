#include "grant.h"
#include <string.h>
static void le32(uint8_t *p,uint32_t v){for(unsigned i=0;i<4;i++)p[i]=(uint8_t)(v>>(i*8));}
static void le64(uint8_t *p,uint64_t v){for(unsigned i=0;i<8;i++)p[i]=(uint8_t)(v>>(i*8));}
static bool nonzero(const uint8_t *p,size_t n){uint8_t x=0;for(size_t i=0;i<n;i++)x|=p[i];return x!=0;}
static bool phase_ok(tr4_grant_op op,tr4_jphase p){
 switch(op){
 case TR4_GRANT_READ:return p>=TR4_J_PREPARED&&p<=TR4_J_COMPLETE;
 case TR4_GRANT_MAIN_WRITE:return p==TR4_J_RECOVERY_READY||p==TR4_J_MAIN_WRITING;
 case TR4_GRANT_MAIN_STAGED:return p==TR4_J_MAIN_WRITING;
 case TR4_GRANT_MAIN_TRIAL:return p==TR4_J_MAIN_STAGED;
 case TR4_GRANT_SELECT_MAIN:case TR4_GRANT_MAIN_CONFIRM:return p==TR4_J_MAIN_TRIAL;
 case TR4_GRANT_BACKUP_DURABLE:return p==TR4_J_PREPARED;
 case TR4_GRANT_RECOVERY_OWN:return p==TR4_J_BACKUP_DURABLE;
 case TR4_GRANT_RECOVERY_STAGE:return p==TR4_J_RECOVERY_OWNED;
 case TR4_GRANT_SELECT_RECOVERY:case TR4_GRANT_RECOVERY_CONFIRM:return p==TR4_J_RECOVERY_STAGED;
 case TR4_GRANT_HANDOFF:return p==TR4_J_MAIN_CONFIRMED;
 case TR4_GRANT_RESTORE_OWN:return p==TR4_J_HANDOFF;
 case TR4_GRANT_RESTORE_COMPLETE:return p==TR4_J_RESTORING;
 default:return false;
 }
}
static bool pin_ok(const tr4_grant_pins *p){
 return p&&p->authority[0]==4&&p->main[0]==4&&p->recovery[0]==4&&
 nonzero(p->authority+1,64)&&nonzero(p->main+1,64)&&nonzero(p->recovery+1,64)&&
 memcmp(p->authority,p->main,65)&&memcmp(p->authority,p->recovery,65)&&
 memcmp(p->main,p->recovery,65)&&nonzero(p->board_hash,32);
}
static bool expected_ok(const tr4_grant_expected *e){
 if(!e)return false;
 const tr4_operation *o=&e->operation;const tr4_anchor *a=&e->anchor;
 return (a->slot==1||a->slot==2)&&a->generation!=0&&((a->revision==0)==(o->phase==TR4_J_PREPARED))&&
 a->generation==o->generation&&a->revision==o->revision&&
 (o->phase<TR4_J_RECOVERY_READY||o->journal_boot_id!=0)&&o->local_boot_id!=0&&o->local_boot_id>=o->journal_boot_id&&
 nonzero(o->id,16)&&nonzero(o->binding,32)&&nonzero(a->sha256,32)&&phase_ok(e->op,o->phase);
}
static void encode(uint8_t b[TR4_GRANT_BODY],const tr4_grant_pins *p,const tr4_grant_expected *e){
 memset(b,0,TR4_GRANT_BODY);
 memcpy(b,"TR4GRT1\0",8);b[8]=(uint8_t)e->op;b[9]=e->anchor.slot;
 le64(b+16,e->anchor.generation);le32(b+24,e->anchor.revision);
 memcpy(b+28,e->operation.id,16);memcpy(b+44,e->anchor.sha256,32);
 memcpy(b+76,e->operation.binding,32);memcpy(b+108,p->board_hash,32);
 le64(b+140,e->operation.local_boot_id);le64(b+180,e->operation.journal_boot_id);
}
void tr4_grant_cancel(tr4_grant_session *s){
 if(s){s->active=false;s->created_us=0;s->deadline_us=0;memset(s->body,0,sizeof(s->body));memset(s->authority,0,sizeof(s->authority));s->phase=TR4_J_PREPARED;}
}
bool tr4_grant_begin(tr4_grant_session *s,const tr4_grant_pins *p,const tr4_grant_expected *e,
 uint64_t now,tr4_nonce_source nonce,void *ctx,uint8_t request[TR4_GRANT_BODY]){
 if(!request||!s||s->active||!nonce||!pin_ok(p)||!expected_ok(e)||
 now>UINT64_MAX-TR4_GRANT_TTL_US)return false;
 tr4_grant_cancel(s);
 uint8_t *b=s->body;
 encode(b,p,e);
 if(!nonce(ctx,b+148)||!nonzero(b+148,32)||!memcmp(b+148,s->previous_nonce,32)){tr4_grant_cancel(s);return false;}
 memcpy(s->previous_nonce,b+148,32);memcpy(s->authority,p->authority,65);s->phase=e->operation.phase;s->created_us=now;s->deadline_us=now+TR4_GRANT_TTL_US;
 memcpy(request,b,TR4_GRANT_BODY);s->active=true;return true;
}
bool tr4_grant_verify(tr4_grant_session *s,const tr4_grant_pins *p,const tr4_grant_expected *e,const uint8_t *reply,size_t n,uint64_t now){
 if(!s||!s->active)return false;
 // Consume before comparison/crypto, including failed attempts.
 s->active=false;
 uint8_t h[32],current[TR4_GRANT_BODY];
 bool ok=e&&e->op!=TR4_GRANT_MAIN_CONFIRM&&e->op!=TR4_GRANT_RECOVERY_CONFIRM&&pin_ok(p)&&expected_ok(e)&&s->phase==e->operation.phase&&!memcmp(s->authority,p->authority,65);
 if(ok){encode(current,p,e);memcpy(current+148,s->body+148,32);ok=!memcmp(current,s->body,sizeof(current));}
 ok=ok&&reply&&n==TR4_GRANT_BYTES&&now>=s->created_us&&now<s->deadline_us&&
 !memcmp(reply,s->body,TR4_GRANT_BODY)&&tr4_sha256(reply,TR4_GRANT_BODY,h)&&
 tr4_verify_p256(s->authority,h,reply+TR4_GRANT_BODY);
 tr4_grant_cancel(s);
 return ok;
}
