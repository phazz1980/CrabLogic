/* Disposable, board-pinned lab images. Never production firmware. */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <inttypes.h>
#include "esp_chip_info.h"
#include "esp_flash.h"
#include "esp_mac.h"
#include "esp_ota_ops.h"
#include "esp_partition.h"
#include "esp_flash_partitions.h"
#include "esp_image_format.h"
#include "bootloader_common.h"
#include "esp_log.h"
#include "esp_wifi.h"
#include "esp_netif.h"
#include "esp_event.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "nvs.h"
#include "nvs_flash.h"
#include "health.h"
#include "manifest.h"
#include "authority.h"
#include "hash_stream.h"
#include "shared_config.h"
#ifndef TR4_BENCH_VARIANT
#error "Explicit disposable bench A or B is required"
#endif
#ifndef TR4_EXPECTED_BOARD
#error "Explicit board ID is required"
#endif
#if TR4_BENCH_VARIANT == 1
#define MARK "T4LAB_MAIN_A"
#define VERSION "0.0.1"
#include "stage1.h"
#elif TR4_BENCH_VARIANT == 2
#define MARK "T4LAB_MAIN_B"
#define VERSION "0.0.2"
#include "confirm.h"
#else
#error "Unsupported variant"
#endif

typedef struct {const char *name;uint8_t type,subtype;uint32_t at,n;} row;
static const row rows[]={
    {"nvs",1,2,0x9000,0x6000},{"phy_init",1,1,0xf000,0x1000},
    {"ota_0",0,16,0x10000,0x260000},{"ota_1",0,17,0x270000,0xc0000},
    {"otadata",1,0,0x330000,0x2000},{"ota_jrn_a",0x42,1,0x332000,0x1000},
    {"ota_jrn_b",0x42,2,0x333000,0x1000},{"ota_anchor",1,2,0x334000,0x6000},
    {"crabmod",0x40,0,0x33a000,0xa5000},{"zb_storage",1,0x81,0x3df000,0x10000},
    {"zb_fct",1,0x81,0x3ef000,0x1000},{"coredump",1,3,0x3f0000,0x10000}
};
static const uint8_t table_sha[32]={
    0x4e,0x8b,0x03,0x92,0x66,0x0d,0xe7,0x95,0xec,0xbd,0x6a,0xdd,0x2b,0xdc,0xb8,0xa0,
    0x71,0x31,0x9d,0x60,0xb1,0x9d,0x30,0x8e,0x7d,0x7b,0x50,0xfe,0xf2,0x29,0xbf,0x7c
};
static uint8_t scratch[4096];
static void wipe(void *b,size_t n){volatile uint8_t *p=b;while(n--)*p++=0;}
static void stop(void){for(;;)vTaskDelay(pdMS_TO_TICKS(1000));}
static const esp_partition_t *part(size_t i){
    const row *r=&rows[i];const esp_partition_t *p=esp_partition_find_first(r->type,r->subtype,r->name);
    return p&&p->address==r->at&&p->size==r->n&&!p->encrypted&&!p->readonly?p:NULL;
}
/* A-only useful reason codes: do not expose credentials, NVS, or private keys. */
#if TR4_BENCH_VARIANT == 1
#define DIAG(...) do { printf(MARK " DIAG " __VA_ARGS__); printf("\n"); fflush(stdout); } while(0)
#else
#define DIAG(...) do {} while(0)
#endif
static bool board_ok(void){
    esp_chip_info_t info;esp_chip_info(&info);
    uint8_t mac[6];char board[32];uint32_t n=0,physical=0;
    if(info.model!=CHIP_ESP32C6){DIAG("BOARD_MODEL=%u",(unsigned)info.model);return false;}
    /* IEEE 802.15.4 targets return eight bytes from esp_efuse_mac_get_default;
       use the explicit factory EUI-48 type, not a mutable interface/base MAC. */
    esp_err_t mac_err=esp_read_mac(mac,ESP_MAC_EFUSE_FACTORY);
    if(mac_err!=ESP_OK){DIAG("BOARD_MAC_ERR=%d",(int)mac_err);return false;}
    int idlen=snprintf(board,sizeof(board),"c6-%02x%02x%02x%02x%02x%02x",mac[0],mac[1],mac[2],mac[3],mac[4],mac[5]);
    if(idlen!=15||strcmp(board,TR4_EXPECTED_BOARD)){DIAG("BOARD_ID_MISMATCH IDLEN=%d",idlen);return false;}
    esp_err_t size_err=esp_flash_get_size(NULL,&n),physical_err=esp_flash_get_physical_size(NULL,&physical);
    if(size_err!=ESP_OK||physical_err!=ESP_OK||n!=TR4_FLASH_BYTES||physical!=TR4_FLASH_BYTES){
        DIAG("BOARD_FLASH_SIZE CONFIG=%" PRIu32 " PHYSICAL=%" PRIu32 " ERR=%d/%d",n,physical,(int)size_err,(int)physical_err);return false;}
    DIAG("BOARD_OK CONFIG=%" PRIu32 " PHYSICAL=%" PRIu32,n,physical);
    return true;
}
static bool layout_ok(void){
    uint8_t sha[32];
    esp_err_t rd=esp_flash_read(NULL,scratch,0x8000,3072);
    if(rd!=ESP_OK){DIAG("LAYOUT_READ_ERR=%d",(int)rd);return false;}
    if(!tr4_sha256(scratch,3072,sha)){DIAG("LAYOUT_HASH_ERR");return false;}
    if(memcmp(sha,table_sha,32)){DIAG("LAYOUT_HASH_MISMATCH");return false;}
    for(size_t i=0;i<sizeof(rows)/sizeof(rows[0]);i++)if(!part(i)){
        const row *r=&rows[i];const esp_partition_t *p=esp_partition_find_first(r->type,r->subtype,r->name);
        if(p){DIAG("LAYOUT_ROW name=%s type=%u subtype=%u at=%" PRIx32 " size=%" PRIx32 " enc=%u ro=%u",r->name,(unsigned)p->type,(unsigned)p->subtype,p->address,p->size,(unsigned)p->encrypted,(unsigned)p->readonly);}
        else{DIAG("LAYOUT_ROW_MISSING name=%s type=%u subtype=%u",r->name,(unsigned)r->type,(unsigned)r->subtype);}
        return false;
    }
    size_t count=0;esp_partition_iterator_t it=esp_partition_find(ESP_PARTITION_TYPE_ANY,ESP_PARTITION_SUBTYPE_ANY,NULL);
    while(it){count++;it=esp_partition_next(it);}
    if(count!=sizeof(rows)/sizeof(rows[0])){DIAG("LAYOUT_COUNT=%u",(unsigned)count);return false;}
    DIAG("LAYOUT_OK COUNT=%u",(unsigned)count);return true;
}
/* Do not treat SDK default-slot fallback as a confirmed active otadata entry. */
static bool state_of_main(esp_ota_img_states_t *state){
    const esp_partition_t *main=part(2),*data=part(4);
    const esp_partition_t *running=esp_ota_get_running_partition(),*boot=esp_ota_get_boot_partition();
    if(!main||!data||running!=main||boot!=main){DIAG("OTA_PART main=%u data=%u run=%" PRIx32 " selected=%" PRIx32,(unsigned)(main!=NULL),(unsigned)(data!=NULL),running?running->address:0u,boot?boot->address:0u);return false;}
    esp_ota_select_entry_t otadata[2];
    esp_err_t r0=esp_partition_read(data,0,&otadata[0],sizeof(otadata[0])),r1=esp_partition_read(data,4096,&otadata[1],sizeof(otadata[1]));
    if(r0!=ESP_OK||r1!=ESP_OK){DIAG("OTA_READ_ERR=%d/%d",(int)r0,(int)r1);return false;}
    int i=bootloader_common_get_active_otadata(otadata);
    if(i<0||i>1){DIAG("OTA_ACTIVE=%d",i);return false;}
    esp_err_t se=esp_ota_get_state_partition(main,state);
    DIAG("OTA_ACTIVE=%d SEQ=%" PRIu32 " RAW_STATE=%" PRIu32 " SDK_ERR=%d SDK_STATE=%u",i,otadata[i].ota_seq,otadata[i].ota_state,(int)se,se==ESP_OK?(unsigned)*state:0u);
    if(!otadata[i].ota_seq||(otadata[i].ota_seq-1)%2!=0||se!=ESP_OK||otadata[i].ota_state!=(uint32_t)*state)return false;
    return *state==ESP_OTA_IMG_PENDING_VERIFY||*state==ESP_OTA_IMG_VALID;
}
static void fail(const char *reason,bool may_rollback){
    printf(MARK " FAIL %s SAFE_MODE=1\n",reason);fflush(stdout);
    esp_ota_img_states_t state;
    if(may_rollback&&board_ok()&&layout_ok()&&state_of_main(&state)&&state==ESP_OTA_IMG_PENDING_VERIFY&&
        esp_ota_check_rollback_is_possible()){
        printf(MARK " SDK_ROLLBACK_REQUESTED\n");fflush(stdout);
        if(esp_ota_mark_app_invalid_rollback_and_reboot()!=ESP_OK){printf(MARK " SDK_ROLLBACK_REFUSED\n");fflush(stdout);}
    }
    stop();
}
static esp_err_t read_cfg(uint8_t buf[512],size_t *len){
    nvs_handle_t h;esp_err_t err=nvs_open("crab_recovery",NVS_READONLY,&h);
    if(err!=ESP_OK)return err;
    *len=512;err=nvs_get_blob(h,"config",buf,len);nvs_close(h);return err;
}
#if TR4_BENCH_VARIANT == 1
static bool cfg_fields_ok(const uint8_t *bytes,size_t n){
    crab_shared_config cfg={0};
    bool ok=crab_config_decode(bytes,n,&cfg)&&cfg.wifi_complete&&cfg.mqtt_complete&&
        (cfg.wifi_mode&1u)&&cfg.ssid[0]&&cfg.broker[0];
    wipe(&cfg,sizeof(cfg));return ok;
}
/* Explicit absence only. WiFi driver reads its own flash config into RAM; there is
   no wifi_start, connection, MQTT or external credential disclosure. Existing CRC1
   is never replaced, even if malformed. SDK initialization itself is not a proof
   of bitwise unchanged WiFi driver NVS. Synthetic MQTT is only fixture metadata. */
static bool bootstrap_cfg(uint8_t buf[512],size_t *len){
    wifi_config_t sta={0};wifi_init_config_t init=WIFI_INIT_CONFIG_DEFAULT();
    esp_log_level_set("wifi",ESP_LOG_NONE);esp_log_level_set("phy_init",ESP_LOG_NONE);
    bool ok=false,initialized=false;
    if(esp_netif_init()==ESP_OK&&esp_event_loop_create_default()==ESP_OK&&esp_wifi_init(&init)==ESP_OK){
        initialized=true;
        if(esp_wifi_get_config(WIFI_IF_STA,&sta)==ESP_OK){
            size_t sn=strnlen((const char *)sta.sta.ssid,sizeof(sta.sta.ssid));
            size_t pn=strnlen((const char *)sta.sta.password,sizeof(sta.sta.password));
            ok=t4_sta_cfg(sta.sta.ssid,sn,sta.sta.password,pn,buf,len);
        }
    }
    if(initialized&&esp_wifi_deinit()!=ESP_OK)ok=false;
    wipe(&sta,sizeof(sta));if(!ok)return false;
    uint8_t existing[512];size_t n=0;
    if(read_cfg(existing,&n)!=ESP_ERR_NVS_NOT_FOUND){wipe(existing,sizeof(existing));return false;}
    nvs_handle_t h;
    if(nvs_open("crab_recovery",NVS_READWRITE,&h)!=ESP_OK)return false;
    ok=nvs_set_blob(h,"config",buf,*len)==ESP_OK&&nvs_commit(h)==ESP_OK;nvs_close(h);
    ok=ok&&read_cfg(existing,&n)==ESP_OK&&n==*len&&!memcmp(buf,existing,n);
    wipe(existing,sizeof(existing));return ok;
}
#endif
static bool read_fixture(uint32_t *marker,uint8_t expected[32]){
    nvs_handle_t h;size_t n=32;
    if(nvs_open("tr4lab",NVS_READONLY,&h)!=ESP_OK)return false;
    bool ok=nvs_get_u32(h,"retain",marker)==ESP_OK&&nvs_get_blob(h,"cfgsha",expected,&n)==ESP_OK&&n==32;
    nvs_close(h);return ok;
}
#if TR4_BENCH_VARIANT == 1
static bool init_fixture(const uint8_t *cfg,size_t n){
    uint8_t want[32],current[32];uint32_t marker=0;size_t len=32;
    if(!cfg_fields_ok(cfg,n)||!tr4_sha256(cfg,n,want))return false;
    nvs_handle_t h;if(nvs_open("tr4lab",NVS_READWRITE,&h)!=ESP_OK)return false;
    esp_err_t me=nvs_get_u32(h,"retain",&marker),ce=nvs_get_blob(h,"cfgsha",current,&len);
    bool ok=(me==ESP_ERR_NVS_NOT_FOUND||(me==ESP_OK&&marker==T4_RETAIN_VALUE))&&
        (ce==ESP_ERR_NVS_NOT_FOUND||(ce==ESP_OK&&len==32&&!memcmp(want,current,32)));
    if(ok&&me==ESP_ERR_NVS_NOT_FOUND)ok=nvs_set_u32(h,"retain",T4_RETAIN_VALUE)==ESP_OK;
    if(ok&&ce==ESP_ERR_NVS_NOT_FOUND)ok=nvs_set_blob(h,"cfgsha",want,32)==ESP_OK;
    if(ok&&(me==ESP_ERR_NVS_NOT_FOUND||ce==ESP_ERR_NVS_NOT_FOUND))ok=nvs_commit(h)==ESP_OK;
    nvs_close(h);
    return ok&&read_fixture(&marker,current)&&t4_fixture_ok(marker,cfg,n,current);
}
#endif
static bool read_seed(t4_seed_info *seed){
    nvs_handle_t h;uint8_t bytes[T4_SEED_BYTES];size_t n=sizeof(bytes);
    if(nvs_flash_init_partition("ota_anchor")!=ESP_OK||nvs_open_from_partition("ota_anchor","tr4lab",NVS_READONLY,&h)!=ESP_OK)return false;
    bool ok=nvs_get_blob(h,"seed",bytes,&n)==ESP_OK&&t4_read_seed(bytes,n,TR4_EXPECTED_BOARD,seed);
    nvs_close(h);wipe(bytes,sizeof(bytes));return ok;
}
static bool digest_main(uint32_t image_bytes,const uint8_t expected[32]){
    const esp_partition_t *main=part(2);tr4_stream_hash hash={0};uint8_t actual[32];
    if(!main||!image_bytes||image_bytes>main->size||!tr4_hash_start(&hash))return false;
    bool ok=true;
    for(uint32_t at=0;ok&&at<image_bytes;){
        size_t n=image_bytes-at;if(n>sizeof(scratch))n=sizeof(scratch);
        ok=esp_partition_read(main,at,scratch,n)==ESP_OK&&tr4_hash_update(&hash,scratch,n);at+=(uint32_t)n;
    }
    ok=ok&&tr4_hash_finish(&hash,actual)&&!memcmp(actual,expected,32);tr4_hash_free(&hash);return ok;
}
#if TR4_BENCH_VARIANT == 1
static bool check_base(void){
    const esp_partition_t *main=part(2);t4_seed_info seed;
    if(!main||!read_seed(&seed))return false;
    const esp_partition_pos_t pos={.offset=main->address,.size=main->size};
    esp_image_metadata_t meta={0};
    return esp_image_verify(ESP_IMAGE_VERIFY_SILENT,&pos,&meta)==ESP_OK&&
        digest_main(meta.image_len,seed.base_sha);
}
#endif
#if TR4_BENCH_VARIANT == 2
/* This check is local journal-integrity evidence, not external authority or
   anti-rollback proof. The separate confirmation task authenticates it. */
static bool trial_journal(tr4_journal *j){
    uint8_t raw[56];size_t n=sizeof(raw);tr4_anchor anchor;
    if(nvs_flash_init_partition("ota_anchor")!=ESP_OK)return false;
    nvs_handle_t h;if(nvs_open_from_partition("ota_anchor","t4anchor",NVS_READONLY,&h)!=ESP_OK)return false;
    bool ok=nvs_get_blob(h,"anchor",raw,&n)==ESP_OK&&tr4_decode_anchor(raw,n,&anchor)&&(anchor.slot==1||anchor.slot==2);
    nvs_close(h);
    if(!ok)return false;
    const esp_partition_t *p=part(anchor.slot==1?5:6);
    return p&&esp_partition_read(p,0,scratch,sizeof(scratch))==ESP_OK&&
        tr4_decode_record(scratch,sizeof(scratch),&anchor,j)&&(j->phase>=TR4_J_MAIN_TRIAL&&j->phase<=TR4_J_COMPLETE);
}
static bool bump_boot(const t4_seed_info *seed,const tr4_journal *j,uint64_t *next){
    nvs_handle_t h;uint64_t prev=0,readback=0;
    if(nvs_open_from_partition("ota_anchor","tr4lab",NVS_READWRITE,&h)!=ESP_OK)return false;
    bool ok=nvs_get_u64(h,"boot",&prev)==ESP_OK&&prev>=seed->boot_floor&&prev>=j->boot_id&&prev!=UINT64_MAX;
    if(ok){*next=prev+1;ok=nvs_set_u64(h,"boot",*next)==ESP_OK&&nvs_commit(h)==ESP_OK;}nvs_close(h);
    if(!ok||nvs_open_from_partition("ota_anchor","tr4lab",NVS_READONLY,&h)!=ESP_OK)return false;
    ok=nvs_get_u64(h,"boot",&readback)==ESP_OK&&readback==*next;nvs_close(h);return ok;
}
static bool record_confirmed(uint64_t boot,const uint8_t sha[32]){
    uint8_t value[40],readback[40];size_t n=sizeof(readback);nvs_handle_t h;
    for(size_t i=0;i<8;i++){value[i]=(uint8_t)boot;boot>>=8;}
    memcpy(value+8,sha,32);
    if(nvs_open("tr4lab",NVS_READWRITE,&h)!=ESP_OK)return false;
    bool ok=nvs_set_blob(h,"mainok",value,sizeof(value))==ESP_OK&&nvs_commit(h)==ESP_OK;nvs_close(h);
    if(!ok||nvs_open("tr4lab",NVS_READONLY,&h)!=ESP_OK)return false;
    ok=nvs_get_blob(h,"mainok",readback,&n)==ESP_OK&&n==sizeof(value)&&!memcmp(readback,value,n);nvs_close(h);return ok;
}
#endif
void app_main(void){
    printf(MARK " START VERSION=" VERSION " SAFE_MODE=1\n");fflush(stdout);
    esp_ota_img_states_t state;
    if(!board_ok()){fail("BOARD_ID_OR_FLASH",false);return;}
    if(!layout_ok()){fail("LAYOUT",false);return;}
    if(!state_of_main(&state)){fail("OTA_SELECTION",false);return;}
    if(nvs_flash_init()!=ESP_OK){fail("NVS_INIT",true);return;} /* no erase retry */
    uint8_t cfg[512];size_t n=0;esp_err_t err=read_cfg(cfg,&n);
#if TR4_BENCH_VARIANT == 1
    if(!check_base()){wipe(cfg,sizeof(cfg));fail("SEED_OR_BASE_IMAGE",true);return;}
    if(err==ESP_ERR_NVS_NOT_FOUND){
        if(!bootstrap_cfg(cfg,&n)){wipe(cfg,sizeof(cfg));fail("NO_SHARED_CONFIG",true);return;}
        printf(MARK " CONFIG_INTERNAL_BOOTSTRAP=1\n");fflush(stdout);
    }else if(err!=ESP_OK){wipe(cfg,sizeof(cfg));fail("SHARED_CONFIG_READ",true);return;}
    bool ok=init_fixture(cfg,n);wipe(cfg,sizeof(cfg));
    if(!ok){fail("FIXTURE_INIT",true);return;}
    if(state==ESP_OTA_IMG_PENDING_VERIFY&&esp_ota_mark_app_valid_cancel_rollback()!=ESP_OK){fail("SDK_CONFIRM",true);return;}
    if(!state_of_main(&state)||state!=ESP_OTA_IMG_VALID){fail("SDK_READBACK",false);return;}
    printf(MARK " READY VERSION=" VERSION " RETAIN_OK=1 CONFIG_OK=1 OTA_VALID=1 SAFE_MODE=1\n");fflush(stdout);
    if(!tr4_bench_start_stage1()){fail("STAGE1_TASK",false);return;}
#else
    uint8_t expected[32];uint32_t marker=0;
    bool healthy=err==ESP_OK&&read_fixture(&marker,expected)&&t4_fixture_ok(marker,cfg,n,expected);
    wipe(cfg,sizeof(cfg));
    if(!healthy){fail("RETAIN_OR_CONFIG",true);return;}
    t4_seed_info seed;tr4_journal j;uint64_t boot=0;
    if(!read_seed(&seed)||!digest_main(seed.main_bytes,seed.main_sha)||!trial_journal(&j)){fail("SEED_IMAGE_OR_JOURNAL",true);return;}
    if(!bump_boot(&seed,&j,&boot)){fail("BOOT_JOURNAL",true);return;}
    /* Mark valid only after all checks and verified persistent boot increment. */
    if(state==ESP_OTA_IMG_PENDING_VERIFY&&esp_ota_mark_app_valid_cancel_rollback()!=ESP_OK){fail("SDK_CONFIRM",true);return;}
    if(!state_of_main(&state)||state!=ESP_OTA_IMG_VALID||!record_confirmed(boot,seed.main_sha)){
        fail("CONFIRM_READBACK",false);return;}
    printf(MARK " HEALTH VERSION=" VERSION " BOOT=%" PRIu64 " OTA_VALID=1 RETAIN_OK=1 CONFIG_OK=1 IMAGE_OK=1 LOCAL_TRIAL_OK=1 SAFE_MODE=1\n",boot);fflush(stdout);
    if(!tr4_bench_start_confirm(boot)){fail("CONFIRM_TASK",false);return;}
#endif
    stop(); /* no production runtime or reclaim */
}
