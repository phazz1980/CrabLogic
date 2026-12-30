/* INTEGRATED signed receiver lab build. Gate default zero. No CTR1 code. */
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <stdlib.h>
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>
#include "receiver.h"
#include "provider.h"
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
static volatile unsigned receiver_enable=0;
static EventGroupHandle_t wifi_events;
static const char *TAG="transient4-receiver";
static void wifi_event(void *arg, esp_event_base_t base, int32_t id, void *data) {
    (void)arg; (void)data;
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_START) esp_wifi_connect();
    if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) xEventGroupSetBits(wifi_events, 1);
}
static uint32_t ipv4_value(const uint8_t o[4]) {
    return htonl(((uint32_t)o[0]<<24)|((uint32_t)o[1]<<16)|((uint32_t)o[2]<<8)|o[3]);
}
__attribute__((noinline)) static bool apply_saved_ipv4(esp_netif_t *netif, const crab_shared_config *c) {
    if (c->prefix == 255) return true; /* default STA = DHCP */
    if (c->prefix > 32) return false;
    esp_err_t stopped = esp_netif_dhcpc_stop(netif);
    if (stopped != ESP_OK && stopped != ESP_ERR_ESP_NETIF_DHCP_ALREADY_STOPPED) return false;
    esp_netif_ip_info_t ip = {0};
    ip.ip.addr = ipv4_value(c->ip);
    ip.gw.addr = ipv4_value(c->gateway);
    ip.netmask.addr = htonl(c->prefix == 0 ? 0u : (UINT32_MAX << (32-c->prefix)));
    return esp_netif_set_ip_info(netif, &ip)==ESP_OK;
}
static bool connect_wifi(const crab_shared_config *c) {
    if (esp_netif_init() != ESP_OK || esp_event_loop_create_default() != ESP_OK) return false;
    wifi_events = xEventGroupCreate();
    esp_netif_t *sta=esp_netif_create_default_wifi_sta();
    if (!wifi_events || !sta || !apply_saved_ipv4(sta,c)) return false;
    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    wifi_config_t cfg = {0};
    memcpy(cfg.sta.ssid, c->ssid, strnlen(c->ssid, sizeof(cfg.sta.ssid)));
    memcpy(cfg.sta.password, c->password, strnlen(c->password, sizeof(cfg.sta.password)));
    cfg.sta.threshold.authmode=c->password[0] ? WIFI_AUTH_WPA2_PSK : WIFI_AUTH_OPEN;
    return esp_wifi_init(&init) == ESP_OK &&
        esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, wifi_event, NULL) == ESP_OK &&
        esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, wifi_event, NULL) == ESP_OK &&
        esp_wifi_set_storage(WIFI_STORAGE_RAM) == ESP_OK &&
        esp_wifi_set_mode(WIFI_MODE_STA) == ESP_OK &&
        esp_wifi_set_config(WIFI_IF_STA, &cfg) == ESP_OK &&
        esp_wifi_start() == ESP_OK &&
        (xEventGroupWaitBits(wifi_events, 1, false, true, pdMS_TO_TICKS(30000)) & 1);
}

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
    f->written+=(uint32_t)n;return true;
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

static int open_tcp(const char address[16],uint16_t port){
    struct sockaddr_in peer={.sin_family=AF_INET,.sin_port=htons(port)};
    if(!port||!memchr(address,0,16)||inet_pton(AF_INET,address,&peer.sin_addr)!=1)return -1;
    int fd=socket(AF_INET,SOCK_STREAM,IPPROTO_TCP);
    if(fd<0)return -1;
    if(fd>=FD_SETSIZE)goto fail;
    int flags=fcntl(fd,F_GETFL,0);
    if(flags<0||fcntl(fd,F_SETFL,flags|O_NONBLOCK)<0)goto fail;
    int connected=connect(fd,(const struct sockaddr*)&peer,sizeof(peer));
    if(connected<0){
        if(errno!=EINPROGRESS)goto fail;
        fd_set wfds;FD_ZERO(&wfds);FD_SET(fd,&wfds);
        struct timeval wait={.tv_sec=10};
        if(select(fd+1,NULL,&wfds,NULL,&wait)!=1||!FD_ISSET(fd,&wfds))goto fail;
        int error=0;socklen_t len=sizeof(error);
        if(getsockopt(fd,SOL_SOCKET,SO_ERROR,&error,&len)||error)goto fail;
    }
    if(fcntl(fd,F_SETFL,flags)<0)goto fail;
    struct timeval timeout={.tv_sec=10};
    if(setsockopt(fd,SOL_SOCKET,SO_RCVTIMEO,&timeout,sizeof(timeout))||
       setsockopt(fd,SOL_SOCKET,SO_SNDTIMEO,&timeout,sizeof(timeout)))goto fail;
    return fd;
fail:
    close(fd);return -1;
}
typedef struct {int fd;int64_t deadline;} socket_ctx;
static bool expired(void *raw){return esp_timer_get_time()>=((socket_ctx*)raw)->deadline;}
static int read_socket(void *raw,uint8_t *out,size_t cap){
    socket_ctx *s=raw;
    if(expired(s)||cap>TR4_MANIFEST_MAX)return -1;
    return recv(s->fd,out,cap,0);
}
static const tr4_rx_io io={read_socket,expired};
static void receiver_task(void *arg){
    (void)arg;
    const tr4_device_provider *p=tr4_device_trusted_provider();
    int fd=-1;
    bool tried_wifi=false;
    if(!p||!p->endpoint||!p->load||!p->authorize_write||!p->record_staged||!p->permit_trial||!p->confirm_trial||
       !inactive_main(1))goto done;
    // Check an independently trusted eligible journal before even opening
    // a network connection. tr4_receive reads it again and compares frame tx.
    tr4_rx_snapshot *local=calloc(1,sizeof(*local));
    if(!local)goto done;
    const uint8_t zero_id[16]={0};
    bool eligible=p->load(p->ctx,local)&&local->tx.generation&&memcmp(local->tx.id,zero_id,16)&&
       local->tx.revision<=UINT32_MAX-(local->phase==TR4_RECOVERY_READY?3u:2u)&&
       (local->phase==TR4_RECOVERY_READY||local->phase==TR4_MAIN_WRITING)&&
       local->policy.base_valid&&local->policy.authenticated&&local->policy.core_right&&local->policy.components_right;
    free(local);
    if(!eligible)goto done;
    char address[16]={0};uint16_t port=0;
    if(!p->endpoint(p->ctx,address,&port))goto done;
    crab_shared_config cfg={0};
    if(!crab_config_load(&cfg)||!cfg.wifi_complete||!(cfg.wifi_mode&1)||!cfg.ssid[0])goto done;
    tried_wifi=true;
    if(!connect_wifi(&cfg))goto done;
    fd=open_tcp(address,port);
    if(fd<0)goto done;
    socket_ctx socket={fd,esp_timer_get_time()+300000000LL};
    flash_ctx flash={.provider=p};
    tr4_rx_result result=tr4_receive(&io,&socket,&backend,&flash);
    ESP_LOGI(TAG,"disabled fixture result %d",(int)result);
    // No automatic reboot here, no live use until actual device contract.
done:
    if(fd>=0)close(fd);
    if(tried_wifi){esp_wifi_disconnect();esp_wifi_stop();}
    vTaskDelete(NULL);
}
void app_main(void){
    ESP_LOGW(TAG,"disabled integrated signed receiver; no trusted provider");
    if(receiver_enable==0x54523452u){
        xTaskCreate(receiver_task,"tr4-rx",16384,NULL,4,NULL);
    }
}
