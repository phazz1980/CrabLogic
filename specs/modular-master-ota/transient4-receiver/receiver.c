#include "receiver.h"
#include "hash_stream.h"
#include <stdlib.h>
#include <string.h>

static uint64_t le(const uint8_t *p,size_t n){
    uint64_t x=0;for(size_t i=0;i<n;i++)x|=(uint64_t)p[i]<<(8*i);return x;
}
static bool exact(const tr4_rx_io *io,void *ctx,uint8_t *out,size_t n){
    while(n){
        if(io->expired(ctx))return false;
        int k=io->read(ctx,out,n);
        if(k<=0||(size_t)k>n||io->expired(ctx))return false;
        out+=k;n-=(size_t)k;
    }
    return true;
}
static bool end(const tr4_rx_io *io,void *ctx){
    if(io->expired(ctx))return false;
    uint8_t x;
    return io->read(ctx,&x,1)==0&&!io->expired(ctx);
}
static bool same_tx(const tr4_transaction *a,const tr4_transaction *b){
    return a->generation&&a->generation==b->generation&&a->revision==b->revision&&!memcmp(a->id,b->id,16);
}
static bool advanced(const tr4_transaction *old,const tr4_transaction *new_tx,bool increment){
    if(old->generation!=new_tx->generation||memcmp(old->id,new_tx->id,16))return false;
    return increment?old->revision!=UINT32_MAX&&new_tx->revision==old->revision+1:new_tx->revision==old->revision;
}
tr4_rx_result tr4_receive(const tr4_rx_io *io,void *ioctx,const tr4_rx_backend *b,void *ctx){
    if(!io||!io->read||!io->expired||!b||!b->load||!b->authorize_write||!b->begin||
       !b->write||!b->finish||!b->readback||!b->abort||!b->record_staged||!b->permit_trial||!b->select_main)
        return TR4_RX_POLICY;
    uint8_t h[TR4_RX_HEADER_BYTES],ms[64],rs[64],digest[32];
    static const uint8_t magic[8]={'T','R','4','R','X','1',0,0};
    if(!exact(io,ioctx,h,sizeof(h))||memcmp(h,magic,sizeof(magic)))return TR4_RX_FRAME;
    uint32_t mn=(uint32_t)le(h+8,4),rn=(uint32_t)le(h+12,4),size=(uint32_t)le(h+16,4);
    tr4_transaction tx={0};tx.generation=le(h+20,8);memcpy(tx.id,h+28,16);tx.revision=(uint32_t)le(h+44,4);
    uint8_t zero[16]={0};
    if(!mn||mn>TR4_MANIFEST_MAX||!rn||rn>TR4_MANIFEST_MAX||!size||size>TR4_MAIN_BYTES||
       !tx.generation||!memcmp(tx.id,zero,16))return TR4_RX_FRAME;
    tr4_rx_result result=TR4_RX_MEMORY;
    tr4_rx_snapshot *snap=calloc(1,sizeof(*snap));tr4_plan *plan=calloc(1,sizeof(*plan));
    uint8_t *main=NULL,*rec=NULL,*chunk=NULL;
    tr4_stream_hash hash={0};bool begin_attempted=false;
    if(!snap||!plan)goto done;
    // Load only from trusted local backend; header is not authorization.
    if(!b->load(ctx,snap)||!same_tx(&snap->tx,&tx)||
       (snap->phase!=TR4_RECOVERY_READY&&snap->phase!=TR4_MAIN_WRITING)){
        result=TR4_RX_POLICY;goto done;
    }
    main=malloc(mn);rec=malloc(rn);
    if(!main||!rec)goto done;
    if(!exact(io,ioctx,main,mn)||!exact(io,ioctx,ms,sizeof(ms))||
       !exact(io,ioctx,rec,rn)||!exact(io,ioctx,rs,sizeof(rs))){
        result=TR4_RX_IO;goto done;
    }
    if(!tr4_authorize_pair(&snap->policy,main,mn,ms,sizeof(ms),rec,rn,rs,sizeof(rs),plan)||
       plan->main_manifest.core.size!=size){
        result=TR4_RX_VERIFY;goto done;
    }
    bool first=snap->phase==TR4_RECOVERY_READY;
    if(tx.revision>UINT32_MAX-(first?3u:2u)){result=TR4_RX_JOURNAL;goto done;}
    free(main);main=NULL;free(rec);rec=NULL;free(snap);snap=NULL;
    chunk=malloc(TR4_RX_CHUNK);
    if(!chunk||!tr4_hash_start(&hash))goto done;
    if(io->expired(ioctx)){result=TR4_RX_IO;goto done;}
    // No lease/erase/write before exact signatures, policy, sizes and binding.
    tr4_transaction confirmed={0};
    if(!b->authorize_write(ctx,&tx,plan,&confirmed)||!advanced(&tx,&confirmed,first)){result=TR4_RX_JOURNAL;goto done;}
    tx=confirmed;
    if(io->expired(ioctx)){result=TR4_RX_IO;goto done;}
    // Even a failed begin can allocate SDK handle; abort must be safe.
    begin_attempted=true;
    if(!b->begin(ctx,size)){result=TR4_RX_WRITE;goto done;}
    for(uint32_t offset=0;offset<size;){
        size_t n=size-offset>TR4_RX_CHUNK?TR4_RX_CHUNK:size-offset;
        if(!exact(io,ioctx,chunk,n)){result=TR4_RX_IO;goto done;}
        if(!tr4_hash_update(&hash,chunk,n)||!b->write(ctx,offset,chunk,n)){result=TR4_RX_WRITE;goto done;}
        offset+=(uint32_t)n;
    }
    if(!end(io,ioctx)||!tr4_hash_finish(&hash,digest)||
       memcmp(digest,plan->main_manifest.core.digest,32)){result=TR4_RX_IMAGE;goto done;}
    tr4_hash_free(&hash);
    if(!b->finish(ctx)){result=TR4_RX_IMAGE;goto done;}
    if(!tr4_hash_start(&hash)){result=TR4_RX_MEMORY;goto done;}
    for(uint32_t offset=0;offset<size;){
        size_t n=size-offset>TR4_RX_CHUNK?TR4_RX_CHUNK:size-offset;
        if(!b->readback(ctx,offset,chunk,n)||!tr4_hash_update(&hash,chunk,n)){result=TR4_RX_READBACK;goto done;}
        offset+=(uint32_t)n;
    }
    if(!tr4_hash_finish(&hash,digest)||memcmp(digest,plan->main_manifest.core.digest,32)){
        result=TR4_RX_READBACK;goto done;
    }
    // A verified image is still not authority to change the boot selection.
    if(!b->record_staged(ctx,&tx,plan,&confirmed)||!advanced(&tx,&confirmed,true)){
        result=TR4_RX_JOURNAL;goto done;
    }
    tx=confirmed;
    if(!b->permit_trial(ctx,&tx,plan,&confirmed)||!advanced(&tx,&confirmed,true)){
        result=TR4_RX_JOURNAL;goto done;
    }
    tx=confirmed;
    if(!b->select_main(ctx,&tx,plan)){result=TR4_RX_SELECT;goto done;}
    result=TR4_RX_OK;
done:
    if(begin_attempted&&result!=TR4_RX_OK)b->abort(ctx);
    tr4_hash_free(&hash);free(chunk);free(main);free(rec);free(plan);free(snap);
    return result;
}
