set(SPEC "${CMAKE_CURRENT_LIST_DIR}/../../..")
set(CONFIRM_SRCS
      "${SPEC}/transient4-lab-recovery/main/lab.c"
      "${SPEC}/transient4-lab-recovery/main/wifi.c"
      "${SPEC}/transient4-lab-recovery/journal.c"
      "${SPEC}/transient4-grant/grant.c"
      "${SPEC}/transient4-handshake/handshake.c"
      "${SPEC}/transient4-handshake/esp_sign.c"
      "${SPEC}/transient4-manifest/manifest.c")
if(TR4_BENCH_VARIANT EQUAL 2)
    list(APPEND CONFIRM_SRCS "../confirm.c")
else()
    list(APPEND CONFIRM_SRCS "../stage1.c")
endif()
idf_component_register(SRCS "../main.c" "../health.c" ${CONFIRM_SRCS}
    "${SPEC}/recovery4-tcp/shared_config.c"
    "${SPEC}/transient4-manifest/crypto_esp.c"
    "${SPEC}/transient4-receiver/hash_esp.c"
    "${SPEC}/transient4-authority/authority.c"
    INCLUDE_DIRS ".." "${SPEC}/recovery4-tcp" "${SPEC}/transient4-manifest"
      "${SPEC}/transient4-receiver" "${SPEC}/transient4-authority"
      "${SPEC}/transient4-receiver/main" "${SPEC}/transient4-grant"
      "${SPEC}/transient4-handshake" "${SPEC}/transient4-lab-recovery"
      "${SPEC}/transient4-lab-recovery/main"
    REQUIRES esp_wifi esp_netif esp_event esp_hw_support app_update mbedtls nvs_flash esp_partition spi_flash bootloader_support esp_timer lwip)
target_compile_definitions(${COMPONENT_LIB} PRIVATE
    TR4_BENCH_VARIANT=${TR4_BENCH_VARIANT}
    TR4_LAB_RESET_RESTORE=$<BOOL:${TR4_LAB_RESET_RESTORE}>
    TR4_EXPECTED_BOARD="${TR4_EXPECTED_BOARD}")
