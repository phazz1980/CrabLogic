/* LINK/SIZE ONLY. The previous fixture's gate and this gate stay disabled.
 * No golden keys, manifests, credentials or production trust anchor embedded. */
#include "manifest.h"
#include "esp_log.h"
extern void legacy_fixture_main(void);
static volatile unsigned manifest_probe_enable=0;
static tr4_policy empty_policy;
void app_main(void){
    legacy_fixture_main(); /* prior default-zero gate; no network or writes */
    if(manifest_probe_enable==0x5452344du){
        uint8_t bytes[1]={0},sig[64]={0};
        tr4_plan plan;
        bool ok=tr4_authorize_pair(&empty_policy,bytes,sizeof(bytes),sig,sizeof(sig),
          bytes,sizeof(bytes),sig,sizeof(sig),&plan);
        if(ok)ok=tr4_image_matches(&plan.main_manifest.core,bytes,sizeof(bytes));
        ESP_LOGI("tr4-manifest-probe","disabled size fixture %d",ok);
    }
}
