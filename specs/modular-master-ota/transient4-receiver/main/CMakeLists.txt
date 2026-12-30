idf_component_register(SRCS "device.c" "provider.c" "../receiver.c" "../hash_esp.c"
    "../../transient4-manifest/manifest.c" "../../transient4-manifest/crypto_esp.c"
    "../../recovery4-tcp/shared_config.c"
    INCLUDE_DIRS "." ".." "../../transient4-manifest" "../../recovery4-tcp"
    REQUIRES esp_wifi esp_netif esp_event esp_timer app_update mbedtls nvs_flash esp_partition lwip)
