#include "proxy_esp.h"
#include "wire.h"
#include "mqtt_minimal.h"
#include "esp_timer.h"
#include "esp_random.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "lwip/sockets.h"
#include "lwip/netdb.h"
#include "mbedtls/sha256.h"
#include <errno.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CMM_DEADLINE_US INT64_C(12000000)
struct crmt_proxy {
 int broker,listener,local;
 SemaphoreHandle_t done;
 atomic_bool stop;
 cmm_client mqtt;
 crmt_ordered stream;
 crmt_frame pending;
 uint8_t tx[CRMT_MAX_DATA],rx[CRMT_MAX_DATA],packet[CRMT_HEADER+CRMT_MAX_DATA];
 size_t rx_len,rx_off;
 char ctl_up[96],ctl_down[96],tls_up[96],tls_down[96];
};
static int64_t now(void){return esp_timer_get_time();}
static bool writable(int fd){
 fd_set wf;FD_ZERO(&wf);FD_SET(fd,&wf);struct timeval t={.tv_sec=2};
 if(select(fd+1,NULL,&wf,NULL,&t)<=0)return false;
 int e=0;socklen_t n=sizeof(e);return getsockopt(fd,SOL_SOCKET,SO_ERROR,&e,&n)==0&&e==0;
}
static int sock_send(void*x,const uint8_t*b,size_t n){
 crmt_proxy*p=x;if(!writable(p->broker))return -1;return send(p->broker,b,n,0);
}
static int sock_read(void*x,uint8_t*b,size_t n){
 crmt_proxy*p=x;int r=recv(p->broker,b,n,MSG_DONTWAIT);
 if(r>0)return r;
 if(r<0&&(errno==EAGAIN||errno==EWOULDBLOCK))return 0;
 return -1;
}
static int dial(const char*host,uint16_t port){
 char service[6];snprintf(service,sizeof(service),"%u",port);struct addrinfo hints={0},*res=NULL;
 hints.ai_family=AF_INET;hints.ai_socktype=SOCK_STREAM;
 if(getaddrinfo(host,service,&hints,&res)!=0||!res)return -1;
 int fd=socket(AF_INET,SOCK_STREAM,0);
 if(fd>=0){int one=1;ioctl(fd,FIONBIO,&one);
  if(connect(fd,res->ai_addr,res->ai_addrlen)<0&&(errno!=EINPROGRESS||!writable(fd))){close(fd);fd=-1;}
 }
 freeaddrinfo(res);return fd;
}
static bool topic(const cmm_message*m,const char*t){size_t n=strlen(t);return m->topic_len==n&&!memcmp(m->topic,t,n);}
static bool send_mqtt(crmt_proxy*p,const char*t,const uint8_t*b,size_t n){uint16_t id;return cmm_publish(&p->mqtt,t,b,n,&id);}
static bool await_ack(crmt_proxy*p,uint8_t type,uint16_t id){
 int64_t deadline=now()+CMM_DEADLINE_US;
 while(now()<deadline){cmm_packet q;int n=cmm_poll(&p->mqtt,&q);if(n<0)return false;
  if(n==1){bool ok=false,found=q.type==type;if(found){
    if(type==0x20)ok=q.len==2&&q.body[0]==0&&q.body[1]==0;
    else if(type==0x90)ok=q.len==3&&q.body[0]==(uint8_t)(id>>8)&&q.body[1]==(uint8_t)id&&q.body[2]==1;
   }cmm_consume(&p->mqtt);if(found)return ok;
  }else vTaskDelay(pdMS_TO_TICKS(5));
 }
 return false;
}
static bool subscribe(crmt_proxy*p,const char*t){uint16_t id;return cmm_subscribe(&p->mqtt,t,&id)&&await_ack(p,0x90,id);}
static bool wait_control(crmt_proxy*p,const uint8_t*request,const char*magic,uint8_t*out,size_t size){
 int64_t deadline=now()+CMM_DEADLINE_US;
 while(now()<deadline){cmm_packet q;int n=cmm_poll(&p->mqtt,&q);if(n<0)return false;
  if(n==1){cmm_message m;if(cmm_message_parse(&q,&m)){
    bool ok=topic(&m,p->ctl_down)&&!m.retained&&m.data_len==size&&!memcmp(m.data,magic,8)&&!memcmp(m.data+8,request+8,40);
    if(ok)memcpy(out,m.data,size);
    if(!cmm_puback(&p->mqtt,m.packet_id))return false;
    cmm_consume(&p->mqtt);if(ok)return true;continue;
   }cmm_consume(&p->mqtt);
  }else vTaskDelay(pdMS_TO_TICKS(5));
 }
 return false;
}
static bool join(crmt_proxy*p,const crmt_proxy_config*c){
 int64_t t=now();(void)t;
 crmt_id id;memcpy(id.session,c->session,16);esp_fill_random(id.stream,16);
 if(!crmt_init(&p->stream,&id))return false;
 char client[32];uint8_t rnd[8];esp_fill_random(rnd,sizeof(rnd));
 snprintf(client,sizeof(client),"cl-ota-%02x%02x%02x%02x%02x%02x%02x%02x",rnd[0],rnd[1],rnd[2],rnd[3],rnd[4],rnd[5],rnd[6],rnd[7]);
 p->broker=dial(c->broker,c->port);if(p->broker<0)return false;
 if(!cmm_init(&p->mqtt,p,sock_read,sock_send)||!cmm_connect(&p->mqtt,client,c->user,c->password,c->keepalive)||!await_ack(p,0x20,0))return false;
 if(!subscribe(p,p->ctl_down)||!subscribe(p,p->tls_down))return false;
 uint8_t request[48]={0};memcpy(request,"CRMORQ1\0",8);memcpy(request+8,&id,sizeof(id));request[40]=c->purpose;
 if(!send_mqtt(p,p->ctl_up,request,sizeof(request)))return false;
 uint8_t challenge[80],proof[192]={0};
 if(!wait_control(p,request,"CRMOCQ1\0",challenge,sizeof(challenge)))return false;
 memcpy(proof,request,sizeof(request));memcpy(proof,"CRMOPR1\0",8);
 uint8_t payload[80]={0},hash[32],domain[]="CrabLogic/MQTT/TLS/stream";
 memcpy(payload,"CRMOP1\0\0",8);payload[8]=c->purpose;memcpy(payload+16,challenge+48,32);
 uint8_t binding[sizeof(domain)+15+32];memcpy(binding,domain,sizeof(domain));memcpy(binding+sizeof(domain),c->board,15);
 memcpy(binding+sizeof(domain)+15,&id,sizeof(id));
 if(mbedtls_sha256(binding,sizeof(binding),payload+48,0)!=0||mbedtls_sha256(payload,sizeof(payload),hash,0)!=0||!c->sign(c->key_ctx,hash,proof+128))return false;
 memcpy(proof+48,payload,80);
 if(!send_mqtt(p,p->ctl_up,proof,sizeof(proof)))return false;
 uint8_t ready[48];return wait_control(p,request,"CRMRDY1\0",ready,sizeof(ready));
}
static bool data_send(crmt_proxy*p,const crmt_frame*f){
 size_t n=crmt_encode(f,p->packet,sizeof(p->packet));return n&&send_mqtt(p,p->tls_up,p->packet,n);
}
static void worker(void*arg){
 crmt_proxy*p=arg;int64_t deadline=now()+CMM_DEADLINE_US;
 while(!atomic_load(&p->stop)&&now()<deadline){
  p->local=accept(p->listener,NULL,NULL);if(p->local>=0)break;
  vTaskDelay(pdMS_TO_TICKS(5));
 }
 if(p->local<0)goto done;
 int one=1;ioctl(p->local,FIONBIO,&one);
 int64_t last=now(),retry=last,ping=last,stop_at=0;
 while(now()-last<INT64_C(30000000)){
  // Closing TLS may leave its last encrypted close_notify queued in the
  // local TCP buffer. Drain it and the matching broker ACK before exit.
  // A malicious/unreachable broker still cannot extend this bound.
  if(atomic_load(&p->stop)){if(!stop_at)stop_at=now();if(now()-stop_at>=INT64_C(5000000))break;}
  if(p->rx_off<p->rx_len){int n=send(p->local,p->rx+p->rx_off,p->rx_len-p->rx_off,MSG_DONTWAIT);
   if(n>0){p->rx_off+=(size_t)n;last=now();if(p->rx_off==p->rx_len)p->rx_off=p->rx_len=0;}
   else if(n==0||!(errno==EAGAIN||errno==EWOULDBLOCK))break;
  }
  if(!p->stream.pending){int n=recv(p->local,p->tx,sizeof(p->tx),MSG_DONTWAIT);
   if(n>0){if(!crmt_send(&p->stream,p->tx,(uint16_t)n,&p->pending)||!data_send(p,&p->pending))break;retry=now();last=retry;}
   else if(n==0||!(errno==EAGAIN||errno==EWOULDBLOCK))break;
  }else if(now()-retry>=INT64_C(350000)){
   if(!data_send(p,&p->pending))break;
   retry=now();
  }
  cmm_packet q;int n=cmm_poll(&p->mqtt,&q);if(n<0)break;
  if(n==1){cmm_message m;if(cmm_message_parse(&q,&m)){
    if(!cmm_puback(&p->mqtt,m.packet_id))break;
    crmt_frame f,ack;if(topic(&m,p->tls_down)&&!m.retained&&crmt_decode(m.data,m.data_len,&f)&&memcmp(&f.id,&p->stream.id,sizeof(f.id))==0){
      if(f.kind==CRMT_ACK){if(crmt_ack(&p->stream,&f))last=now();}
      else if(f.kind==CRMT_CLOSE)break;
      else{crmt_result r=crmt_receive(&p->stream,&f,p->rx,p->rx_len?0:sizeof(p->rx),&ack);
       if(r==CRMT_REJECT)break;
       if(r==CRMT_ACCEPT){p->rx_len=f.len;p->rx_off=0;last=now();}
       if((r==CRMT_ACCEPT||r==CRMT_DUPLICATE)&&!data_send(p,&ack))break;
      }
    }
   }cmm_consume(&p->mqtt);
  }
  if(now()-ping>=INT64_C(2000000)){if(!cmm_ping(&p->mqtt))break;ping=now();}
  vTaskDelay(pdMS_TO_TICKS(5));
 }
done:
 if(p->local>=0){shutdown(p->local,SHUT_RDWR);close(p->local);p->local=-1;}
 if(p->broker>=0){shutdown(p->broker,SHUT_RDWR);close(p->broker);p->broker=-1;}
 xSemaphoreGive(p->done);vTaskDelete(NULL);
}
void crmt_proxy_stop(crmt_proxy*p){
 if(!p)return;
 atomic_store(&p->stop,true);
 // Worker polls nonblocking sockets, sees stop, then signals completion.
 // Keep the listener descriptor owned until the task exits.
 if(p->done&&xSemaphoreTake(p->done,pdMS_TO_TICKS(15000))!=pdTRUE)return;
 if(p->listener>=0)close(p->listener);
 if(p->done)vSemaphoreDelete(p->done);
 if(p->broker>=0)close(p->broker);
 memset(p,0,sizeof(*p));free(p);
}
crmt_proxy *crmt_proxy_open(const crmt_proxy_config*c,uint16_t*port){
 if(!c||!port||!c->sign||!c->broker||!c->user||!c->password||!c->board||strlen(c->board)!=15||!c->port||c->purpose<1||c->purpose>4)return NULL;
 crmt_proxy*p=calloc(1,sizeof(*p));if(!p)return NULL;p->broker=p->listener=p->local=-1;atomic_init(&p->stop,false);
 snprintf(p->ctl_up,sizeof(p->ctl_up),"crab/ota/v1/%s/ctl/up",c->board);
 snprintf(p->ctl_down,sizeof(p->ctl_down),"crab/ota/v1/%s/ctl/down",c->board);
 snprintf(p->tls_up,sizeof(p->tls_up),"crab/ota/v1/%s/tls/up",c->board);
 snprintf(p->tls_down,sizeof(p->tls_down),"crab/ota/v1/%s/tls/down",c->board);
 if(!join(p,c))goto fail;
 p->listener=socket(AF_INET,SOCK_STREAM,0);if(p->listener<0)goto fail;
 struct sockaddr_in addr={0};addr.sin_family=AF_INET;addr.sin_addr.s_addr=htonl(INADDR_LOOPBACK);
 if(bind(p->listener,(struct sockaddr*)&addr,sizeof(addr))<0||listen(p->listener,1)<0)goto fail;
 socklen_t len=sizeof(addr);if(getsockname(p->listener,(struct sockaddr*)&addr,&len)<0)goto fail;
 int one=1;ioctl(p->listener,FIONBIO,&one);
 p->done=xSemaphoreCreateBinary();if(!p->done)goto fail;
 if(xTaskCreate(worker,"mqtt-ota-proxy",4096,p,4,NULL)!=pdPASS){vSemaphoreDelete(p->done);p->done=NULL;goto fail;}
 *port=ntohs(addr.sin_port);return p;
fail:
 if(p->listener>=0)close(p->listener);
 if(p->broker>=0)close(p->broker);
 if(p->done)vSemaphoreDelete(p->done);
 free(p);return NULL;
}

bool crmt_time_request(const crmt_proxy_config*c,const uint8_t board_hash[32],const uint8_t nonce[32],uint8_t proof[144],uint64_t*elapsed_ms){
 if(!c||!board_hash||!nonce||!proof||!elapsed_ms||!c->broker||!c->user||!c->password||!c->board||strlen(c->board)!=15||!c->port)return false;
 crmt_proxy*p=calloc(1,sizeof(*p));if(!p)return false;
 p->broker=-1;bool ok=false;
 snprintf(p->ctl_up,sizeof(p->ctl_up),"crab/ota/v1/%s/ctl/up",c->board);
 snprintf(p->ctl_down,sizeof(p->ctl_down),"crab/ota/v1/%s/ctl/down",c->board);
 char client[32];uint8_t rnd[8];esp_fill_random(rnd,sizeof rnd);
 snprintf(client,sizeof(client),"cl-time-%02x%02x%02x%02x%02x%02x%02x%02x",rnd[0],rnd[1],rnd[2],rnd[3],rnd[4],rnd[5],rnd[6],rnd[7]);
 p->broker=dial(c->broker,c->port);if(p->broker<0)goto done;
 if(!cmm_init(&p->mqtt,p,sock_read,sock_send)||!cmm_connect(&p->mqtt,client,c->user,c->password,c->keepalive)||!await_ack(p,0x20,0)||!subscribe(p,p->ctl_down))goto done;
 uint8_t req[88],reply[232];memcpy(req,"CRMTIQ1\0",8);memcpy(req+8,board_hash,32);memcpy(req+40,c->session,16);memcpy(req+56,nonce,32);
 int64_t start=now();
 if(!send_mqtt(p,p->ctl_up,req,sizeof req))goto done;
 if(!wait_control(p,req,"CRMTIR1\0",reply,sizeof reply)||memcmp(reply+8,req+8,80))goto done;
 int64_t elapsed=now()-start;if(elapsed<0||elapsed>INT64_C(5000000))goto done;
 *elapsed_ms=(uint64_t)elapsed/1000;memcpy(proof,reply+88,144);ok=true;
 done:if(p->broker>=0)close(p->broker);memset(p,0,sizeof(*p));free(p);return ok;
}
