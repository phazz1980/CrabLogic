#include "esp_handshake.h"
#include "esp_partition.h"
#include "esp_flash.h"
#include "esp_ota_ops.h"
#include "nvs.h"
#include "shared_config.h"
#include <string.h>
typedef struct {const char *name;uint8_t type,subtype;uint32_t address,size;} geometry;
static const geometry rows[]={
 {"nvs",1,2,0x9000,0x6000},{"phy_init",1,1,0xf000,0x1000},
 {"ota_0",0,16,0x10000,0x260000},{"ota_1",0,17,0x270000,0xc0000},
 {"otadata",1,0,0x330000,0x2000},{"ota_jrn_a",0x42,1,0x332000,0x1000},
 {"ota_jrn_b",0x42,2,0x333000,0x1000},{"ota_anchor",1,2,0x334000,0x6000},
 {"crabmod",0x40,0,0x33a000,0xa5000},{"zb_storage",1,0x81,0x3df000,0x10000},
 {"zb_fct",1,0x81,0x3ef000,0x1000},{"coredump",1,3,0x3f0000,0x10000}
};
static const esp_partition_t *part(size_t i){
 const geometry *r=&rows[i];const esp_partition_t *p=esp_partition_find_first(r->type,r->subtype,r->name);
 return p&&p->address==r->address&&p->size==r->size&&!p->encrypted&&!p->readonly?p:NULL;
}
static bool geometry_ok(void){
 uint32_t size=0,physical=0;
 if(esp_flash_get_size(NULL,&size)!=ESP_OK||esp_flash_get_physical_size(NULL,&physical)!=ESP_OK||
 size!=0x400000||physical!=0x400000)return false;
 for(size_t i=0;i<sizeof(rows)/sizeof(rows[0]);i++)if(!part(i))return false;
 size_t count=0;esp_partition_iterator_t it=esp_partition_find(ESP_PARTITION_TYPE_ANY,ESP_PARTITION_SUBTYPE_ANY,NULL);
 while(it){count++;it=esp_partition_next(it);}
 return count==sizeof(rows)/sizeof(rows[0]);
}
static bool confirmed_recovery(void){
 const esp_partition_t *p=part(3);esp_ota_img_states_t state=ESP_OTA_IMG_UNDEFINED;
 return p&&esp_ota_get_running_partition()==p&&esp_ota_get_boot_partition()==p&&
 esp_ota_get_state_partition(p,&state)==ESP_OK&&state==ESP_OTA_IMG_VALID;
}

static void wipe(void *ptr,size_t n){volatile uint8_t *p=ptr;while(n--)*p++=0;}
bool tr4_esp_preflight_candidate(uint8_t scratch[4096]){
 if(!scratch||!geometry_ok()||!confirmed_recovery())return false;
 // CRC/SHA against the local mirror is only a corruption/candidate check.
 // Actual authority must independently authenticate this state after connect.
 uint8_t a[56];size_t n=sizeof(a);nvs_handle_t h;
 if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READONLY,&h)!=ESP_OK)return false;
 bool ok=nvs_get_blob(h,"anchor",a,&n)==ESP_OK&&n==sizeof(a);nvs_close(h);
 tr4_anchor anchor;tr4_journal j;
 if(!ok||!tr4_decode_anchor(a,n,&anchor)||!anchor.slot)return false;
 const esp_partition_t *p=part(anchor.slot==1?5:6);
 if(!p||esp_partition_read(p,0,scratch,4096)!=ESP_OK||!tr4_decode_record(scratch,4096,&anchor,&j)||
 !(j.phase==TR4_J_RECOVERY_READY||j.phase==TR4_J_MAIN_WRITING))return false;
 if(nvs_open("crab_recovery",NVS_READONLY,&h)!=ESP_OK)return false;
 uint8_t b[CRAB_CONFIG_MAX_BLOB];n=sizeof(b);crab_shared_config config={0};
 ok=nvs_get_blob(h,"config",b,&n)==ESP_OK&&crab_config_decode(b,n,&config)&&config.wifi_complete&&
 (config.wifi_mode&1)&&config.ssid[0];
 nvs_close(h);wipe(b,sizeof(b));wipe(&config,sizeof(config));
 return ok;
}
