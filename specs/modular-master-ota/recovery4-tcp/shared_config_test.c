/* Host test: read synthetic fixture generated against Rust codec. */
#include "shared_config.h"
#include <stdio.h>
#include <string.h>
static void repair_crc(uint8_t *b,size_t n) {
    uint32_t crc=0xffffffff;
    for(size_t i=0;i<n-4;i++){crc^=b[i];for(int j=0;j<8;j++)crc=(crc>>1)^(0xedb88320u&(0u-(crc&1u)));}
    crc=~crc;
    for(size_t i=0;i<4;i++)b[n-4+i]=(uint8_t)(crc>>(i*8));
}
int main(int argc,char **argv) {
    if(argc!=2)return 1;
    FILE *f=fopen(argv[1],"rb");if(!f)return 2;
    uint8_t b[CRAB_CONFIG_MAX_BLOB];size_t n=fread(b,1,sizeof(b),f);fclose(f);
    crab_shared_config c;
    if(!crab_config_decode(b,n,&c)||!c.wifi_complete||!c.mqtt_complete||c.wifi_mode!=1||c.prefix!=24
       ||c.ip[3]!=2||c.gateway[3]!=1||c.mqtt_port!=1883||c.mqtt_keep_alive!=60||c.mqtt_slots!=4
       ||strcmp(c.ssid,"TEST")||strcmp(c.password,"example-only")||strcmp(c.broker,"broker.invalid")
       ||strcmp(c.client_id,"device-test")||strcmp(c.user,"test-user")||strcmp(c.mqtt_password,"placeholder"))return 3;
    for(size_t i=0;i<n;i++){
        if(crab_config_decode(b,i,&c))return 4;
        b[i]^=1;if(crab_config_decode(b,n,&c))return 5;b[i]^=1;
    }
    const size_t offsets[]={4,8,13,9,10,12,28,29,29};
    const uint8_t values[]={2,0x80,1,4,33,0,33,0xff,0};
    for(size_t i=0;i<sizeof(offsets)/sizeof(offsets[0]);i++){
        uint8_t x[CRAB_CONFIG_MAX_BLOB];memcpy(x,b,n);x[offsets[i]]=values[i];repair_crc(x,n);
        if(crab_config_decode(x,n,&c))return 6;
    }
    puts("CRC1 synthetic golden, truncation, corruption and recomputed-CRC invalid fields passed");return 0;
}
