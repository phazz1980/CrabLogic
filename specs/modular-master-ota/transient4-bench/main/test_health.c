/* Synthetic-only host tests; no device/credentials. */
#include "health.h"
#include "shared_config.h"
#include "manifest.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
static void put(uint8_t *p,uint64_t x,size_t n){for(size_t i=0;i<n;++i){p[i]=(uint8_t)x;x>>=8;}}
static void crc_seed(uint8_t b[544]){put(b+540,t4_crc32(b,540),4);}
int main(void){
    uint8_t cfg[512],modified[512],sha[32];size_t n=0,m=0;crab_shared_config c;
    const uint8_t ssid[]="LAB-FIXTURE",pass[]="not-real-password";
    assert(t4_sta_cfg(ssid,sizeof(ssid)-1,pass,sizeof(pass)-1,cfg,&n));
    assert(crab_config_decode(cfg,n,&c)&&c.wifi_complete&&c.mqtt_complete&&c.wifi_mode==1&&c.prefix==255);
    assert(!strcmp(c.ssid,"LAB-FIXTURE")&&!strcmp(c.password,"not-real-password")&&!strcmp(c.broker,"192.0.2.1"));
    assert(tr4_sha256(cfg,n,sha));assert(t4_fixture_ok(T4_RETAIN_VALUE,cfg,n,sha));
    assert(!t4_fixture_ok(T4_RETAIN_VALUE+1,cfg,n,sha));
    assert(!t4_fixture_ok(T4_RETAIN_VALUE,cfg,n-1,sha));
    memcpy(modified,cfg,n);modified[n-1]^=1;assert(!t4_fixture_ok(T4_RETAIN_VALUE,modified,n,sha));
    const uint8_t another[]="other-password";
    assert(t4_sta_cfg(ssid,sizeof(ssid)-1,another,sizeof(another)-1,modified,&m));
    assert(crab_config_decode(modified,m,&c));assert(!t4_fixture_ok(T4_RETAIN_VALUE,modified,m,sha));
    memcpy(modified,cfg,n);modified[8]&=0xfdu;put(modified+n-4,t4_crc32(modified,n-4),4);
    assert(!t4_fixture_ok(T4_RETAIN_VALUE,modified,n,sha));
    assert(!t4_sta_cfg(ssid,33,pass,sizeof(pass)-1,modified,&m));
    assert(!t4_sta_cfg((const uint8_t *)"a\0b",3,pass,sizeof(pass)-1,modified,&m));
    assert(!t4_sta_cfg(ssid,sizeof(ssid)-1,pass,65,modified,&m));
    /* Seed fixture carries metadata only, never actual keys. */
    uint8_t seed[544]={0},old[544];t4_seed_info s;
    memcpy(seed,"TR4LABS1",8);memcpy(seed+8,"c6-001122334455",15);memcpy(seed+73,"0.0.1",5);
    memset(seed+138,1,32);put(seed+170,1,8);put(seed+178,1,4);
    put(seed+460,4096,4);memset(seed+464,2,32);put(seed+496,8192,4);memset(seed+500,3,32);
    put(seed+532,42,8);crc_seed(seed);memcpy(old,seed,sizeof(seed));
    assert(t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));assert(s.main_bytes==8192&&s.boot_floor==42&&s.main_sha[0]==3);
    assert(!t4_read_seed(seed,sizeof(seed),"c6-112233445566",&s));
    assert(!t4_read_seed(seed,sizeof(seed)-1,"c6-001122334455",&s));
    seed[540]^=1;assert(!t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));
    memcpy(seed,old,sizeof(seed));seed[73]='1';crc_seed(seed);assert(!t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));
    memcpy(seed,old,sizeof(seed));put(seed+496,0,4);crc_seed(seed);assert(!t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));
    memcpy(seed,old,sizeof(seed));put(seed+496,0x270000,4);crc_seed(seed);assert(!t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));
    memcpy(seed,old,sizeof(seed));put(seed+496,8193,4);crc_seed(seed);assert(!t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));
    memcpy(seed,old,sizeof(seed));memset(seed+500,0,32);crc_seed(seed);assert(!t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));
    memcpy(seed,old,sizeof(seed));put(seed+532,UINT64_MAX,8);crc_seed(seed);assert(!t4_read_seed(seed,sizeof(seed),"c6-001122334455",&s));
    puts("T4LAB fixture and seed checks PASS (synthetic host C)");
    return 0;
}
