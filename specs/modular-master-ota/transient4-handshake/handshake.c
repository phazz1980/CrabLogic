#include "handshake.h"
#include <string.h>
static void le32(uint8_t *p,uint32_t v){for(unsigned i=0;i<4;i++)p[i]=(uint8_t)(v>>(i*8));}
static void le64(uint8_t *p,uint64_t v){for(unsigned i=0;i<8;i++)p[i]=(uint8_t)(v>>(i*8));}
static bool nonzero(const uint8_t *p,size_t n){uint8_t x=0;for(size_t i=0;i<n;i++)x|=p[i];return x!=0;}
static bool image_ok(const tr4_attest_image *i,uint32_t max){return i->bytes&&i->bytes<=max&&nonzero(i->sha256,32);}
static bool observation_ok(const tr4_handshake_state *s){
 const tr4_attest_observation *o=&s->observation;const tr4_grant_expected *e=&s->expected;
 bool main=e->op==TR4_GRANT_MAIN_CONFIRM||e->op==TR4_GRANT_HANDOFF||e->op==TR4_GRANT_RESTORE_OWN||e->op==TR4_GRANT_RESTORE_COMPLETE||(e->op==TR4_GRANT_READ&&((e->operation.phase>=TR4_J_MAIN_CONFIRMED&&e->operation.phase<=TR4_J_COMPLETE)||(e->operation.phase==TR4_J_MAIN_TRIAL&&o->running==1)));
 bool rec_probe=e->op==TR4_GRANT_READ&&e->operation.phase==TR4_J_RECOVERY_STAGED&&o->running==2;
 bool old=e->operation.phase<=TR4_J_RECOVERY_STAGED&&e->op!=TR4_GRANT_RECOVERY_CONFIRM&&!rec_probe;
 uint8_t slot=(main||old)?1:2;
 return image_ok(&o->recovery_image,(main||old)?TR4_MAIN_BYTES:TR4_REC_BYTES)&&o->running==slot&&o->selected==slot&&(!main||e->operation.phase>=TR4_J_MAIN_CONFIRMED||e->operation.local_boot_id>e->operation.journal_boot_id)&&o->confirmed&&
 o->maintenance&&o->authenticated&&o->core&&o->components;
}
static bool role_ok(const tr4_handshake_state *s){
 const uint8_t *k=s->device_public_key;const tr4_grant_pins *p=&s->pins;
 return k[0]==4&&p->authority[0]==4&&p->main[0]==4&&p->recovery[0]==4&&nonzero(k+1,64)&&
 nonzero(p->authority+1,64)&&nonzero(p->main+1,64)&&nonzero(p->recovery+1,64)&&
 memcmp(p->authority,p->main,65)&&memcmp(p->authority,p->recovery,65)&&memcmp(p->main,p->recovery,65)&&
 memcmp(k,p->authority,65)&&memcmp(k,p->main,65)&&memcmp(k,p->recovery,65);
}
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
static bool same_pins(const tr4_handshake_state *a,const tr4_handshake_state *b){
 return !memcmp(a->pins.authority,b->pins.authority,65)&&!memcmp(a->pins.main,b->pins.main,65)&&
 !memcmp(a->pins.recovery,b->pins.recovery,65)&&!memcmp(a->pins.board_hash,b->pins.board_hash,32)&&
 !memcmp(a->device_public_key,b->device_public_key,65)&&a->expected.operation.phase==b->expected.operation.phase;
}
static bool request_ok(const tr4_handshake_state *s,const uint8_t request[188]){
 const tr4_grant_expected *e=&s->expected;
 uint8_t b[188]={0};
 memcpy(b,"TR4GRT1\0",8);b[8]=(uint8_t)e->op;b[9]=e->anchor.slot;
 le64(b+16,e->anchor.generation);le32(b+24,e->anchor.revision);memcpy(b+28,e->operation.id,16);
 memcpy(b+44,e->anchor.sha256,32);memcpy(b+76,e->operation.binding,32);memcpy(b+108,s->pins.board_hash,32);
 le64(b+140,e->operation.local_boot_id);memcpy(b+148,request+148,32);le64(b+180,e->operation.journal_boot_id);
 return !memcmp(b,request,sizeof(b))&&nonzero(request+148,32)&&phase_ok(e->op,e->operation.phase)&&
 (e->anchor.slot==1||e->anchor.slot==2)&&e->anchor.generation&&((e->anchor.revision==0)==(e->operation.phase==TR4_J_PREPARED))&&
 e->anchor.generation==e->operation.generation&&e->anchor.revision==e->operation.revision&&
 (e->operation.phase<TR4_J_RECOVERY_READY||e->operation.journal_boot_id)&&e->operation.local_boot_id&&e->operation.local_boot_id>=e->operation.journal_boot_id&&
 nonzero(e->operation.id,16)&&nonzero(e->anchor.sha256,32)&&nonzero(e->operation.binding,32)&&nonzero(s->pins.board_hash,32);
}
static bool prepared_ok(const tr4_handshake_state *s,const tr4_prepared *p){
 const tr4_grant_expected *e=&s->expected;
 if(!p||e->anchor.revision==UINT32_MAX||p->anchor.slot!=(e->anchor.slot==1?2:1)||
 p->anchor.generation!=e->anchor.generation||p->anchor.revision!=e->anchor.revision+1||
 !nonzero(p->anchor.sha256,32)||p->generation!=e->anchor.generation||p->revision!=e->anchor.revision||memcmp(p->id,e->operation.id,16))return false;
 switch(p->kind){
 case TR4_PREP_WRITE:
  return e->op==TR4_GRANT_MAIN_WRITE&&e->operation.phase==TR4_J_RECOVERY_READY&&
  p->image.bytes==s->observation.recovery_image.bytes&&!memcmp(p->image.sha256,s->observation.recovery_image.sha256,32)&&
  p->boot_id==e->operation.local_boot_id&&p->running==2&&p->selected==2&&p->confirmed;
 case TR4_PREP_STAGED:
  return e->op==TR4_GRANT_MAIN_STAGED&&e->operation.phase==TR4_J_MAIN_WRITING&&image_ok(&p->image,TR4_MAIN_BYTES);
 case TR4_PREP_TRIAL:
  return e->op==TR4_GRANT_MAIN_TRIAL&&e->operation.phase==TR4_J_MAIN_STAGED;
 case TR4_PREP_CONFIRM:
  return e->op==TR4_GRANT_MAIN_CONFIRM&&e->operation.phase==TR4_J_MAIN_TRIAL&&p->confirmed&&p->boot_id==e->operation.local_boot_id&&p->boot_id>e->operation.journal_boot_id&&
  p->image.bytes==s->observation.recovery_image.bytes&&!memcmp(p->image.sha256,s->observation.recovery_image.sha256,32);
 case TR4_PREP_BACKUP:
  return e->op==TR4_GRANT_BACKUP_DURABLE&&e->operation.phase==TR4_J_PREPARED&&nonzero(p->image.sha256,32);
 case TR4_PREP_OWN:
  return e->op==TR4_GRANT_RECOVERY_OWN&&e->operation.phase==TR4_J_BACKUP_DURABLE;
 case TR4_PREP_REC_STAGED:
  return e->op==TR4_GRANT_RECOVERY_STAGE&&e->operation.phase==TR4_J_RECOVERY_OWNED&&image_ok(&p->image,TR4_REC_BYTES);
 case TR4_PREP_REC_CONFIRM:
  return e->op==TR4_GRANT_RECOVERY_CONFIRM&&e->operation.phase==TR4_J_RECOVERY_STAGED&&p->confirmed&&p->boot_id==e->operation.local_boot_id&&p->image.bytes==s->observation.recovery_image.bytes&&!memcmp(p->image.sha256,s->observation.recovery_image.sha256,32);
 case TR4_PREP_HANDOFF:
  return e->op==TR4_GRANT_HANDOFF&&e->operation.phase==TR4_J_MAIN_CONFIRMED&&p->confirmed&&p->boot_id==e->operation.local_boot_id&&p->running==1&&p->selected==1&&p->image.bytes==s->observation.recovery_image.bytes&&!memcmp(p->image.sha256,s->observation.recovery_image.sha256,32)&&nonzero(p->backup.sha256,32)&&p->sequence&&p->security_epoch;
 case TR4_PREP_RESTORE_OWN:
  return e->op==TR4_GRANT_RESTORE_OWN&&e->operation.phase==TR4_J_HANDOFF;
 case TR4_PREP_RESTORE_COMPLETE:
  return e->op==TR4_GRANT_RESTORE_COMPLETE&&e->operation.phase==TR4_J_RESTORING&&nonzero(p->image.sha256,32);
 default:return false;
 }
}
bool tr4_device_body(const tr4_handshake_state *s,const uint8_t request[188],const uint8_t challenge[32],
 const tr4_prepared *prepared,uint8_t body[TR4_DEVICE_BODY_MAX],size_t *len){
 if(!body||!len)return false;
 memset(body,0,TR4_DEVICE_BODY_MAX);*len=0;
 if(!s||!request||!challenge||!nonzero(challenge,32)||!role_ok(s)||!observation_ok(s)||
 !request_ok(s,request)||((s->expected.op==TR4_GRANT_MAIN_CONFIRM||s->expected.op==TR4_GRANT_RECOVERY_CONFIRM)&&!prepared)||(prepared&&!prepared_ok(s,prepared)))return false;
 uint8_t key_hash[32];if(!tr4_sha256(s->device_public_key,65,key_hash))return false;
 memcpy(body,"TR4DEV1\0",8);memcpy(body+8,challenge,32);memcpy(body+40,request,188);memcpy(body+228,key_hash,32);
 le32(body+260,s->observation.recovery_image.bytes);memcpy(body+264,s->observation.recovery_image.sha256,32);
 body[296]=s->observation.running;body[297]=s->observation.selected;body[298]=(uint8_t)s->observation.confirmed;
 body[299]=(uint8_t)s->observation.maintenance;body[300]=(uint8_t)s->observation.authenticated;
 body[301]=(uint8_t)s->observation.core;body[302]=(uint8_t)s->observation.components;
 if(!prepared){*len=304;return true;}
 body[303]=1;body[304]=prepared->anchor.slot;le64(body+305,prepared->anchor.generation);
 le32(body+313,prepared->anchor.revision);memcpy(body+317,prepared->anchor.sha256,32);
 le64(body+349,prepared->generation);memcpy(body+357,prepared->id,16);le32(body+373,prepared->revision);
 body[377]=(uint8_t)prepared->kind;
 if(prepared->kind==TR4_PREP_TRIAL||prepared->kind==TR4_PREP_OWN||prepared->kind==TR4_PREP_RESTORE_OWN){*len=378;return true;}
 le32(body+378,prepared->image.bytes);memcpy(body+382,prepared->image.sha256,32);
 if(prepared->kind==TR4_PREP_STAGED||prepared->kind==TR4_PREP_BACKUP||prepared->kind==TR4_PREP_REC_STAGED||prepared->kind==TR4_PREP_RESTORE_COMPLETE){*len=414;return true;}
 if(prepared->kind==TR4_PREP_HANDOFF){le32(body+414,prepared->backup.bytes);memcpy(body+418,prepared->backup.sha256,32);le64(body+450,prepared->boot_id);body[458]=prepared->running;body[459]=prepared->selected;body[460]=(uint8_t)prepared->confirmed;le64(body+461,prepared->sequence);le32(body+469,prepared->security_epoch);*len=473;return true;}
 le64(body+414,prepared->boot_id);
 if(prepared->kind==TR4_PREP_CONFIRM||prepared->kind==TR4_PREP_REC_CONFIRM){body[422]=(uint8_t)prepared->confirmed;*len=423;return true;}
 body[422]=prepared->running;body[423]=prepared->selected;body[424]=(uint8_t)prepared->confirmed;
 *len=425;return true;
}
bool tr4_device_sign(const tr4_handshake_state *s,const uint8_t request[188],const uint8_t challenge[32],const tr4_prepared *prepared,
 tr4_sign_digest sign,void *ctx,uint8_t body[TR4_DEVICE_BODY_MAX],size_t *len,uint8_t sig[64]){
 if(!sig||!body||!len)return false;
 memset(sig,0,64);memset(body,0,TR4_DEVICE_BODY_MAX);*len=0;
 if(!sign||!tr4_device_body(s,request,challenge,prepared,body,len))return false;
 uint8_t digest[32];bool ok=tr4_sha256(body,*len,digest)&&sign(ctx,digest,sig)&&tr4_verify_p256(s->device_public_key,digest,sig);
 if(!ok){memset(sig,0,64);memset(body,0,TR4_DEVICE_BODY_MAX);*len=0;}
 return ok;
}
static bool fresh_time(const tr4_handshake_local *l,void *ctx,const tr4_grant_session *s,uint64_t *now){
 return l->clock_us(ctx,now)&&*now>=s->created_us&&*now<s->deadline_us;
}
bool tr4_handshake(tr4_handshake_session *s,const tr4_handshake_io *io,void *ioctx,
 const tr4_handshake_local *l,void *ctx,tr4_grant_op wanted,tr4_handshake_state *out){
 if(!out)return false;
 memset(out,0,sizeof(*out));
 if(!s||s->grant.active||!io||!io->authenticated_authority||!io->challenge||!io->report||
 !l||!l->observe||!l->nonce||!l->clock_us||!l->sign)return false;
 tr4_handshake_state initial={0},current={0};
 uint8_t request[188],challenge[32],body[TR4_DEVICE_BODY_MAX],check[TR4_DEVICE_BODY_MAX],sig[64],reply[252];
 size_t challenge_len=0,n=0,check_len=0,reply_len=0;uint64_t now=0;bool end=false,ok=false;
 if(!l->observe(ctx,&initial)||initial.expected.op!=wanted||!role_ok(&initial)||!observation_ok(&initial)||
 !l->clock_us(ctx,&now)||!tr4_grant_begin(&s->grant,&initial.pins,&initial.expected,now,l->nonce,ctx,request))goto done;
 if(!io->authenticated_authority(ioctx,initial.pins.authority)||!fresh_time(l,ctx,&s->grant,&now)||
 !io->challenge(ioctx,request,challenge,&challenge_len)||challenge_len!=32||
 !nonzero(challenge,32)||!memcmp(challenge,s->previous_challenge,32))goto done;
 memcpy(s->previous_challenge,challenge,32);
 if(!fresh_time(l,ctx,&s->grant,&now)||!tr4_device_body(&initial,request,challenge,NULL,body,&n)||
 !l->observe(ctx,&current)||!same_pins(&initial,&current)||
 !tr4_device_body(&current,request,challenge,NULL,check,&check_len)||check_len!=n||memcmp(check,body,n)||
 !fresh_time(l,ctx,&s->grant,&now)||!tr4_device_sign(&current,request,challenge,NULL,l->sign,ctx,check,&check_len,sig)||check_len!=n||memcmp(check,body,n))goto done;
 if(!fresh_time(l,ctx,&s->grant,&now)||!io->report(ioctx,body,n,sig,reply,&reply_len,&end)||!end||
 !fresh_time(l,ctx,&s->grant,&now)||!l->observe(ctx,&current)||!same_pins(&initial,&current)||
 !tr4_device_body(&current,request,challenge,NULL,check,&check_len)||check_len!=n||memcmp(check,body,n)||
 !io->authenticated_authority(ioctx,current.pins.authority)||!fresh_time(l,ctx,&s->grant,&now)||
 !tr4_grant_verify(&s->grant,&current.pins,&current.expected,reply,reply_len,now))goto done;
 *out=current;ok=true;
done:
 tr4_grant_cancel(&s->grant);return ok;
}
bool tr4_handshake_provider_preflight(tr4_handshake_provider *p){
 if(!p)return false;
 p->post_connected=false;
 p->preflight_ok=p->local_preflight&&p->local_preflight(p->localctx);
 return p->preflight_ok;
}
bool tr4_handshake_provider_post_connect(tr4_handshake_provider *p){
 if(!p)return false;
 p->post_connected=p->preflight_ok&&p->local_preflight&&p->local_preflight(p->localctx);
 return p->post_connected;
}
static bool provider_load(void *v,tr4_rx_snapshot *out){
 tr4_handshake_provider *p=v;
 if(!out)return false;
 memset(out,0,sizeof(*out));
 if(!p||!p->preflight_ok||!p->post_connected||!p->local_preflight||!p->local_preflight(p->localctx)||!p->snapshot)return false;
 tr4_handshake_state s;
 if(!tr4_handshake(&p->handshake,p->io,p->ioctx,p->local,p->localctx,TR4_GRANT_READ,&s)||
 !p->snapshot(p->localctx,&s,out))goto fail;
 const tr4_grant_expected *e=&s.expected;
 if(out->tx.generation!=e->anchor.generation||out->tx.revision!=e->anchor.revision||
 memcmp(out->tx.id,e->operation.id,16)||memcmp(out->policy.expected_binding,e->operation.binding,32)||
 !out->policy.base_valid||!out->policy.authenticated||!out->policy.core_right||!out->policy.components_right||
 memcmp(out->policy.main_key.public_key,s.pins.main,65)||memcmp(out->policy.rec_key.public_key,s.pins.recovery,65)||
 !((e->operation.phase==TR4_J_RECOVERY_READY&&out->phase==TR4_RECOVERY_READY)||
 (e->operation.phase==TR4_J_MAIN_WRITING&&out->phase==TR4_MAIN_WRITING)))goto fail;
 const char *end=memchr(out->policy.board,0,sizeof(out->policy.board));uint8_t board[32];
 if(!end||end==out->policy.board||!tr4_sha256((const uint8_t *)out->policy.board,(size_t)(end-out->policy.board),board)||
 memcmp(board,s.pins.board_hash,32))goto fail;
 return true;
fail:
 memset(out,0,sizeof(*out));return false;
}
static bool deny_endpoint(void *v,char ip[16],uint16_t *port){(void)v;if(ip)memset(ip,0,16);if(port)*port=0;return false;}
static bool deny_transition(void *v,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *confirmed){
 (void)v;(void)tx;(void)plan;if(confirmed)memset(confirmed,0,sizeof(*confirmed));return false;
}
static bool deny_select(void *v,const tr4_transaction *tx,const tr4_plan *plan){(void)v;(void)tx;(void)plan;return false;}
bool tr4_handshake_provider_init(tr4_handshake_provider *p,tr4_device_provider *out){
 if(!out)return false;
 memset(out,0,sizeof(*out));
 if(!p||!p->io||!p->local||!p->snapshot||!p->local_preflight)return false;
 p->preflight_ok=false;p->post_connected=false;
 *out=(tr4_device_provider){p,deny_endpoint,provider_load,deny_transition,deny_transition,deny_transition,deny_select};
 return true;
}
