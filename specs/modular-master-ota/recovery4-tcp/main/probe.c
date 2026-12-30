/*
 * LAB LINK/SIZE PROBE ONLY. SHA-only version is intentionally unauthenticated.
 * Neither version is a deployable network update receiver. Never enable this on hardware: the provisioning,
 * recovery selection, power-loss journal, and update protocol need separate tests.
 * The volatile gate is deliberately zero in the shipped probe. It prevents
 * execution of all network/flash code while keeping those paths linked.
 */
#include <string.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include "esp_wifi.h"
#include "esp_netif.h"
#include "esp_event.h"
#include "lwip/sockets.h"
#include "lwip/inet.h"
#include <unistd.h>
#include "esp_app_format.h"
#include "esp_ota_ops.h"
#include "esp_partition.h"
#include "esp_flash.h"
#include "esp_log.h"
#include "nvs_flash.h"
#include "nvs.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/event_groups.h"
#include "mbedtls/sha256.h"
#if PROBE_SIGNED
#include "mbedtls/ecdsa.h"
#endif

#define MANIFEST_BYTES 56
#if PROBE_SIGNED
#define SIGNATURE_BYTES 64
#else
#define SIGNATURE_BYTES 0
#endif
#define CHUNK_BYTES 2048
#define LAYOUT_PROBE 0x52433401U
#if CONFIG_IDF_TARGET_ESP32C6
#define CHIP_PROBE 13U
#elif CONFIG_IDF_TARGET_ESP32C3
#define CHIP_PROBE 5U
#else
#error Unsupported probe chip
#endif

static volatile unsigned probe_enable = 0;
static EventGroupHandle_t wifi_events;
static const char *TAG = "recovery4-tcp-probe";

typedef struct {
    char ssid[33], password[65], address[16];
    uint16_t port;
#if PROBE_SIGNED
    uint8_t public_key[65]; // uncompressed SEC1, exactly P-256
#endif
    uint64_t floor;
} config_t;

static bool get_string(nvs_handle_t h, const char *name, char *out, size_t size) {
    return nvs_get_str(h, name, out, &size) == ESP_OK;
}
static bool load_config(nvs_handle_t h, config_t *c) {
#if PROBE_SIGNED
    size_t key_size = sizeof(c->public_key);
#endif
    return get_string(h, "ssid", c->ssid, sizeof(c->ssid)) &&
        get_string(h, "password", c->password, sizeof(c->password)) &&
        get_string(h, "address", c->address, sizeof(c->address)) &&
        nvs_get_u16(h, "port", &c->port) == ESP_OK && c->port != 0 &&
#if PROBE_SIGNED
        nvs_get_blob(h, "public_key", c->public_key, &key_size) == ESP_OK &&
        key_size == sizeof(c->public_key) && c->public_key[0] == 4 &&
#endif
        nvs_get_u64(h, "floor", &c->floor) == ESP_OK && c->ssid[0];
}

static void wifi_event(void *arg, esp_event_base_t base, int32_t id, void *data) {
    (void)arg; (void)data;
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_START) esp_wifi_connect();
    if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) xEventGroupSetBits(wifi_events, 1);
}
static bool connect_wifi(const config_t *c) {
    if (esp_netif_init() != ESP_OK || esp_event_loop_create_default() != ESP_OK) return false;
    wifi_events = xEventGroupCreate();
    if (!wifi_events || !esp_netif_create_default_wifi_sta()) return false;
    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    wifi_config_t cfg = {0};
    memcpy(cfg.sta.ssid, c->ssid, strnlen(c->ssid, sizeof(cfg.sta.ssid)));
    memcpy(cfg.sta.password, c->password, strnlen(c->password, sizeof(cfg.sta.password)));
    return esp_wifi_init(&init) == ESP_OK &&
        esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, wifi_event, NULL) == ESP_OK &&
        esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, wifi_event, NULL) == ESP_OK &&
        esp_wifi_set_storage(WIFI_STORAGE_RAM) == ESP_OK &&
        esp_wifi_set_mode(WIFI_MODE_STA) == ESP_OK &&
        esp_wifi_set_config(WIFI_IF_STA, &cfg) == ESP_OK &&
        esp_wifi_start() == ESP_OK &&
        (xEventGroupWaitBits(wifi_events, 1, false, true, pdMS_TO_TICKS(30000)) & 1);
}

static uint32_t le32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1]<<8) | ((uint32_t)p[2]<<16) | ((uint32_t)p[3]<<24);
}
static uint64_t le64(const uint8_t *p) {
    return (uint64_t)le32(p) | ((uint64_t)le32(p+4)<<32);
}

#if PROBE_SIGNED
__attribute__((noinline)) static bool verify_manifest(const uint8_t data[MANIFEST_BYTES], const uint8_t sig[SIGNATURE_BYTES],
                   const uint8_t public_key[65]) {
    uint8_t hash[32];
    mbedtls_ecp_group grp; mbedtls_ecp_point q; mbedtls_mpi r, s;
    mbedtls_ecp_group_init(&grp); mbedtls_ecp_point_init(&q);
    mbedtls_mpi_init(&r); mbedtls_mpi_init(&s);
    bool passed = mbedtls_sha256(data, MANIFEST_BYTES, hash, 0) == 0 &&
        mbedtls_ecp_group_load(&grp, MBEDTLS_ECP_DP_SECP256R1) == 0 &&
        mbedtls_ecp_point_read_binary(&grp, &q, public_key, 65) == 0 &&
        mbedtls_ecp_check_pubkey(&grp, &q) == 0 &&
        mbedtls_mpi_read_binary(&r, sig, 32) == 0 &&
        mbedtls_mpi_read_binary(&s, sig+32, 32) == 0 &&
        mbedtls_ecdsa_verify(&grp, hash, sizeof(hash), &q, &r, &s) == 0;
    mbedtls_mpi_free(&s); mbedtls_mpi_free(&r);
    mbedtls_ecp_point_free(&q); mbedtls_ecp_group_free(&grp);
    return passed;
}

#endif

// Size fixture only: a single raw connection, one manifest followed by the
// exact image bytes and EOF. No protocol is authorized for production.
static int open_tcp(const config_t *c) {
    struct sockaddr_in peer = { .sin_family = AF_INET, .sin_port = htons(c->port) };
    if (inet_pton(AF_INET, c->address, &peer.sin_addr) != 1) return -1;
    int fd = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (fd < 0) return -1;
    struct timeval timeout = { .tv_sec = 15, .tv_usec = 0 };
    if (setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout)) ||
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof(timeout)) ||
        connect(fd, (const struct sockaddr *)&peer, sizeof(peer))) {
        close(fd); return -1;
    }
    return fd;
}
static bool read_exact(int fd, uint8_t *buf, size_t size) {
    while (size) {
        int n = recv(fd, buf, size, 0);
        if (n <= 0 || (size_t)n > size) return false;
        buf += n; size -= n;
    }
    return true;
}
static bool end_of_image(int fd) {
    uint8_t b;
    return recv(fd, &b, sizeof(b), 0) == 0;
}
static const esp_partition_t *inactive_main(uint32_t image_size) {
    uint32_t flash = 0;
    const esp_partition_t *running = esp_ota_get_running_partition();
    const esp_partition_t *main = esp_partition_find_first(ESP_PARTITION_TYPE_APP,
        ESP_PARTITION_SUBTYPE_APP_OTA_0, "ota_0");
    if (esp_flash_get_size(NULL, &flash) != ESP_OK || flash != 0x400000 ||
        !running || running->subtype != ESP_PARTITION_SUBTYPE_APP_FACTORY ||
        !main || running->address == main->address || main->readonly ||
        image_size == 0 || image_size > main->size) return NULL;
    return main;
}
static bool stream_image(const config_t *c, nvs_handle_t nvs, int fd,
                         const uint8_t manifest[MANIFEST_BYTES]) {
    const uint32_t size = le32(manifest+12);
    const uint64_t seq = le64(manifest+16);
    const esp_partition_t *main = inactive_main(size);
    if (!main || seq <= c->floor) return false;
    uint8_t *buf = malloc(CHUNK_BYTES);
    esp_ota_handle_t ota = 0;
    mbedtls_sha256_context sha; mbedtls_sha256_init(&sha);
    bool ok = false, active = false;
    if (!buf || esp_ota_begin(main, size, &ota) != ESP_OK) goto done;
    active = true;
    if (mbedtls_sha256_starts(&sha, 0) != 0) goto done;
    for (uint32_t offset = 0; offset < size;) {
        size_t n = size-offset > CHUNK_BYTES ? CHUNK_BYTES : size-offset;
        if (!read_exact(fd, buf, n) ||
            mbedtls_sha256_update(&sha, buf, n) != 0 ||
            esp_ota_write(ota, buf, n) != ESP_OK) goto done;
        offset += n;
    }
    uint8_t hash[32];
    if (!end_of_image(fd) ||
        mbedtls_sha256_finish(&sha, hash) != 0 ||
        memcmp(hash, manifest+24, sizeof(hash))) goto done;
    active = false; // esp_ota_end frees the handle even on error
    if (esp_ota_end(ota) != ESP_OK) goto done;
    // This is merely the linked anti-replay path. A real recovery needs a
    // power-cut-safe pending/confirmed journal; this single floor is insufficient.
    if (nvs_set_u64(nvs, "floor", seq) != ESP_OK || nvs_commit(nvs) != ESP_OK) goto done;
    ok = esp_ota_set_boot_partition(main) == ESP_OK;
done:
    if (active) esp_ota_abort(ota);
    mbedtls_sha256_free(&sha); free(buf);
    return ok;
}

static bool link_receiver(void) {
    config_t *c = calloc(1, sizeof(*c));
    nvs_handle_t nvs;
    bool ok = false;
    if (!c) return false;
    if (nvs_flash_init_partition("recnvs") != ESP_OK ||
        nvs_open_from_partition("recnvs", "recovery", NVS_READWRITE, &nvs) != ESP_OK) {
        free(c); return false;
    }
    if (load_config(nvs, c) && connect_wifi(c)) {
        uint8_t raw[MANIFEST_BYTES + SIGNATURE_BYTES];
        int fd = open_tcp(c);
        if (fd >= 0) {
            bool got = read_exact(fd, raw, sizeof(raw));
            if (got && !memcmp(raw, "CRR1", 4) && le32(raw+4) == CHIP_PROBE &&
                le32(raw+8) == LAYOUT_PROBE
#if PROBE_SIGNED
                && verify_manifest(raw, raw+MANIFEST_BYTES, c->public_key)
#endif
            ) {
                ok = stream_image(c, nvs, fd, raw);
            }
            close(fd);
        }
    }
    nvs_close(nvs); free(c); return ok;
}
void app_main(void) {
    ESP_LOGW(TAG, "disabled measurement probe, do not deploy");
    if (probe_enable == 0x43525231U) {
        ESP_LOGW(TAG, "link test: %d", link_receiver());
    }
}
