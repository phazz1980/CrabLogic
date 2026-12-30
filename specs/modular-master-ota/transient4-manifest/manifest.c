#include "manifest.h"
#include <string.h>

typedef struct {const uint8_t *p,*end;} cursor;
static bool digit(uint8_t c){return c>='0'&&c<='9';}
static bool alnum(uint8_t c){return digit(c)||(c>='a'&&c<='z')||(c>='A'&&c<='Z');}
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
static bool name(const char s[65]){
    size_t n=0;while(n<65&&s[n])n++;
    if(!n||n>64||s[0]=='.'||s[n-1]=='.')return false;
    for(size_t i=0;i<n;i++){
        uint8_t c=(uint8_t)s[i];
        if(!alnum(c)&&c!='.'&&c!='_'&&c!='-')return false;
        if(c=='.'&&i&&s[i-1]=='.')return false;
    }return true;
}
static bool named(cursor *c,char s[65]){return json_string(c,s,65)&&name(s);}
static bool digest(cursor *c,uint8_t out[32]){
    char s[65];if(!json_string(c,s,sizeof(s))||strlen(s)!=64)return false;
    for(size_t i=0;i<32;i++){int a=hex((uint8_t)s[i*2]),b=hex((uint8_t)s[i*2+1]);if(a<0||b<0)return false;out[i]=(uint8_t)(a*16+b);}
    return true;
}
typedef struct {uint64_t nums[3];const char *pre,*build;size_t pre_len,build_len;} ver;
static bool all_digits(const char *s,size_t n){for(size_t i=0;i<n;i++)if(!digit((uint8_t)s[i]))return false;return true;}
static bool identifiers(const char **at,bool prerelease,const char **start,size_t *len){
    const char *s=*at,*first=s;
    for(;;){
        const char *id=s;
        while(alnum((uint8_t)*s)||*s=='-')s++;
        size_t n=(size_t)(s-id);
        if(!n||(prerelease&&n>1&&id[0]=='0'&&all_digits(id,n)))return false;
        if(*s!='.')break;
        s++;
    }
    *start=first;*len=(size_t)(s-first);*at=s;return true;
}
static bool semver(const char s[65],ver *v){
    size_t n=0;while(n<65&&s[n])n++;if(!n||n>64)return false;
    memset(v,0,sizeof(*v));const char *p=s;
    for(int i=0;i<3;i++){
        if(!digit((uint8_t)*p)||(*p=='0'&&digit((uint8_t)p[1])))return false;
        uint64_t x=0;do{uint64_t d=(uint64_t)(*p++-'0');if(x>(UINT64_MAX-d)/10)return false;x=x*10+d;}while(digit((uint8_t)*p));
        v->nums[i]=x;
        if(i<2&&*p++!='.')return false;
    }
    if(*p=='-'){p++;if(!identifiers(&p,true,&v->pre,&v->pre_len))return false;}
    if(*p=='+'){p++;if(!identifiers(&p,false,&v->build,&v->build_len))return false;}
    return !*p;
}
static int sizecmp(size_t a,size_t b){return a<b?-1:a>b?1:0;}
static int lex(const char *a,size_t an,const char *b,size_t bn){
    size_t n=an<bn?an:bn;int r=memcmp(a,b,n);return r?r:sizecmp(an,bn);
}
static int idcmp(const char *a,size_t an,const char *b,size_t bn,bool build){
    bool ad=all_digits(a,an),bd=all_digits(b,bn);
    if(ad!=bd)return ad?-1:1;
    if(!ad)return lex(a,an,b,bn);
    size_t orig_a=an,orig_b=bn;
    if(build){while(an&&*a=='0'){a++;an--;}while(bn&&*b=='0'){b++;bn--;}}
    int r=sizecmp(an,bn);if(!r)r=lex(a,an,b,bn);
    if(!r&&build)r=sizecmp(orig_a,orig_b);
    return r;
}
static int ids_cmp(const char *a,size_t an,const char *b,size_t bn,bool build){
    /* Rust prerelease empty sorts after nonempty; build empty is an empty
       identifier (numeric vacuously), sorts before nonempty. */
    if(!an||!bn)return an==bn?0:(!an?(build?-1:1):(build?1:-1));
    for(;;){
        size_t i=0,j=0;while(i<an&&a[i]!='.')i++;while(j<bn&&b[j]!='.')j++;
        int r=idcmp(a,i,b,j,build);if(r)return r;
        if(i==an||j==bn)return i==an?(j==bn?0:-1):1;
        a+=i+1;an-=i+1;b+=j+1;bn-=j+1;
    }
}
static int vercmp(const ver *a,const ver *b){
    for(int i=0;i<3;i++){if(a->nums[i]!=b->nums[i])return a->nums[i]<b->nums[i]?-1:1;}
    int r=ids_cmp(a->pre,a->pre_len,b->pre,b->pre_len,false);
    return r?r:ids_cmp(a->build,a->build_len,b->build,b->build_len,true);
}
static bool version(cursor *c,char s[65]){ver v;return json_string(c,s,65)&&semver(s,&v);}
static int field(const char *s,const char *const *names,size_t n){for(size_t i=0;i<n;i++)if(!strcmp(s,names[i]))return (int)i;return -1;}
static bool parse_core(cursor *c,tr4_core *out){
    const char *const names[]={"version","build_id","abi","service_abi","size","sha256","file"};
    if(!take(c,'{'))return false;
    uint32_t seen=0;
    for(;;){
        char key[65];if(!json_string(c,key,sizeof(key))||!take(c,':'))return false;
        int i=field(key,names,sizeof(names)/sizeof(names[0]));if(i<0||(seen&(1u<<i)))return false;seen|=1u<<i;
        bool ok=false;
        switch(i){
        case 0:ok=version(c,out->version);break;
        case 1:ok=named(c,out->build_id);break;
        case 2:ok=u32num(c,&out->abi)&&out->abi;break;
        case 3:ok=u32num(c,&out->service_abi)&&out->service_abi;break;
        case 4:ok=u32num(c,&out->size)&&out->size;break;
        case 5:ok=digest(c,out->digest);break;
        case 6:ok=named(c,out->file)&&strchr(out->file,'.')!=NULL;break;
        }
        if(!ok)return false;
        if(take(c,'}'))break;
        if(!take(c,','))return false;
    }
    return seen==0x7f;
}
bool tr4_parse(const uint8_t *bytes,size_t n,tr4_manifest *out){
    if(!out)return false;
    memset(out,0,sizeof(*out));
    if(!bytes||!n||n>TR4_MANIFEST_MAX)return false;
    tr4_manifest m={0};cursor c={bytes,bytes+n};
    const char *const names[]={"schema","release","sequence","security_epoch","chip","cpu","layout","flash_min_bytes","profile_id","runtime","core","components","signing_key_id"};
    if(!take(&c,'{'))return false;
    uint32_t seen=0;
    for(;;){
        char key[65];if(!json_string(&c,key,sizeof(key))||!take(&c,':'))return false;
        int i=field(key,names,sizeof(names)/sizeof(names[0]));if(i<0||(seen&(1u<<i)))return false;seen|=1u<<i;
        bool ok=false;uint32_t schema;
        switch(i){
        case 0:ok=u32num(&c,&schema)&&schema==1;break;
        case 1:ok=named(&c,m.release);break;
        case 2:ok=number(&c,UINT64_MAX,&m.sequence)&&m.sequence;break;
        case 3:ok=u32num(&c,&m.epoch);break;
        case 4:ok=named(&c,m.chip);break;
        case 5:ok=named(&c,m.cpu);break;
        case 6:ok=named(&c,m.layout);break;
        case 7:ok=u32num(&c,&m.flash_min)&&m.flash_min;break;
        case 8:ok=named(&c,m.profile);break;
        case 9:ok=named(&c,m.runtime);break;
        case 10:ok=parse_core(&c,&m.core);break;
        case 11:ok=take(&c,'[')&&take(&c,']');break; /* transient core-only policy */
        case 12:ok=named(&c,m.key_id);break;
        }
        if(!ok)return false;
        if(take(&c,'}'))break;
        if(!take(&c,','))return false;
    }
    ws(&c);if(c.p!=c.end||seen!=0x1fff)return false;
    *out=m;return true;
}
static bool auth(const tr4_key *key,const uint8_t *bytes,size_t n,const uint8_t *sig,size_t sn,tr4_manifest *out,uint8_t hash[32]){
    return name(key->id)&&key->public_key[0]==4&&bytes&&n&&n<=TR4_MANIFEST_MAX&&sig&&sn==64&&
        tr4_sha256(bytes,n,hash)&&tr4_verify_p256(key->public_key,hash,sig)&&
        tr4_parse(bytes,n,out)&&!strcmp(out->key_id,key->id);
}
static bool target(const tr4_policy *p,const tr4_manifest *m,uint32_t limit){
    return !strcmp(m->chip,p->chip)&&!strcmp(m->cpu,p->cpu)&&!strcmp(m->layout,TR4_LAYOUT)&&
        !strcmp(m->profile,p->profile)&&!strcmp(m->runtime,p->runtime)&&
        m->flash_min==TR4_FLASH_BYTES&&m->sequence>=p->base_sequence&&m->epoch>=p->base_epoch&&
        m->core.size<=limit;
}
static void lebytes(uint8_t **at,uint64_t x,size_t n){for(size_t i=0;i<n;i++){*(*at)++=(uint8_t)x;x>>=8;}}
bool tr4_authorize_pair(const tr4_policy *p,const uint8_t *mb,size_t mn,const uint8_t *ms,size_t msn,
    const uint8_t *rb,size_t rn,const uint8_t *rs,size_t rsn,tr4_plan *out){
    if(!out)return false;
    memset(out,0,sizeof(*out));
    if(!p||!p->base_valid||!p->authenticated||!p->core_right||!p->components_right||
        !name(p->board)||!name(p->chip)||strcmp(p->chip,"esp32c6")||!name(p->cpu)||!name(p->profile)||!name(p->runtime)||
        !name(p->main_key.id)||!name(p->rec_key.id)||!strcmp(p->main_key.id,p->rec_key.id)||
        !memcmp(p->main_key.public_key,p->rec_key.public_key,65)||p->installed_count>64||
        p->flash_bytes!=TR4_FLASH_BYTES||p->main_offset!=TR4_MAIN_OFFSET||p->main_bytes!=TR4_MAIN_BYTES||
        p->rec_offset!=TR4_REC_OFFSET||p->rec_bytes!=TR4_REC_BYTES||p->metadata_required>p->metadata_free)return false;
    tr4_plan plan={0};uint8_t mh[32],rh[32];ver base,mainv;
    if(!semver(p->base_version,&base)||
        !auth(&p->main_key,mb,mn,ms,msn,&plan.main_manifest,mh)||
        !auth(&p->rec_key,rb,rn,rs,rsn,&plan.rec_manifest,rh))return false;
    const tr4_manifest *m=&plan.main_manifest,*r=&plan.rec_manifest;
    if(!target(p,m,p->main_bytes)||!target(p,r,p->rec_bytes)||m->sequence!=r->sequence||m->epoch!=r->epoch||
        !memcmp(m->core.digest,r->core.digest,32)||!memcmp(r->core.digest,p->base_digest,32)||
        (m->sequence==p->base_sequence&&(m->epoch!=p->base_epoch||memcmp(m->core.digest,p->base_digest,32)||strcmp(m->core.version,p->base_version)))||
        (!memcmp(m->core.digest,p->base_digest,32)&&strcmp(m->core.version,p->base_version))||
        !semver(m->core.version,&mainv)||vercmp(&mainv,&base)<0)return false;
    for(size_t i=0;i<p->installed_count;i++){
        const tr4_installed *c=&p->installed[i];
        if(!c->abi_min||c->abi_min>c->abi_max||!c->service_abi||m->core.abi<c->abi_min||
            m->core.abi>c->abi_max||m->core.service_abi!=c->service_abi)return false;
    }
    /* Exact Rust recovery::Plan binding, includes the terminating NUL. */
    static const char domain[]="CrabLogic/transient4-v1";
    uint8_t buf[sizeof(domain)+64+64+8+4+32+16],*at=buf;
    memcpy(at,domain,sizeof(domain));at+=sizeof(domain);
    memcpy(at,mh,32);at+=32;memcpy(at,rh,32);at+=32;
    size_t n=strlen(p->board);memcpy(at,p->board,n);at+=n;
    lebytes(&at,p->base_sequence,8);lebytes(&at,p->base_epoch,4);
    memcpy(at,p->base_digest,32);at+=32;
    lebytes(&at,p->main_offset,4);lebytes(&at,p->rec_offset,4);lebytes(&at,p->main_bytes,4);lebytes(&at,p->rec_bytes,4);
    if(!tr4_sha256(buf,(size_t)(at-buf),plan.binding)||memcmp(plan.binding,p->expected_binding,32))return false;
    *out=plan;return true;
}
bool tr4_image_matches(const tr4_core *core,const uint8_t *image,size_t size){
    uint8_t hash[32];return core&&image&&size==core->size&&tr4_sha256(image,size,hash)&&!memcmp(hash,core->digest,32);
}
