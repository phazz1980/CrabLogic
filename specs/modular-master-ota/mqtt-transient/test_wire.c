#include "wire.h"
#include <assert.h>
#include <string.h>
int main(void){
 crmt_id id={{1},{2}};crmt_ordered a,b;assert(crmt_init(&a,&id)&&crmt_init(&b,&id));
 unsigned char msg[]={9,8,7},packet[CRMT_HEADER+CRMT_MAX_DATA],out[3];
 crmt_frame f,got,ack;assert(crmt_send(&a,msg,3,&f));
 size_t n=crmt_encode(&f,packet,sizeof(packet));assert(n==51);
 assert(crmt_decode(packet,n,&got));assert(crmt_receive(&b,&got,out,2,&ack)==CRMT_IGNORED);
 assert(crmt_receive(&b,&got,out,3,&ack)==CRMT_ACCEPT);assert(!memcmp(out,msg,3));
 assert(crmt_receive(&b,&got,out,3,&ack)==CRMT_DUPLICATE);assert(crmt_ack(&a,&ack));assert(!crmt_ack(&a,&ack));
 packet[48]^=1;assert(crmt_decode(packet,n,&got));assert(crmt_receive(&b,&got,out,3,&ack)==CRMT_REJECT);
 packet[41]=1;assert(!crmt_decode(packet,n,&got));return 0;
}
