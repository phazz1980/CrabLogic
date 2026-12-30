#ifndef TR4_ESP_GRANT_H
#define TR4_ESP_GRANT_H
#include "grant.h"
/* Caller has proven hardware entropy source is currently enabled, e.g.
   active Wi-Fi RF, not merely initialized. No fallback to unseeded PRNG.
   Do not toggle ADC/bootloader entropy during active radio operation. */
bool tr4_esp_grant_begin(tr4_grant_session *,const tr4_grant_pins *,const tr4_grant_expected *,
    bool entropy_active,uint8_t request[TR4_GRANT_BODY]);
bool tr4_esp_grant_verify(tr4_grant_session *,const tr4_grant_pins *,const tr4_grant_expected *,const uint8_t *reply,size_t n);
#endif
