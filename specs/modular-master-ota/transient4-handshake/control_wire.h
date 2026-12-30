#ifndef TR4_CONTROL_WIRE_H
#define TR4_CONTROL_WIRE_H
#include "handshake.h"
#define TR4_CONTROL_RESULT_MAX 324u
#define TR4_COMMIT_BODY 96u
#define TR4_COMMIT_BYTES 160u
/* Transport owns verified, pinned mTLS and absolute deadline. read()==0
   means authenticated close_notify ONLY; a bare TCP EOF is an error. */
typedef struct {
 void *ctx;
 int (*read)(void *,uint8_t *,size_t);
 int (*write)(void *,const uint8_t *,size_t);
 bool (*finish_write)(void *);
} tr4_control_stream;
/* Exact shared Rust control framing, no hidden reconnects/allocations. */
bool tr4_control_route(tr4_control_stream *,uint8_t purpose);
bool tr4_control_request(tr4_control_stream *,const uint8_t request[188],uint8_t challenge[32]);
bool tr4_control_report(tr4_control_stream *,const uint8_t *body,size_t n,const uint8_t sig[64]);
bool tr4_control_result(tr4_control_stream *,uint8_t *reply,size_t expected);
/* Image stream: signed grant prefix, followed by exact signed image frame.
   Caller must verify grant then consume frame and authenticated EOF. */
bool tr4_control_result_prefix(tr4_control_stream *,uint8_t *reply,size_t expected);
bool tr4_control_commit_body(const uint8_t request[188],const tr4_anchor *,uint8_t out[TR4_COMMIT_BODY]);
bool tr4_control_verify_commit(const uint8_t request[188],const tr4_anchor *,const uint8_t authority[65],const uint8_t *reply,size_t n);
#endif
