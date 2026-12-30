#include "control_wire.h"
#include <assert.h>
#include <string.h>
#include <stdio.h>
typedef struct {uint8_t in[512],out[1024];size_t in_n,in_at,out_n;int end;bool closed;} mock;
static int rd(void *ctx,uint8_t *p,size_t n){mock *m=ctx;if(m->in_at>=m->in_n)return m->end;if(n>3)n=3;if(n>m->in_n-m->in_at)n=m->in_n-m->in_at;memcpy(p,m->in+m->in_at,n);m->in_at+=n;return (int)n;}
static int wr(void *ctx,const uint8_t *p,size_t n){mock *m=ctx;if(n>7)n=7;assert(m->out_n+n<=sizeof(m->out));memcpy(m->out+m->out_n,p,n);m->out_n+=n;return (int)n;}
static bool finish(void *ctx){mock *m=ctx;m->closed=true;return true;}
int main(void){
 uint8_t r[188]={0},c[32],body[TR4_DEVICE_BODY_CURRENT]={0},sig[64]={0},reply[252],ack[96];
 memcpy(r,"TR4GRT1\0",8);r[8]=1;r[9]=1;r[16]=3;r[24]=2;r[28]=7;r[140]=9;r[148]=11;
 mock m={0};tr4_control_stream s={&m,rd,wr,finish};memcpy(m.in,"TR4CHL1\0",8);memset(m.in+9,5,32);m.in_n=41;
 assert(tr4_control_request(&s,r,c));assert(m.out_n==188&&!memcmp(m.out,r,188)&&c[31]==5);
 memcpy(body,"TR4DEV1\0",8);assert(tr4_control_report(&s,body,sizeof(body),sig));assert(!memcmp(m.out+188,"TR4PRF1\0",8));assert(m.out[196]==48&&m.out[197]==1);
 m.in_at=0;memcpy(m.in,"TR4RES1\0",8);m.in[8]=252;m.in[9]=0;memset(m.in+10,42,252);m.in_n=262;
 assert(tr4_control_result(&s,reply,252)&&m.closed&&reply[251]==42);
 m.in_at=0;m.end=-1;assert(!tr4_control_result(&s,reply,252)&&reply[0]==0);m.end=0;m.in_at=0;m.in_n=263;assert(!tr4_control_result(&s,reply,252));
 tr4_anchor a={0};a.slot=2;a.generation=3;a.revision=3;memset(a.sha256,0x71,32);assert(tr4_control_commit_body(r,&a,ack));assert(!memcmp(ack,"TR4ACK1\0",8)&&ack[40]==2&&ack[48]==3&&ack[56]==3&&ack[64]==0x71);
 FILE *f=NULL;uint8_t golden[225];assert(fopen_s(&f,"specs/modular-master-ota/transient4-handshake/control_wire_golden.bin","rb")==0&&f);assert(fread(golden,1,sizeof(golden),f)==sizeof(golden)&&fgetc(f)==EOF);fclose(f);
 assert(!memcmp(ack,golden+65,96));assert(tr4_control_verify_commit(r,&a,golden,golden+65,160));golden[224]^=1;assert(!tr4_control_verify_commit(r,&a,golden,golden+65,160));golden[224]^=1;r[148]^=1;assert(!tr4_control_verify_commit(r,&a,golden,golden+65,160));r[148]^=1;
 a.revision=5;assert(!tr4_control_commit_body(r,&a,ack));a.generation=4;a.revision=0;assert(tr4_control_commit_body(r,&a,ack));a.slot=1;assert(!tr4_control_commit_body(r,&a,ack));
 puts("control C wire fragmented/EOF/commit checks OK");return 0;
}
