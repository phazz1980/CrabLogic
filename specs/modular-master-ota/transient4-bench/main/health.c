#include "health.h"
#include "shared_config.h"
#include "manifest.h"
#include <string.h>
uint32_t t4_crc32(const uint8_t *b, size_t n) {
    uint32_t crc=UINT32_MAX;
    for(size_t i=0;i<n;++i){crc^=b[i];for(int j=0;j<8;++j)crc=(crc>>1)^(UINT32_C(0xedb88320)&(0u-(crc&1u)));}
    return ~crc;
}
static uint64_t le(const uint8_t *p,size_t n){uint64_t x=0;for(size_t i=0;i<n;++i)x|=(uint64_t)p[i]<<(8*i);return x;}
static void put(uint8_t *p,uint64_t x,size_t n){for(size_t i=0;i<n;++i){p[i]=(uint8_t)x;x>>=8;}}
static bool nonzero(const uint8_t *p,size_t n){uint8_t v=0;for(size_t i=0;i<n;++i)v|=p[i];return v!=0;}
static bool fixed_text(const uint8_t *p,size_t n,const char *s){
    size_t len=strlen(s);return len<n&&!memcmp(p,s,len)&&!nonzero(p+len,n-len);
}
bool t4_read_seed(const uint8_t *b,size_t n,const char *board,t4_seed_info *out){
    if(!out)return false;
    memset(out,0,sizeof(*out));
    if(!b||!board||n!=T4_SEED_BYTES||memcmp(b,"TR4LABS1",8)||t4_crc32(b,540)!=(uint32_t)le(b+540,4)||
       !fixed_text(b+8,65,board)||!fixed_text(b+73,65,"0.0.1")||le(b+170,8)!=1||le(b+178,4)!=1||
       !nonzero(b+138,32))return false;
    uint32_t main_size=(uint32_t)le(b+496,4),rec_size=(uint32_t)le(b+460,4);
    uint64_t boot=le(b+532,8);
    if(!main_size||main_size>TR4_MAIN_BYTES||main_size%16||!rec_size||rec_size>TR4_REC_BYTES||
       !nonzero(b+500,32)||!nonzero(b+464,32)||!boot||boot==UINT64_MAX)return false;
    out->main_bytes=main_size;out->boot_floor=boot;memcpy(out->main_sha,b+500,32);memcpy(out->base_sha,b+138,32);return true;
}
bool t4_fixture_ok(uint32_t retained,const uint8_t *cfg,size_t n,const uint8_t expected[32]){
    uint8_t actual[32];crab_shared_config c={0};
    bool ok=retained==T4_RETAIN_VALUE&&cfg&&expected&&crab_config_decode(cfg,n,&c)&&
        c.wifi_complete&&c.mqtt_complete&&(c.wifi_mode&1u)&&c.ssid[0]&&c.broker[0]&&
        tr4_sha256(cfg,n,actual)&&!memcmp(actual,expected,sizeof(actual));
    volatile uint8_t *p=(volatile uint8_t *)&c;for(size_t i=0;i<sizeof(c);++i)p[i]=0;return ok;
}
bool t4_sta_cfg(const uint8_t *ssid,size_t sn,const uint8_t *password,size_t pn,uint8_t out[512],size_t *written){
    if(!written)return false;
    *written=0;
    if(!ssid||!sn||sn>32||(!password&&pn)||pn>64||!out)return false;
    memset(out,0,512);memcpy(out,"CRC1",4);put(out+4,1,2);
    out[8]=3;out[9]=1;out[10]=255; /* DHCP STA; synthetic MQTT, never connected. */
    out[12]=1;put(out+14,1883,2);put(out+16,60,4);
    static const char broker[]="192.0.2.1",client[]="tr4-lab";
    const uint8_t *fields[]={ssid,password,NULL,NULL,(const uint8_t *)broker,(const uint8_t *)client,NULL,NULL};
    const size_t lens[]={sn,pn,0,0,sizeof(broker)-1,sizeof(client)-1,0,0};
    size_t at=28;
    for(size_t i=0;i<8;i++){out[at++]=(uint8_t)lens[i];if(lens[i]){memcpy(out+at,fields[i],lens[i]);at+=lens[i];}}
    put(out+6,at+4,2);put(out+at,t4_crc32(out,at),4);
    crab_shared_config c;
    bool ok=crab_config_decode(out,at+4,&c)&&c.wifi_complete&&c.mqtt_complete;
    volatile uint8_t *p=(volatile uint8_t *)&c;for(size_t i=0;i<sizeof(c);++i)p[i]=0;
    if(ok)*written=at+4;
    return ok;
}
