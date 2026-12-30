#include "mqtt_minimal.h"
#include <string.h>
static void be(uint8_t*p,uint16_t v){p[0]=(uint8_t)(v>>8);p[1]=(uint8_t)v;}
static uint16_t get(const uint8_t*p){return (uint16_t)((uint16_t)p[0]<<8|p[1]);}
static size_t sv(const char*s,size_t max){size_t n=0;if(!s)return 0;while(n<=max&&s[n])n++;return n;}
static bool all(cmm_client*c,const uint8_t*b,size_t n){
 while(n){int r=c->write(c->ctx,b,n);if(r<=0||(size_t)r>n)return false;b+=r;n-=(size_t)r;}return true;
}
static bool hdr(cmm_client*c,uint8_t type,size_t n){
 if(n>CMM_MAX_PACKET-4)return false;
 uint8_t b[4];size_t i=1;b[0]=type;
 do{uint8_t x=(uint8_t)(n%128);n/=128;if(n)x|=128;b[i++]=x;}while(n&&i<sizeof(b));
 return !n&&all(c,b,i);
}
static bool text(cmm_client*c,const char*s,size_t n){uint8_t b[2];be(b,(uint16_t)n);return all(c,b,2)&&all(c,(const uint8_t*)s,n);}
static uint16_t id(cmm_client*c){if(++c->packet_id==0)c->packet_id=1;return c->packet_id;}
bool cmm_init(cmm_client*c,void*x,cmm_recv r,cmm_send w){if(!c||!r||!w)return false;memset(c,0,sizeof(*c));c->ctx=x;c->read=r;c->write=w;return true;}
bool cmm_connect(cmm_client*c,const char*client,const char*user,const char*pass,uint16_t keep){
 if(!c||!client||!user||!pass||keep<5||keep>600)return false;
 size_t a=sv(client,64),u=sv(user,64),p=sv(pass,64);if(!a||a>64||u>64||p>64||(!u&&p))return false;
 uint8_t h[10]={0,4,'M','Q','T','T',4,2,0,0};be(h+8,keep);
 if(u)h[7]|=0x80;
 if(u&&p)h[7]|=0x40;
 size_t n=10+2+a+(u?2+u:0)+(u&&p?2+p:0);
 return hdr(c,0x10,n)&&all(c,h,10)&&text(c,client,a)&&(!u||text(c,user,u))&&(!p||text(c,pass,p));
}
bool cmm_subscribe(cmm_client*c,const char*topic,uint16_t*packet_id){
 size_t n=sv(topic,127);if(!n||n>127||!packet_id)return false;
 uint8_t b[2],q=1;*packet_id=id(c);be(b,*packet_id);return hdr(c,0x82,2+2+n+1)&&all(c,b,2)&&text(c,topic,n)&&all(c,&q,1);
}
bool cmm_publish(cmm_client*c,const char*topic,const uint8_t*data,size_t bytes,uint16_t*packet_id){
 size_t n=sv(topic,127);if(!n||n>127||!data||!bytes||bytes> CMM_MAX_PACKET-132||!packet_id)return false;
 uint8_t b[2];*packet_id=id(c);be(b,*packet_id);
 return hdr(c,0x32,2+n+2+bytes)&&text(c,topic,n)&&all(c,b,2)&&all(c,data,bytes);
}
bool cmm_ping(cmm_client*c){return hdr(c,0xc0,0);}
bool cmm_puback(cmm_client*c,uint16_t i){uint8_t b[2];be(b,i);return i&&hdr(c,0x40,2)&&all(c,b,2);}
static int parse(cmm_client*c,cmm_packet*p,size_t *total){
 if(c->used<2)return 0;
 size_t i=1,n=0,m=1;uint8_t b;
 do{if(i>=c->used)return 0;if(i>3)return -1;b=c->buf[i++];n+=(b&127)*m;m*=128;}while(b&128);
 if(n>CMM_MAX_PACKET-i)return -1;
 if(i+n>c->used)return 0;
 p->type=c->buf[0];p->body=c->buf+i;p->len=n;*total=i+n;return 1;
}
int cmm_poll(cmm_client*c,cmm_packet*p){
 size_t n=0;int r=parse(c,p,&n);if(r)return r;
 if(c->used==sizeof(c->buf))return -1;
 r=c->read(c->ctx,c->buf+c->used,sizeof(c->buf)-c->used);
 if(r<0||(size_t)r>sizeof(c->buf)-c->used)return -1;
 c->used+=(size_t)r;return parse(c,p,&n);
}
void cmm_consume(cmm_client*c){
 cmm_packet p;size_t n=0;if(parse(c,&p,&n)!=1)return;
 c->used-=n;memmove(c->buf,c->buf+n,c->used);
}
bool cmm_message_parse(const cmm_packet*p,cmm_message*m){
 if(!p||!m||(p->type>>4)!=3||(p->type&6)!=2||p->len<4)return false;
 uint16_t n=get(p->body);if(!n||n>127||(size_t)n+4>p->len)return false;
 uint16_t packet_id=get(p->body+2+n);if(!packet_id)return false;
 *m=(cmm_message){.topic=p->body+2,.topic_len=n,.packet_id=packet_id,.data=p->body+4+n,.data_len=p->len-4-n,.retained=(p->type&1)!=0,.dup=(p->type&8)!=0};return true;
}
