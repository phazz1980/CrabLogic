#include "esp_authority.h"
#include "esp_partition.h"
#include "esp_flash.h"
#include "esp_ota_ops.h"
#include "nvs.h"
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
static bool protected_anchor(void *v,uint8_t out[56]){
 const tr4_protected_reader *p=v;return p->protected_anchor(p->ctx,out);
}
static bool mirror_anchor(void *v,uint8_t out[56]){
 (void)v;nvs_handle_t h;size_t n=56;
 if(!part(7)||nvs_open_from_partition("ota_anchor","t4anchor",NVS_READONLY,&h)!=ESP_OK)return false;
 esp_err_t rc=nvs_get_blob(h,"anchor",out,&n);nvs_close(h);
 return rc==ESP_OK&&n==56;
}
static bool sector(void *v,uint8_t slot,size_t offset,uint8_t *out,size_t n){
 (void)v;
 if((slot!=1&&slot!=2)||offset%256||n!=256||offset>4096-n)return false;
 const esp_partition_t *p=part(slot==1?5:6);
 return p&&esp_partition_read(p,offset,out,n)==ESP_OK;
}
static bool authorize_local(void *v,const tr4_journal *j,const tr4_operation *o){
 const tr4_protected_reader *p=v;
 return confirmed_recovery()&&p->authorize_local(p->ctx,j,o);
}
bool tr4_esp_read_authorized(const tr4_protected_reader *p,const tr4_operation *op,uint8_t scratch[4096],tr4_journal *out){
 if(!out)return false;
 memset(out,0,sizeof(*out));
 if(!p||!p->protected_anchor||!p->authorize_local||!op||
 !(op->phase==TR4_J_RECOVERY_READY||op->phase==TR4_J_MAIN_WRITING||op->phase==TR4_J_MAIN_STAGED||op->phase==TR4_J_MAIN_TRIAL)||
 !geometry_ok()||!confirmed_recovery())return false;
 static const tr4_authority_io io={protected_anchor,mirror_anchor,sector,authorize_local};
 // All callbacks under provider's exclusive lock. Pointer is not authority:
 // trusted caller must hold a fresh, independently authenticated operation.
 return tr4_read_authorized(&io,(void *)p,op,scratch,out);
}
const tr4_protected_reader *tr4_esp_protected_reader(void){return NULL;}
