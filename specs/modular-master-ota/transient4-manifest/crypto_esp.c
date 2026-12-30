/* ESP-IDF verification backend. No signing/private keys. */
#include "manifest.h"
#include "mbedtls/sha256.h"
#include "mbedtls/ecdsa.h"
bool tr4_sha256(const uint8_t *data,size_t len,uint8_t out[32]){
    return data&&mbedtls_sha256(data,len,out,0)==0;
}
bool tr4_verify_p256(const uint8_t key[65],const uint8_t hash[32],const uint8_t sig[64]){
    if(key[0]!=4)return false;
    mbedtls_ecp_group grp;mbedtls_ecp_point q;mbedtls_mpi r,s;
    mbedtls_ecp_group_init(&grp);mbedtls_ecp_point_init(&q);mbedtls_mpi_init(&r);mbedtls_mpi_init(&s);
    bool ok=mbedtls_ecp_group_load(&grp,MBEDTLS_ECP_DP_SECP256R1)==0&&
        mbedtls_ecp_point_read_binary(&grp,&q,key,65)==0&&mbedtls_ecp_check_pubkey(&grp,&q)==0&&
        mbedtls_mpi_read_binary(&r,sig,32)==0&&mbedtls_mpi_read_binary(&s,sig+32,32)==0&&
        mbedtls_ecdsa_verify(&grp,hash,32,&q,&r,&s)==0;
    mbedtls_mpi_free(&s);mbedtls_mpi_free(&r);mbedtls_ecp_point_free(&q);mbedtls_ecp_group_free(&grp);
    return ok;
}
