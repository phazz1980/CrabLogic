#include "hash_stream.h"
#include <windows.h>
#include <bcrypt.h>
#include <stdlib.h>
#include <limits.h>
typedef struct {BCRYPT_ALG_HANDLE alg;BCRYPT_HASH_HANDLE hash;uint8_t *object;} ctx;
void tr4_hash_free(tr4_stream_hash *h){
    if(!h||!h->ctx)return;
    ctx *c=h->ctx;
    if(c->hash)BCryptDestroyHash(c->hash);
    if(c->alg)BCryptCloseAlgorithmProvider(c->alg,0);
    free(c->object);free(c);h->ctx=NULL;
}
bool tr4_hash_start(tr4_stream_hash *h){
    if(!h)return false;h->ctx=NULL;
    ctx *c=calloc(1,sizeof(*c));if(!c)return false;h->ctx=c;
    ULONG len=0,got=0;
    if(BCryptOpenAlgorithmProvider(&c->alg,BCRYPT_SHA256_ALGORITHM,NULL,0)<0||
       BCryptGetProperty(c->alg,BCRYPT_OBJECT_LENGTH,(PUCHAR)&len,sizeof(len),&got,0)<0||
       got!=sizeof(len)||!len||!(c->object=malloc(len))||
       BCryptCreateHash(c->alg,&c->hash,c->object,len,NULL,0,0)<0){
        tr4_hash_free(h);return false;
    }
    return true;
}
bool tr4_hash_update(tr4_stream_hash *h,const uint8_t *b,size_t n){
    if(!h||!h->ctx||!b||n>ULONG_MAX)return false;
    return BCryptHashData(((ctx*)h->ctx)->hash,(PUCHAR)b,(ULONG)n,0)>=0;
}
bool tr4_hash_finish(tr4_stream_hash *h,uint8_t out[32]){
    return h&&h->ctx&&out&&BCryptFinishHash(((ctx*)h->ctx)->hash,out,32,0)>=0;
}
