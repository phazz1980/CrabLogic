/* Disposable old main A: no production runtime, outputs inhibited. */
#include "stage1.h"
#include <stdio.h>
#include <stdlib.h>
#include "esp_system.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "lab.h"
#include "wifi.h"
static void stage1_task(void *arg){
 (void)arg;bool attempted=false,ok=false;
 tr4_lab *l=calloc(1,sizeof(*l));crab_shared_config cfg={0};
 if(!l||!tr4_lab_seed(l)||!tr4_lab_old_boot(l)||
    !crab_config_load(&cfg)||!cfg.wifi_complete||!(cfg.wifi_mode&1)||!cfg.ssid[0])goto done;
 attempted=true;
 if(!tr4_lab_connect_wifi(&cfg))goto done;
 l->radio=l->network=true;
 ok=tr4_lab_stage1(l);
done:
 if(l){l->radio=l->network=false;tr4_lab_close(l);free(l);}
 if(attempted){esp_wifi_disconnect();esp_wifi_stop();}
 volatile uint8_t *secret=(volatile uint8_t *)&cfg;for(size_t i=0;i<sizeof(cfg);i++)secret[i]=0;
 printf("T4LAB_MAIN_A STAGE1_SELECTED=%d SAFE_MODE=1\n",ok?1:0);fflush(stdout);
 if(ok)esp_restart();
 vTaskDelete(NULL);
}
bool tr4_bench_start_stage1(void){
 return xTaskCreate(stage1_task,"tr4-stage1",16384,NULL,4,NULL)==pdPASS;
}
