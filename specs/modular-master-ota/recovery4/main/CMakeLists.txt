idf_component_register(SRCS "probe.c" INCLUDE_DIRS "."
    REQUIRES esp_wifi esp_netif esp_event esp_http_client app_update mbedtls nvs_flash esp_partition)
