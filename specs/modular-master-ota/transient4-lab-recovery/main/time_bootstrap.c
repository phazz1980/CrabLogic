// USB-only authenticated clock bootstrap for the production recovery.
// The signed proof lives in the dedicated OTA NVS, so it is independent of
// linker placement in the three different application images.
#include "time_bootstrap.h"
#include "time_proof_policy.h"
#include "manifest.h"
#include "esp_system.h"
#include "esp_random.h"
#include "esp_timer.h"
#include "bootloader_random.h"
#include "driver/usb_serial_jtag.h"
#include "nvs.h"
#include "nvs_flash.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include <sys/time.h>
#include <stdio.h>
#include <string.h>

#define TIME_BYTES 144
#define TIME_MIN UINT64_C(1577836800)
#define TIME_MAX UINT64_C(4102444800)

static uint64_t seconds_le(const uint8_t *p) {
    uint64_t n=0;
    for (unsigned i=0;i<8;i++) n|=(uint64_t)p[i]<<(8*i);
    return n;
}
static bool read_pin(nvs_handle_t h,const tr4_lab *l,uint8_t pin[65],uint64_t *floor) {
    size_t n=65;
    *floor=TIME_MIN;
    esp_err_t e=nvs_get_u64(h,"time_floor",floor);
    return (e==ESP_OK||e==ESP_ERR_NVS_NOT_FOUND)&&
        *floor>=TIME_MIN&&*floor<TIME_MAX&&
        nvs_get_blob(h,"time_pub",pin,&n)==ESP_OK&&n==65&&pin[0]==4&&
        memcmp(pin,l->pins.authority,65)&&memcmp(pin,l->pins.main,65)&&
        memcmp(pin,l->pins.recovery,65)&&memcmp(pin,l->device_public,65);
}
static bool verify(const tr4_lab *l,const uint8_t proof[TIME_BYTES],const uint8_t challenge[32],
                   uint64_t floor,const uint8_t pin[65]) {
    uint8_t digest[32],nonzero=0;
    for(unsigned i=0;i<32;i++)nonzero|=challenge[i];
    uint64_t t=seconds_le(proof+72);
    return nonzero&&memcmp(proof,"CRBTIM1\0",8)==0&&
        memcmp(proof+8,l->pins.board_hash,32)==0&&memcmp(proof+40,challenge,32)==0&&
        tr4_time_statement_range(t,floor)&&
        tr4_sha256(proof,80,digest)&&tr4_verify_p256(pin,digest,proof+80);
}
// Read-only USB diagnostics explain why time recovery is needed without
// exposing keys/proofs. Never authorize a network connection on this status.
static const char *time_status="not-checked";
bool tr4_time_ready(const tr4_lab *l) {
    if(esp_reset_reason()!=ESP_RST_SW){time_status="reset-not-software";return false;}
    nvs_handle_t h;
    if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READONLY,&h)!=ESP_OK){time_status="nvs-unavailable";return false;}
    uint8_t pin[65],proof[TIME_BYTES];uint64_t floor=0;size_t n=sizeof proof;
    bool ok=read_pin(h,l,pin,&floor)&&nvs_get_blob(h,"time_proof",proof,&n)==ESP_OK&&
        n==sizeof proof&&verify(l,proof,proof+40,floor,pin);
    nvs_close(h);
    if(!ok){time_status="stored-proof-invalid";return false;}
    struct timeval tv={0};
    if(gettimeofday(&tv,NULL)!=0||tv.tv_sec<=0){time_status="wall-unavailable";return false;}
    uint64_t now=(uint64_t)tv.tv_sec;
    if(now<seconds_le(proof+72)){time_status="wall-before-proof";return false;}
    if(now<l->handoff.clock_floor){time_status="wall-before-handoff";return false;}
    if(!tr4_time_wall_range(now,seconds_le(proof+72),l->handoff.clock_floor)){time_status="wall-out-of-range";return false;}
    time_status="trusted";return true;
}
static void reply(const char *s) {
    usb_serial_jtag_write_bytes(s,strlen(s),pdMS_TO_TICKS(1000));
}
static void hex(const uint8_t *in,size_t n,char *out) {
    static const char digits[]="0123456789abcdef";
    for(size_t i=0;i<n;i++){out[2*i]=digits[in[i]>>4];out[2*i+1]=digits[in[i]&15];}
    out[2*n]=0;
}
static int nibble(char c) {
    if(c>='0'&&c<='9')return c-'0';
    if(c>='a'&&c<='f')return c-'a'+10;
    return -1;
}
bool tr4_time_bootstrap(const tr4_lab *l) {
    nvs_handle_t h;uint8_t pin[65],seed[32],challenge[32]={0};uint64_t floor=0,counter=0;
    if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READWRITE,&h)!=ESP_OK)return false;
    if(!read_pin(h,l,pin,&floor)){nvs_close(h);return false;}
    if(floor<l->handoff.clock_floor)floor=l->handoff.clock_floor;
    // Early boot only, before RF or ADC initialization.
    bootloader_random_enable();esp_fill_random(seed,sizeof seed);bootloader_random_disable();
    usb_serial_jtag_driver_config_t cfg={.tx_buffer_size=512,.rx_buffer_size=512};
    if(usb_serial_jtag_driver_install(&cfg)!=ESP_OK){nvs_close(h);return false;}
    char line[320];size_t used=0;bool discard=false;int64_t started=0;
    for(;;) {
        uint8_t c;
        if(usb_serial_jtag_read_bytes(&c,1,pdMS_TO_TICKS(100))!=1)continue;
        if(c!='\n'){
            if(!discard&&used<sizeof(line)-1)line[used++]=(char)c;
            else {used=0;discard=true;}
            continue;
        }
        if(used&&line[used-1]=='\r')used--;
        line[used]=0;
        if(!discard&&!strcmp(line,"ota-time-status")){
            char out[80];snprintf(out,sizeof out,"ota-time-status %s\n",time_status);reply(out);
        }else if(!discard&&!strcmp(line,"ota-time-challenge")){
            uint8_t material[40];memcpy(material,seed,32);
            counter++;for(unsigned i=0;i<8;i++)material[32+i]=(uint8_t)(counter>>(8*i));
            if(counter&&tr4_sha256(material,sizeof material,challenge)){
                char board[65],nonce[65],out[144];hex(l->pins.board_hash,32,board);hex(challenge,32,nonce);
                started=esp_timer_get_time();
                snprintf(out,sizeof out,"ota-time %s %s\n",board,nonce);reply(out);
            }else{started=0;reply("err ota time unavailable\n");}
        }else if(!discard&&!strncmp(line,"ota-time-proof ",15)){
            uint8_t proof[TIME_BYTES],nonce[32];memcpy(nonce,challenge,32);
            memset(challenge,0,sizeof challenge);
            int64_t elapsed=esp_timer_get_time()-started;started=0;
            bool ok=used==15+TIME_BYTES*2&&elapsed>=0&&elapsed<=5000000;
            for(size_t i=0;ok&&i<TIME_BYTES;i++){
                int a=nibble(line[15+2*i]),b=nibble(line[16+2*i]);
                if(a<0||b<0)ok=false;else proof[i]=(uint8_t)(a*16+b);
            }
            ok=ok&&verify(l,proof,nonce,floor,pin);
            if(ok){
                uint64_t seconds=seconds_le(proof+72);
                ok=nvs_set_u64(h,"time_floor",seconds)==ESP_OK&&
                    nvs_set_blob(h,"time_proof",proof,sizeof proof)==ESP_OK&&nvs_commit(h)==ESP_OK;
                struct timeval tv={.tv_sec=(time_t)seconds,.tv_usec=0};
                ok=ok&&settimeofday(&tv,NULL)==0;
            }
            if(ok){
                // The freshly signed proof authorizes this boot's clock.
                // Do not reboot a PENDING_VERIFY recovery image: bootloader
                // rollback would select A before recovery health is confirmed.
                struct timeval tv={0};
                ok=gettimeofday(&tv,NULL)==0&&tv.tv_sec>0&&
                    tr4_time_wall_range((uint64_t)tv.tv_sec,seconds_le(proof+72),l->handoff.clock_floor);
                if(ok){
                    reply("ok\n");vTaskDelay(pdMS_TO_TICKS(150));
                    nvs_close(h);usb_serial_jtag_driver_uninstall();
                    memset(seed,0,sizeof seed);memset(proof,0,sizeof proof);
                    return true;
                }
            }
            reply("err ota time denied\n");
        }
        used=0;discard=false;
    }
}

#if TR4_MQTT_TRANSPORT && TR4_PRODUCTION_RECOVERY
#include "proxy_esp.h"
bool tr4_time_mqtt(const tr4_lab*l,const crab_shared_config*c,const uint8_t session[16]){
 if(!l||!c||!c->mqtt_complete||!c->mqtt_port||!c->broker[0]||!l->radio||!l->network)return false;
 nvs_handle_t h;uint8_t pin[65],proof[144],nonce[32];uint64_t floor=0,elapsed=0;
 if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READWRITE,&h)!=ESP_OK)return false;
 bool ok=read_pin(h,l,pin,&floor);if(floor<l->handoff.clock_floor)floor=l->handoff.clock_floor;
 if(ok){
  crmt_proxy_config cfg={.broker=c->broker,.user=c->user,.password=c->mqtt_password,.board=l->board,.port=c->mqtt_port,.keepalive=(uint16_t)(c->mqtt_keep_alive>600?600:c->mqtt_keep_alive<5?5:c->mqtt_keep_alive),.purpose=1};
  memcpy(cfg.session,session,16);esp_fill_random(nonce,sizeof nonce);
  ok=crmt_time_request(&cfg,l->pins.board_hash,nonce,proof,&elapsed)&&elapsed<=5000&&verify(l,proof,nonce,floor,pin);
 }
 if(ok){
  uint64_t seconds=seconds_le(proof+72);struct timeval tv={.tv_sec=(time_t)seconds,.tv_usec=0};
  ok=nvs_set_u64(h,"time_floor",seconds)==ESP_OK&&nvs_set_blob(h,"time_proof",proof,sizeof proof)==ESP_OK&&nvs_commit(h)==ESP_OK&&settimeofday(&tv,NULL)==0;
  if(ok){struct timeval actual={0};ok=gettimeofday(&actual,NULL)==0&&actual.tv_sec>0&&tr4_time_wall_range((uint64_t)actual.tv_sec,seconds,l->handoff.clock_floor);}
 }
 nvs_close(h);memset(proof,0,sizeof proof);return ok;
}
#endif
