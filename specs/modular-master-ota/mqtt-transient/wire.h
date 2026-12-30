#ifndef CRAB_MQTT_TRANSIENT_H
#define CRAB_MQTT_TRANSIENT_H
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#define CRMT_MAX_DATA 1024
#define CRMT_HEADER 48
#define CRMT_DATA 1
#define CRMT_ACK 2
#define CRMT_CLOSE 3
typedef struct { uint8_t session[16],stream[16]; } crmt_id;
typedef struct { crmt_id id; uint8_t kind; uint32_t seq; const uint8_t *data; uint16_t len; } crmt_frame;
typedef struct {
  crmt_id id;
  uint32_t send_seq,recv_seq;
  uint16_t last_len;
  uint8_t last[CRMT_MAX_DATA];
  bool pending,closed;
} crmt_ordered;
typedef enum {CRMT_REJECT=-1,CRMT_IGNORED=0,CRMT_ACCEPT=1,CRMT_DUPLICATE=2} crmt_result;
size_t crmt_encode(const crmt_frame *f,uint8_t *out,size_t cap);
bool crmt_decode(const uint8_t *packet,size_t n,crmt_frame *f);
bool crmt_init(crmt_ordered *o,const crmt_id *id);
bool crmt_send(crmt_ordered *o,const uint8_t *data,uint16_t n,crmt_frame *out);
bool crmt_ack(crmt_ordered *o,const crmt_frame *f);
/* Commit only after the receive queue has accepted all bytes. */
crmt_result crmt_receive(crmt_ordered *o,const crmt_frame *f,uint8_t *out,size_t cap,crmt_frame *ack);
#endif
