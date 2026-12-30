#include "wire.h"
#include <string.h>
static const uint8_t magic[8]={'C','R','M','T','1',0,0,0};
static bool nz(const uint8_t *p,size_t n){uint8_t v=0;for(size_t i=0;i<n;i++)v|=p[i];return v!=0;}
static bool valid(const crmt_id *id){return nz(id->session,16)&&nz(id->stream,16);}
static bool same(const crmt_id *a,const crmt_id *b){return memcmp(a,b,sizeof(*a))==0;}
static uint32_t le(const uint8_t *p,unsigned n){uint32_t x=0;for(unsigned i=0;i<n;i++)x|=(uint32_t)p[i]<<(8*i);return x;}
static void put(uint8_t *p,uint32_t x,unsigned n){for(unsigned i=0;i<n;i++)p[i]=(uint8_t)(x>>(8*i));}
static bool frame_valid(const crmt_frame*f){
 return f&&valid(&f->id)&&f->seq&&f->kind>=CRMT_DATA&&f->kind<=CRMT_CLOSE&&
   f->len<=CRMT_MAX_DATA&&((f->kind==CRMT_DATA)==(f->len!=0))&&(!f->len||f->data);
}
size_t crmt_encode(const crmt_frame*f,uint8_t*out,size_t cap){
 if(!frame_valid(f)||!out||cap<CRMT_HEADER+(size_t)f->len)return 0;
 memcpy(out,magic,8);memcpy(out+8,&f->id,sizeof(f->id));out[40]=f->kind;out[41]=0;
 put(out+42,f->len,2);put(out+44,f->seq,4);
 if(f->len)memcpy(out+CRMT_HEADER,f->data,f->len);
 return CRMT_HEADER+f->len;
}
bool crmt_decode(const uint8_t*b,size_t n,crmt_frame*f){
 if(!b||!f||n<CRMT_HEADER||n>CRMT_HEADER+CRMT_MAX_DATA||memcmp(b,magic,8)||b[41])return false;
 memcpy(&f->id,b+8,sizeof(f->id));f->kind=b[40];f->len=(uint16_t)le(b+42,2);f->seq=le(b+44,4);
 if(n!=CRMT_HEADER+(size_t)f->len)return false;
 f->data=b+CRMT_HEADER;
 return frame_valid(f);
}
bool crmt_init(crmt_ordered*o,const crmt_id*id){
 if(!o||!id||!valid(id))return false;
 memset(o,0,sizeof(*o));o->id=*id;o->send_seq=1;o->recv_seq=1;return true;
}
bool crmt_send(crmt_ordered*o,const uint8_t*data,uint16_t n,crmt_frame*out){
 if(!o||!out||!data||!n||n>CRMT_MAX_DATA||o->closed||o->pending||o->send_seq==UINT32_MAX)return false;
 *out=(crmt_frame){.id=o->id,.kind=CRMT_DATA,.seq=o->send_seq,.data=data,.len=n};o->pending=true;return true;
}
bool crmt_ack(crmt_ordered*o,const crmt_frame*f){
 if(!o||!frame_valid(f)||!same(&o->id,&f->id)||f->kind!=CRMT_ACK||!o->pending||f->seq!=o->send_seq)return false;
 if(o->send_seq==UINT32_MAX)return false;
 o->send_seq++;o->pending=false;return true;
}
crmt_result crmt_receive(crmt_ordered*o,const crmt_frame*f,uint8_t*out,size_t cap,crmt_frame*ack){
 if(!o||!frame_valid(f)||!same(&o->id,&f->id)||f->kind!=CRMT_DATA||o->closed||!ack)return CRMT_REJECT;
 crmt_result r;
 if(f->seq==o->recv_seq){
   if(!out||cap<f->len||o->recv_seq==UINT32_MAX)return CRMT_IGNORED;
   memcpy(out,f->data,f->len);memcpy(o->last,f->data,f->len);o->last_len=f->len;o->recv_seq++;r=CRMT_ACCEPT;
 }else if(o->recv_seq>1&&f->seq==o->recv_seq-1){
   if(o->last_len!=f->len||memcmp(o->last,f->data,f->len))return CRMT_REJECT;
   r=CRMT_DUPLICATE;
 }else return CRMT_IGNORED;
 *ack=(crmt_frame){.id=o->id,.kind=CRMT_ACK,.seq=f->seq,.data=NULL,.len=0};return r;
}
