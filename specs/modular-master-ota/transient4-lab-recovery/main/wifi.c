/* Shared lab-only WiFi connection; no credentials exported. */
#include "wifi.h"
#include <stdint.h>
#include <string.h>
#include "esp_wifi.h"
#include "esp_netif.h"
#include "esp_event.h"
#include "lwip/inet.h"
#include "freertos/FreeRTOS.h"
#include "freertos/event_groups.h"
static EventGroupHandle_t wifi_events;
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
bool tr4_lab_connect_wifi(const crab_shared_config *c) {
    if (esp_netif_init() != ESP_OK || esp_event_loop_create_default() != ESP_OK) return false;
    wifi_events = xEventGroupCreate();
    esp_netif_t *sta=esp_netif_create_default_wifi_sta();
    if (!wifi_events || !sta || !apply_saved_ipv4(sta,c)) return false;
    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
#if TR4_PRODUCTION_RECOVERY
    init.nvs_enable=0; /* no driver writes to saved Wi-Fi/NVS */
#endif
    wifi_config_t cfg = {0};
    memcpy(cfg.sta.ssid, c->ssid, strnlen(c->ssid, sizeof(cfg.sta.ssid)));
    memcpy(cfg.sta.password, c->password, strnlen(c->password, sizeof(cfg.sta.password)));
    cfg.sta.threshold.authmode=c->password[0] ? WIFI_AUTH_WPA2_PSK : WIFI_AUTH_OPEN;
    bool ok=esp_wifi_init(&init) == ESP_OK &&
        esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, wifi_event, NULL) == ESP_OK &&
        esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, wifi_event, NULL) == ESP_OK &&
        esp_wifi_set_storage(WIFI_STORAGE_RAM) == ESP_OK &&
        esp_wifi_set_mode(WIFI_MODE_STA) == ESP_OK &&
        esp_wifi_set_config(WIFI_IF_STA, &cfg) == ESP_OK &&
        esp_wifi_start() == ESP_OK &&
        (xEventGroupWaitBits(wifi_events, 1, false, true, pdMS_TO_TICKS(30000)) & 1);
 volatile uint8_t *secret=(volatile uint8_t *)&cfg;for(size_t i=0;i<sizeof(cfg);i++)secret[i]=0;return ok;
}
