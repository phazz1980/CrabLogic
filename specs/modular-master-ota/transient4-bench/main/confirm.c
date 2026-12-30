/* Disposable main B: complete authenticated journal confirmation and disposable reclaim. */
#include "confirm.h"
#include <stdio.h>
#include <stdlib.h>
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "lab.h"
#include "wifi.h"
static uint64_t confirmed_boot;
static void confirm_task(void *arg){
 (void)arg;bool attempted=false,confirmed=false,ok=false;
 tr4_lab *l=calloc(1,sizeof(*l));crab_shared_config cfg={0};
 if(!l||!tr4_lab_seed(l)||!tr4_lab_main_boot(l,confirmed_boot)||
    !crab_config_load(&cfg)||!cfg.wifi_complete||!(cfg.wifi_mode&1)||!cfg.ssid[0])goto done;
 attempted=true;
 if(!tr4_lab_connect_wifi(&cfg))goto done;
 l->radio=l->network=true;
 confirmed=tr4_lab_confirm_main(l);
 ok=confirmed&&tr4_lab_reclaim(l);
done:
 if(l){l->radio=l->network=false;tr4_lab_close(l);free(l);}
 if(attempted){esp_wifi_disconnect();esp_wifi_stop();}
 volatile uint8_t *secret=(volatile uint8_t *)&cfg;for(size_t i=0;i<sizeof(cfg);i++)secret[i]=0;
 printf("T4LAB_MAIN_B AUTHORITY_CONFIRM=%d RECLAIM_COMPLETE=%d SAFE_MODE=1\n",confirmed?1:0,ok?1:0);fflush(stdout);
 vTaskDelete(NULL);
}
bool tr4_bench_start_confirm(uint64_t boot){
 if(!boot||confirmed_boot)return false;
 confirmed_boot=boot;
 return xTaskCreate(confirm_task,"tr4-confirm",16384,NULL,4,NULL)==pdPASS;
}
