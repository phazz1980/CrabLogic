/* Host test backend; genuine ECDSA P-256 through Windows CNG. */
#include "manifest.h"
#include <windows.h>
#include <bcrypt.h>
#include <string.h>
#include <limits.h>
bool tr4_sha256(const uint8_t *data,size_t len,uint8_t out[32]){
    BCRYPT_ALG_HANDLE alg=NULL;
    if(!data||len>ULONG_MAX||BCryptOpenAlgorithmProvider(&alg,BCRYPT_SHA256_ALGORITHM,NULL,0)<0)return false;
    bool ok=BCryptHash(alg,NULL,0,(PUCHAR)data,(ULONG)len,out,32)>=0;
    BCryptCloseAlgorithmProvider(alg,0);return ok;
}
bool tr4_verify_p256(const uint8_t key[65],const uint8_t hash[32],const uint8_t sig[64]){
    if(key[0]!=4)return false;
    BCRYPT_ALG_HANDLE alg=NULL; BCRYPT_KEY_HANDLE pub=NULL;
    struct {BCRYPT_ECCKEY_BLOB header;uint8_t xy[64];} blob;
    blob.header.dwMagic=BCRYPT_ECDSA_PUBLIC_P256_MAGIC;blob.header.cbKey=32;memcpy(blob.xy,key+1,64);
    if(BCryptOpenAlgorithmProvider(&alg,BCRYPT_ECDSA_P256_ALGORITHM,NULL,0)<0)return false;
    bool ok=BCryptImportKeyPair(alg,NULL,BCRYPT_ECCPUBLIC_BLOB,&pub,(PUCHAR)&blob,sizeof(blob),0)>=0&&
        BCryptVerifySignature(pub,NULL,(PUCHAR)hash,32,(PUCHAR)sig,64,0)>=0;
    if(pub)BCryptDestroyKey(pub);
    BCryptCloseAlgorithmProvider(alg,0);return ok;
}
