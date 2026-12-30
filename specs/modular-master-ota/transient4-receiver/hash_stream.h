#ifndef TR4_HASH_STREAM_H
#define TR4_HASH_STREAM_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
typedef struct {void *ctx;} tr4_stream_hash;
bool tr4_hash_start(tr4_stream_hash *h);
bool tr4_hash_update(tr4_stream_hash *h,const uint8_t *bytes,size_t n);
bool tr4_hash_finish(tr4_stream_hash *h,uint8_t out[32]);
void tr4_hash_free(tr4_stream_hash *h);
#endif
