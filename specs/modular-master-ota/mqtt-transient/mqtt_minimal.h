#ifndef CRAB_MQTT_MINIMAL_H
#define CRAB_MQTT_MINIMAL_H
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#define CMM_MAX_PACKET 1400
typedef int (*cmm_recv)(void*,uint8_t*,size_t); /* +bytes; 0 timeout; -1 closed/error */
typedef int (*cmm_send)(void*,const uint8_t*,size_t);
typedef struct {
 void *ctx;cmm_recv read;cmm_send write;
 uint16_t packet_id;uint8_t buf[CMM_MAX_PACKET];size_t used;
} cmm_client;
typedef struct { uint8_t type; const uint8_t *body; size_t len; } cmm_packet;
typedef struct { const uint8_t *topic,*data; uint16_t topic_len,packet_id; size_t data_len; bool retained,dup; } cmm_message;
bool cmm_init(cmm_client*,void*,cmm_recv,cmm_send);
bool cmm_connect(cmm_client*,const char*,const char*,const char*,uint16_t keepalive);
bool cmm_subscribe(cmm_client*,const char*,uint16_t *packet_id);
bool cmm_publish(cmm_client*,const char*,const uint8_t*,size_t,uint16_t *packet_id);
bool cmm_ping(cmm_client*);
bool cmm_puback(cmm_client*,uint16_t);
/* Packet data borrowed until the next cmm_consume. */
int cmm_poll(cmm_client*,cmm_packet*);
void cmm_consume(cmm_client*);
bool cmm_message_parse(const cmm_packet*,cmm_message*);
#endif
