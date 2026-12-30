#include "hash_stream.h"
#include "mbedtls/sha256.h"
#include <stdlib.h>
void tr4_hash_free(tr4_stream_hash *h){
    if(!h||!h->ctx)return;
    mbedtls_sha256_free(h->ctx);free(h->ctx);h->ctx=NULL;
}
bool tr4_hash_start(tr4_stream_hash *h){
    if(!h)return false;
    h->ctx=malloc(sizeof(mbedtls_sha256_context));
    if(!h->ctx)return false;
    mbedtls_sha256_init(h->ctx);
    if(mbedtls_sha256_starts(h->ctx,0)!=0){tr4_hash_free(h);return false;}
    return true;
}
bool tr4_hash_update(tr4_stream_hash *h,const uint8_t *b,size_t n){
    return h&&h->ctx&&b&&mbedtls_sha256_update(h->ctx,b,n)==0;
}
bool tr4_hash_finish(tr4_stream_hash *h,uint8_t out[32]){
    return h&&h->ctx&&out&&mbedtls_sha256_finish(h->ctx,out)==0;
}
