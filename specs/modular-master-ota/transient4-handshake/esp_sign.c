#include "esp_handshake.h"
#include "esp_random.h"
#include "mbedtls/asn1.h"
#include "mbedtls/bignum.h"
#include <string.h>
static int rng(void *ctx,unsigned char *out,size_t n){
 tr4_esp_signer *s=ctx;
 if(!s->entropy_active(s->ctx))return -1;
 esp_fill_random(out,n);return 0;
}
bool tr4_esp_sign_digest(void *ctx,const uint8_t digest[32],uint8_t sig[64]){
 if(!sig)return false;
 memset(sig,0,64);
 tr4_esp_signer *s=ctx;
 if(!s||!digest||!s->borrow||!s->release||!s->entropy_active||!s->entropy_active(s->ctx))return false;
 mbedtls_pk_context *key=s->borrow(s->ctx);
 if(!key)return false;
 unsigned char der[80];size_t n=0;
 bool ok=mbedtls_pk_can_do(key,MBEDTLS_PK_ECDSA)&&mbedtls_pk_get_bitlen(key)==256&&
 mbedtls_pk_sign(key,MBEDTLS_MD_SHA256,digest,32,der,sizeof(der),&n,rng,s)==0&&n>0&&n<=sizeof(der);
 s->release(s->ctx,key);
 mbedtls_mpi r,t;mbedtls_mpi_init(&r);mbedtls_mpi_init(&t);
 if(ok){
  unsigned char *p=der,*end=der+n;size_t len=0;
  ok=mbedtls_asn1_get_tag(&p,end,&len,MBEDTLS_ASN1_CONSTRUCTED|MBEDTLS_ASN1_SEQUENCE)==0&&
  len==(size_t)(end-p)&&mbedtls_asn1_get_mpi(&p,end,&r)==0&&mbedtls_asn1_get_mpi(&p,end,&t)==0&&p==end&&
  mbedtls_mpi_cmp_int(&r,0)>0&&mbedtls_mpi_cmp_int(&t,0)>0&&
  mbedtls_mpi_write_binary(&r,sig,32)==0&&mbedtls_mpi_write_binary(&t,sig+32,32)==0;
 }
 mbedtls_mpi_free(&r);mbedtls_mpi_free(&t);
 if(!ok)memset(sig,0,64);
 return ok;
}
