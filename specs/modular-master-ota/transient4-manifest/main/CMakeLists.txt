idf_component_register(SRCS "link.c" "legacy_link.c" "../manifest.c" "../crypto_esp.c"
    "../../recovery4-tcp/shared_config.c"
    INCLUDE_DIRS ".." "../../recovery4-tcp"
    REQUIRES esp_wifi esp_netif esp_event app_update mbedtls nvs_flash esp_partition lwip)
