#ifndef T4_LAB_HEALTH_H
#define T4_LAB_HEALTH_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#define T4_SEED_BYTES 544
#define T4_RETAIN_VALUE UINT32_C(0x4c414231)
typedef struct {
    uint8_t main_sha[32],base_sha[32];
    uint32_t main_bytes;
    uint64_t boot_floor;
} t4_seed_info;
uint32_t t4_crc32(const uint8_t *bytes, size_t n);
bool t4_read_seed(const uint8_t *bytes, size_t n, const char *board, t4_seed_info *out);
bool t4_fixture_ok(uint32_t retained, const uint8_t *cfg, size_t n, const uint8_t expected[32]);
/* Only for explicitly absent shared config, inside the device. Never export credentials. */
bool t4_sta_cfg(const uint8_t *ssid, size_t ssid_n, const uint8_t *password, size_t pass_n,
                uint8_t out[512], size_t *written);
#endif
