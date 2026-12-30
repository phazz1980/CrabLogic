#include "authority.h"
#include "hash_stream.h"
#include <string.h>
typedef struct {const uint8_t *p,*end;} cursor;
static bool digit(uint8_t c){return c>='0'&&c<='9';}
static int hex(uint8_t c){if(digit(c))return c-'0';if(c>='a'&&c<='f')return c-'a'+10;if(c>='A'&&c<='F')return c-'A'+10;return -1;}
static void ws(cursor *c){while(c->p<c->end&&(*c->p==' '||*c->p=='\n'||*c->p=='\r'||*c->p=='\t'))c->p++;}
static bool take(cursor *c,uint8_t b){ws(c);if(c->p==c->end||*c->p!=b)return false;c->p++;return true;}
/* All accepted Rust Manifest string fields are ASCII by name/semver/hex
   policy. Decode escapes before matching fields to catch escaped duplicates.
   Non-ASCII UTF8 (including valid Unicode) is never legal in this subset. */
static bool json_string(cursor *c,char *s,size_t cap){
    if(!take(c,'"'))return false;
    size_t n=0;
    while(c->p<c->end){
        uint8_t v=*c->p++;
        if(v=='"'){s[n]=0;return true;}
        if(v<32||v>=128)return false;
        if(v=='\\'){
            if(c->p==c->end)return false;
            v=*c->p++;
            if(v=='u'){
                if((size_t)(c->end-c->p)<4)return false;
                uint32_t x=0;
                for(int i=0;i<4;i++){int h=hex(*c->p++);if(h<0)return false;x=(x<<4)|(uint32_t)h;}
                if(!x||x>=128)return false;
                v=(uint8_t)x;
            }else if(v=='b')v=8;
            else if(v=='f')v=12;
            else if(v=='n')v=10;
            else if(v=='r')v=13;
            else if(v=='t')v=9;
            else if(v!='"'&&v!='\\'&&v!='/')return false;
        }
        if(!v||n+1>=cap)return false;
        s[n++]=(char)v;
    }
    return false;
}
static bool number(cursor *c,uint64_t limit,uint64_t *v){
    ws(c);if(c->p==c->end||!digit(*c->p))return false;
    uint64_t x=0;
    if(*c->p=='0'&&c->end-c->p>=2&&digit(c->p[1]))return false;
    do{
        uint64_t d=(uint64_t)(*c->p++-'0');
        if(x>(limit-d)/10)return false;
        x=x*10+d;
    }while(c->p<c->end&&digit(*c->p));
    *v=x;return true;
}
static bool u32num(cursor *c,uint32_t *v){uint64_t x;if(!number(c,UINT32_MAX,&x))return false;*v=(uint32_t)x;return true;}

static uint32_t le32(const uint8_t *p){return (uint32_t)p[0]|((uint32_t)p[1]<<8)|((uint32_t)p[2]<<16)|((uint32_t)p[3]<<24);}
static uint64_t le64(const uint8_t *p){return (uint64_t)le32(p)|((uint64_t)le32(p+4)<<32);}
static uint32_t crc32(const uint8_t *p,size_t n){
 uint32_t x=UINT32_MAX;
 for(size_t i=0;i<n;i++){x^=p[i];for(unsigned j=0;j<8;j++)x=(x>>1)^((0u-(x&1u))&0xedb88320u);}
 return ~x;
}
static bool all(const uint8_t *p,size_t n,uint8_t v){for(size_t i=0;i<n;i++)if(p[i]!=v)return false;return true;}
bool tr4_decode_anchor(const uint8_t *b,size_t n,tr4_anchor *out){
 if(!out)return false;
 memset(out,0,sizeof(*out));
 if(!b||n!=TR4_ANCHOR_BYTES||memcmp(b,"CTA1",4)||!all(b+5,3,0)||le32(b+52)!=crc32(b,52))return false;
 if(b[4]==0)return all(b+8,44,0);
 if(b[4]>2||!le64(b+8))return false;
 out->slot=b[4];out->generation=le64(b+8);out->revision=le32(b+16);memcpy(out->sha256,b+20,32);
 return true;
}
static int field(const char *s,const char *const *names,size_t n){for(size_t i=0;i<n;i++)if(!strcmp(s,names[i]))return (int)i;return -1;}
static bool array(cursor *c,uint8_t *out,size_t n){
 if(!take(c,'['))return false;
 for(size_t i=0;i<n;i++){
  uint64_t x;
  if((i&&!take(c,','))||!number(c,255,&x))return false;
  out[i]=(uint8_t)x;
 }
 return take(c,']');
}
static bool pair(cursor *c,const char *key1,const char *key2,bool tx,tr4_journal *j){
 if(!take(c,'{'))return false;
 unsigned seen=0;
 for(unsigned i=0;i<2;i++){
  char key[24];
  if((i&&!take(c,','))||!json_string(c,key,sizeof(key))||!take(c,':'))return false;
  if(!strcmp(key,key1)&&!(seen&1)){
   seen|=1;
   if(tx){if(!number(c,UINT64_MAX,&j->generation))return false;}
   else if(!u32num(c,&j->backup_bytes))return false;
  }else if(!strcmp(key,key2)&&!(seen&2)){
   seen|=2;
   if(tx){if(!array(c,j->id,16))return false;}
   else if(!array(c,j->backup_sha256,32))return false;
  }else return false;
 }
 return seen==3&&take(c,'}');
}
static bool json(const uint8_t *b,size_t n,tr4_journal *j){
 static const char *const fields[]={"schema","tx","revision","binding","backup","boot_id","phase"};
 static const char *const phases[]={"prepared","backup_durable","recovery_owned","recovery_staged","recovery_ready","main_writing","main_staged","main_trial","main_confirmed","handoff","restoring","complete","abort_handoff","abort_restoring","aborted"};
 cursor c={b,b+n};uint32_t seen=0;
 if(!take(&c,'{'))return false;
 for(unsigned f=0;f<7;f++){
  char key[24];if((f&&!take(&c,','))||!json_string(&c,key,sizeof(key))||!take(&c,':'))return false;
  int i=field(key,fields,7);if(i<0||(seen&(1u<<i)))return false;
  seen|=1u<<i;bool ok=false;
  switch(i){
  case 0:{uint32_t schema;ok=u32num(&c,&schema)&&schema==1;break;}
  case 1:ok=pair(&c,"generation","id",true,j);break;
  case 2:ok=u32num(&c,&j->revision);break;
  case 3:ok=array(&c,j->binding,32);break;
  case 4:ok=pair(&c,"bytes","sha256",false,j);break;
  case 5:ok=number(&c,UINT64_MAX,&j->boot_id);break;
  case 6:{char phase[24];if(!json_string(&c,phase,sizeof(phase)))return false;int p=field(phase,phases,15);ok=p>=0;if(ok)j->phase=(tr4_jphase)p;break;}
  }
  if(!ok)return false;
 }
 if(seen!=127||!take(&c,'}'))return false;
 ws(&c);
 return c.p==c.end&&j->generation!=0&&!all(j->id,16,0)&&
 ((j->revision==0)==(j->phase==TR4_J_PREPARED))&&
 (!(j->phase>=TR4_J_RECOVERY_READY&&j->phase<=TR4_J_COMPLETE)||j->boot_id!=0);
}
bool tr4_decode_record(const uint8_t *b,size_t n,const tr4_anchor *a,tr4_journal *out){
 if(!out)return false;
 memset(out,0,sizeof(*out));
 if(!b||!a||n!=TR4_RECORD_BYTES||a->slot<1||a->slot>2||!a->generation||memcmp(b,"CRJ1",4)||
 b[4]!=1||b[5]!=0||b[6]!=40||b[7]!=0)return false;
 uint32_t len=le32(b+36);if(!len||len>2048)return false;
 size_t end=40u+len;
 if(crc32(b,end)!=le32(b+end)||!all(b+end+4,n-end-4,0xff))return false;
 tr4_stream_hash h={0};uint8_t digest[32];
 bool ok=tr4_hash_start(&h)&&tr4_hash_update(&h,b,n)&&tr4_hash_finish(&h,digest);
 tr4_hash_free(&h);
 if(!ok||memcmp(digest,a->sha256,32))return false;
 tr4_journal j={0};
 if(!json(b+40,len,&j)||j.generation!=le64(b+8)||j.revision!=le32(b+16)||memcmp(j.id,b+20,16)||
 j.generation!=a->generation||j.revision!=a->revision)return false;
 *out=j;return true;
}
bool tr4_read_authorized(const tr4_authority_io *io,void *ctx,const tr4_operation *op,uint8_t scratch[TR4_RECORD_BYTES],tr4_journal *out){
 if(!out)return false;
 memset(out,0,sizeof(*out));
 if(!io||!io->protected_anchor||!io->mirror_anchor||!io->read_sector||!io->authorize_local||!op||!scratch||!op->local_boot_id||op->local_boot_id<op->journal_boot_id)return false;
 uint8_t a[TR4_ANCHOR_BYTES],m[TR4_ANCHOR_BYTES];tr4_anchor anchor;
 if(!io->protected_anchor(ctx,a)||!io->mirror_anchor(ctx,m)||memcmp(a,m,sizeof(a))||!tr4_decode_anchor(a,sizeof(a),&anchor)||!anchor.slot)return false;
 for(size_t off=0;off<TR4_RECORD_BYTES;off+=256)
  if(!io->read_sector(ctx,anchor.slot,off,scratch+off,256))return false;
 tr4_journal j;
 if(!tr4_decode_record(scratch,TR4_RECORD_BYTES,&anchor,&j)||j.generation!=op->generation||j.revision!=op->revision||
 j.boot_id!=op->journal_boot_id||j.phase!=op->phase||memcmp(j.id,op->id,16)||memcmp(j.binding,op->binding,32)||
 !io->authorize_local(ctx,&j,op))return false;
 /* Re-read authoritative anchor under the same exclusive lock. */
 if(!io->protected_anchor(ctx,m)||memcmp(a,m,sizeof(a))||!io->mirror_anchor(ctx,m)||memcmp(a,m,sizeof(a)))return false;
 *out=j;return true;
}
