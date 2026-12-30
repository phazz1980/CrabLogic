idf_component_register(SRCS "probe.c" INCLUDE_DIRS "."
    REQUIRES esp_wifi esp_netif esp_event app_update mbedtls nvs_flash esp_partition lwip)
if(PROBE_SIGNED)
    target_compile_definitions(${COMPONENT_LIB} PRIVATE PROBE_SIGNED=1)
else()
    target_compile_definitions(${COMPONENT_LIB} PRIVATE PROBE_SIGNED=0)
endif()
