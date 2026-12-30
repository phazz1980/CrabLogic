#include "shared_config.h"
#include <string.h>
static uint32_t le(const uint8_t *p,size_t n) {
    uint32_t x=0; for(size_t i=0;i<n;i++) x|=(uint32_t)p[i]<<(8*i);return x;
}
static uint32_t crc32(const uint8_t *p,size_t n) {
    uint32_t crc=0xffffffff;
    for(size_t i=0;i<n;i++){crc^=p[i];for(int j=0;j<8;j++)crc=(crc>>1)^(0xedb88320u&(0u-(crc&1u)));}
    return ~crc;
}
static bool utf8(const uint8_t *s,size_t n) {
    for(size_t i=0;i<n;) {
        uint8_t c=s[i++]; size_t extra;uint32_t code,min;
        if(!c)return false;
        if(c<0x80)continue;
        if(c>=0xc2&&c<=0xdf){extra=1;code=c&31;min=0x80;}
        else if(c>=0xe0&&c<=0xef){extra=2;code=c&15;min=0x800;}
        else if(c>=0xf0&&c<=0xf4){extra=3;code=c&7;min=0x10000;}
        else return false;
        if(extra>n-i)return false;
        while(extra--){uint8_t d=s[i++];if((d&0xc0)!=0x80)return false;code=(code<<6)|(d&63);}
        if(code<min||code>0x10ffff||(code>=0xd800&&code<=0xdfff))return false;
    }
    return true;
}
bool crab_config_decode(const uint8_t *b,size_t n,crab_shared_config *out) {
    if(!out)return false;
    memset(out,0,sizeof(*out));
    if(!b||n<40||n>CRAB_CONFIG_MAX_BLOB||memcmp(b,"CRC1",4)||le(b+4,2)!=1||le(b+6,2)!=n
        ||crc32(b,n-4)!=le(b+n-4,4)||b[8]&~3u||b[13]||b[9]>3||(b[10]>32&&b[10]!=255)||b[11]>1
        ||((b[8]&2)&&(!le(b+14,2)||b[12]<1||b[12]>16)))return false;
    crab_shared_config tmp={0};
    tmp.wifi_complete=(b[8]&1)!=0;tmp.mqtt_complete=(b[8]&2)!=0;tmp.wifi_mode=b[9];
    tmp.prefix=b[10];tmp.mqtt_network=b[11];tmp.mqtt_slots=b[12];tmp.mqtt_port=(uint16_t)le(b+14,2);
    tmp.mqtt_keep_alive=le(b+16,4);memcpy(tmp.ip,b+20,4);memcpy(tmp.gateway,b+24,4);
    char *fields[]={tmp.ssid,tmp.password,tmp.ap_ssid,tmp.ap_password,tmp.broker,tmp.client_id,tmp.user,tmp.mqtt_password};
    const size_t max[]={32,64,32,64,64,64,64,64};
    size_t at=28,end=n-4;
    for(size_t i=0;i<8;i++){
        if(at>=end)return false;
        size_t len=b[at++];if(len>max[i]||len>end-at||!utf8(b+at,len))return false;
        memcpy(fields[i],b+at,len);at+=len;
    }
    if(at!=end)return false;
    *out=tmp;return true;
}
#ifdef ESP_PLATFORM
#include "nvs.h"
#include "nvs_flash.h"
bool crab_config_load(crab_shared_config *out) {
    if(!out)return false;
    memset(out,0,sizeof(*out));
    nvs_handle_t h;
#if TR4_PRODUCTION_RECOVERY
    if(nvs_flash_init_partition("ota_anchor")!=ESP_OK||nvs_open_from_partition("ota_anchor","crab_recovery",NVS_READONLY,&h)!=ESP_OK)return false;
#else
    if(nvs_flash_init()!=ESP_OK||nvs_open("crab_recovery",NVS_READONLY,&h)!=ESP_OK)return false;
#endif
    uint8_t bytes[CRAB_CONFIG_MAX_BLOB];size_t n=sizeof(bytes);
    bool ok=nvs_get_blob(h,"config",bytes,&n)==ESP_OK&&crab_config_decode(bytes,n,out);
    nvs_close(h);return ok;
}
#endif
