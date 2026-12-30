/* LAB-ONLY explicitly provisioned transient recovery. No fallback credentials. */
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <stdlib.h>
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>
#include "receiver.h"
#include "provider.h"
#include "lab.h"
#include "esp_system.h"
#include "shared_config.h"
#include "esp_wifi.h"
#include "esp_netif.h"
#include "esp_event.h"
#include "lwip/sockets.h"
#include "lwip/inet.h"
#include "esp_ota_ops.h"
#include "esp_partition.h"
#include "esp_flash.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/event_groups.h"
#include "wifi.h"
#if TR4_PRODUCTION_RECOVERY
#include "time_bootstrap.h"
#endif
static const char *TAG="transient4-lab";
typedef struct { const char *name; uint8_t type, subtype; uint32_t offset,size; } layout_row;
static const layout_row expected[]={
    {"nvs",1,2,0x9000,0x6000},{"phy_init",1,1,0xf000,0x1000},
    {"ota_0",0,16,0x10000,0x260000},{"ota_1",0,17,0x270000,0xc0000},
    {"otadata",1,0,0x330000,0x2000},{"ota_jrn_a",0x42,1,0x332000,0x1000},
    {"ota_jrn_b",0x42,2,0x333000,0x1000},{"ota_anchor",1,2,0x334000,0x6000},
    {"crabmod",0x40,0,0x33a000,0xa5000},{"zb_storage",1,0x81,0x3df000,0x10000},
    {"zb_fct",1,0x81,0x3ef000,0x1000},{"coredump",1,3,0x3f0000,0x10000}
};
__attribute__((noinline)) static bool layout_ok(void) {
    uint32_t flash=0,physical=0;
    if (esp_flash_get_size(NULL,&flash)!=ESP_OK || esp_flash_get_physical_size(NULL,&physical)!=ESP_OK ||
        flash!=0x400000 || physical!=0x400000) return false;
    for(size_t i=0;i<sizeof(expected)/sizeof(expected[0]);i++){
        const layout_row *r=&expected[i];
        const esp_partition_t *p=esp_partition_find_first(r->type,r->subtype,r->name);
        if(!p||p->address!=r->offset||p->size!=r->size||p->readonly||p->encrypted) return false;
    }
    size_t count=0;
    esp_partition_iterator_t it=esp_partition_find(ESP_PARTITION_TYPE_ANY,ESP_PARTITION_SUBTYPE_ANY,NULL);
    while(it){count++;it=esp_partition_next(it);}
    return count==sizeof(expected)/sizeof(expected[0]);
}
static const esp_partition_t *inactive_main(uint32_t image_size) {
    if(!layout_ok())return NULL;
    const esp_partition_t *running=esp_ota_get_running_partition();
    const esp_partition_t *main=esp_partition_find_first(ESP_PARTITION_TYPE_APP,ESP_PARTITION_SUBTYPE_APP_OTA_0,"ota_0");
    const esp_partition_t *recovery=esp_partition_find_first(ESP_PARTITION_TYPE_APP,ESP_PARTITION_SUBTYPE_APP_OTA_1,"ota_1");
    esp_ota_img_states_t state=ESP_OTA_IMG_UNDEFINED;
    if(!main||!recovery||running!=recovery||running!=esp_ota_get_boot_partition()||
        esp_ota_get_state_partition(running,&state)!=ESP_OK||state!=ESP_OTA_IMG_VALID||
        esp_ota_get_next_update_partition(running)!=main||!image_size||image_size>main->size) return NULL;
    return main;
}

typedef struct {
    const tr4_device_provider *provider;
    const esp_partition_t *main;
    esp_ota_handle_t ota;
    uint32_t expected,written,read_offset;
    bool active,verified,staged,trial,authorized;
} flash_ctx;
static bool load(void *raw,tr4_rx_snapshot *s){
    flash_ctx *f=raw;
    return inactive_main(1)!=NULL&&f->provider->load(f->provider->ctx,s);
}
static bool authorize_write(void *raw,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *confirmed){
    flash_ctx *f=raw;
    uint32_t size=plan->main_manifest.core.size;
    if(size%16||!inactive_main(size)||!f->provider->authorize_write(f->provider->ctx,tx,plan,confirmed))return false;
    f->authorized=true;return true;
}
static bool begin(void *raw,uint32_t size){
    flash_ctx *f=raw;
    if(!f->authorized||f->active||f->verified||!size||size%16)return false;
    f->main=inactive_main(size);
    if(!f->main)return false;
    f->expected=size;f->written=0;f->read_offset=0;f->ota=0;
    esp_err_t err=esp_ota_begin(f->main,size,&f->ota);
    if(err!=ESP_OK){if(f->ota)esp_ota_abort(f->ota);f->ota=0;return false;}
    f->active=true;return true;
}
static bool write_image(void *raw,uint32_t off,const uint8_t *b,size_t n){
    flash_ctx *f=raw;
    if(!f->active||off!=f->written||off>f->expected||!n||n>TR4_RX_CHUNK||n>f->expected-off||n%16)return false;
    if(esp_ota_write(f->ota,b,n)!=ESP_OK)return false;
    f->written+=(uint32_t)n;
    if(f->written==16384&&!tr4_lab_fault_reset(8))return false;
    return true;
}
static bool finish(void *raw){
    flash_ctx *f=raw;
    if(!f->active||f->written!=f->expected)return false;
    f->active=false; /* SDK frees handle even if image validation fails */
    f->verified=esp_ota_end(f->ota)==ESP_OK;f->ota=0;return f->verified;
}
static bool readback(void *raw,uint32_t off,uint8_t *b,size_t n){
    flash_ctx *f=raw;
    if(!f->verified||off!=f->read_offset||off>f->expected||!n||n>TR4_RX_CHUNK||n>f->expected-off)return false;
    if(esp_partition_read(f->main,off,b,n)!=ESP_OK)return false;
    f->read_offset+=(uint32_t)n;return true;
}
static void abort_write(void *raw){
    flash_ctx *f=raw;
    if(f->active)esp_ota_abort(f->ota);
    f->active=false;f->ota=0;
    // Leave boot selection and trusted journal alone. Ambiguous SDK selection
    // errors must be resolved by re-reading hardware before any later retry.
}
static bool record_staged(void *raw,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *confirmed){
    flash_ctx *f=raw;
    if(!f->verified||f->read_offset!=f->expected||inactive_main(f->expected)!=f->main)return false;
    f->staged=f->provider->record_staged(f->provider->ctx,tx,plan,confirmed);return f->staged;
}
static bool permit_trial(void *raw,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *confirmed){
    flash_ctx *f=raw;
    if(!f->staged||inactive_main(f->expected)!=f->main)return false;
    f->trial=f->provider->permit_trial(f->provider->ctx,tx,plan,confirmed);return f->trial;
}
static bool select_main(void *raw,const tr4_transaction *tx,const tr4_plan *plan){
    flash_ctx *f=raw;
    if(!f->authorized||!f->verified||!f->staged||!f->trial||
       f->read_offset!=f->expected||inactive_main(f->expected)!=f->main||
       !f->provider->confirm_trial(f->provider->ctx,tx,plan))return false;
    return esp_ota_set_boot_partition(f->main)==ESP_OK;
}
static const tr4_rx_backend backend={load,authorize_write,begin,write_image,finish,readback,abort_write,record_staged,permit_trial,select_main};


typedef struct {int fd;int64_t deadline;
#if TR4_MTLS_RECOVERY
 tr4_control_stream *tls;
#endif
} socket_ctx;
static bool expired(void *raw){return esp_timer_get_time()>=((socket_ctx*)raw)->deadline;}
static int read_socket(void *raw,uint8_t *out,size_t cap){
 socket_ctx *s=raw;if(expired(s)||cap>TR4_MANIFEST_MAX)return -1;
#if TR4_MTLS_RECOVERY
 return s->tls?s->tls->read(s->tls->ctx,out,cap):-1;
#else
 return recv(s->fd,out,cap,0);
#endif
}
static const tr4_rx_io io={read_socket,expired};
static void receiver_task(void *arg){
 (void)arg;tr4_lab *lab=calloc(1,sizeof(*lab));int fd=-1;bool wifi=false,reboot=false;
 crab_shared_config cfg={0};tr4_device_provider p;
 if(!lab){ESP_LOGE(TAG,"lab allocation failed");goto done;}
 if(!tr4_lab_seed(lab)){ESP_LOGE(TAG,"lab provisioning rejected");goto done;}
#if TR4_PRODUCTION_RECOVERY
#if TR4_MQTT_TRANSPORT
 uint8_t mqtt_session[16];int mqtt_route=tr4_lab_mqtt_session(lab,mqtt_session);if(mqtt_route<0){ESP_LOGE(TAG,"invalid pending MQTT route");goto done;}
 bool need_mqtt_time=mqtt_route>0&&!tr4_time_ready(lab);
 if(!mqtt_route&&!tr4_time_ready(lab)&&!tr4_time_bootstrap(lab)){ESP_LOGE(TAG,"trusted time bootstrap failed");goto done;}
#else
 if(!tr4_time_ready(lab)&&!tr4_time_bootstrap(lab)){ESP_LOGE(TAG,"trusted time bootstrap failed");goto done;}
#endif
#endif
 if(!crab_config_load(&cfg)||!cfg.wifi_complete||!(cfg.wifi_mode&1)||!cfg.ssid[0]){
  ESP_LOGE(TAG,"lab saved STA config missing/invalid");goto done;
 }
 if(!tr4_lab_boot(lab)||!tr4_lab_provider_init(lab,&p)){ESP_LOGE(TAG,"lab boot preflight rejected");goto done;}
 // No network before exact board/layout/image/config/journal candidate.
 wifi=true;
 if(!tr4_lab_connect_wifi(&cfg)){ESP_LOGE(TAG,"lab Wi-Fi failed");goto done;}
 lab->radio=lab->network=true;
#if TR4_MQTT_TRANSPORT && TR4_PRODUCTION_RECOVERY
 // Only the verified pending transaction can retry cold timestamp bootstrap.
 // No periodic requests from a normal project or an unverified route.
 if(need_mqtt_time){
  bool trusted=false;
  for(unsigned attempt=0;attempt<6;attempt++){
   if(tr4_time_mqtt(lab,&cfg,mqtt_session)){trusted=true;break;}
   if(attempt<5)vTaskDelay(pdMS_TO_TICKS(5000));
  }
  if(!trusted){ESP_LOGE(TAG,"signed MQTT time bootstrap failed");goto done;}
 }
#endif
 if(!tr4_lab_reconcile(lab)||!tr4_lab_recovery_ready(lab)){ESP_LOGE(TAG,"lab authoritative journal reconciliation/RecoveryReady denied");goto done;}
 int resume=tr4_lab_resume(lab);
 if(resume<0){ESP_LOGE(TAG,"lab resume denied");goto done;}
 if(resume>0){reboot=true;goto done;}
 int64_t transfer_budget=INT64_C(300000000);
#if TR4_MQTT_TRANSPORT && TR4_PRODUCTION_RECOVERY
 // WAN latency is higher than LAN; no change to grant expiration or
 // bounded per-frame idle time. Progress is still driven by host transfer.
 if(mqtt_route>0)transfer_budget=INT64_C(600000000);
#endif
 socket_ctx socket={.fd=-1,.deadline=esp_timer_get_time()+transfer_budget};flash_ctx flash={.provider=&p};
#if TR4_MTLS_RECOVERY
 if(!tr4_lab_open_tls_transfer(lab,&socket.tls)){ESP_LOGE(TAG,"lab TLS transfer handshake denied");goto done;}
#else
 fd=tr4_lab_open_transfer(lab);if(fd<0){ESP_LOGE(TAG,"lab transfer handshake denied");goto done;}socket.fd=fd;
#endif
 tr4_rx_result result=tr4_receive(&io,&socket,&backend,&flash);
 ESP_LOGW(TAG,"lab receiver result %d",(int)result);reboot=result==TR4_RX_OK;
done:
 if(fd>=0)close(fd);
 if(lab){lab->network=false;lab->radio=false;}
 if(wifi){esp_wifi_disconnect();esp_wifi_stop();}
 volatile uint8_t *secret=(volatile uint8_t *)&cfg;for(size_t i=0;i<sizeof(cfg);i++)secret[i]=0;
 if(lab){tr4_lab_close(lab);free(lab);}
 if(reboot){ESP_LOGW(TAG,"lab main selected; rebooting");esp_restart();}
 vTaskDelete(NULL);
}
void app_main(void){
#if TR4_PRODUCTION_RECOVERY
 ESP_LOGW(TAG,"provisioned transient recovery (candidate; no normal logic)");
#else
 ESP_LOGW(TAG,"explicit provisioned LAB transient recovery; not production");
#endif
 if(xTaskCreate(receiver_task,"tr4-lab",16384,NULL,4,NULL)!=pdPASS)ESP_LOGE(TAG,"lab task creation failed");
}
