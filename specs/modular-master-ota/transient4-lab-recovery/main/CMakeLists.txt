if(TR4_PRODUCTION_RECOVERY)
 set(time_component esp_driver_usb_serial_jtag)
endif()
idf_component_register(SRCS "device.c" "lab.c" "wifi.c" "../journal.c"
  "../../transient4-receiver/receiver.c" "../../transient4-receiver/hash_esp.c"
  "../../transient4-manifest/manifest.c" "../../transient4-manifest/crypto_esp.c"
  "../../transient4-authority/authority.c"
  "../../transient4-grant/grant.c"
  "../../transient4-handshake/handshake.c" "../../transient4-handshake/esp_sign.c"
  "../../recovery4-tcp/shared_config.c"
  INCLUDE_DIRS "." ".." "../../transient4-receiver" "../../transient4-receiver/main"
  "../../transient4-manifest" "../../transient4-authority" "../../transient4-grant"
  "../../transient4-handshake" "../../recovery4-tcp"
  REQUIRES esp-tls esp_wifi esp_netif esp_event esp_timer app_update mbedtls nvs_flash esp_partition lwip esp_hw_support bootloader_support ${time_component})
target_compile_definitions(${COMPONENT_LIB} PRIVATE TR4_LAB_RESET_RESTORE=$<BOOL:${TR4_LAB_RESET_RESTORE}>)

if(TR4_MTLS_RECOVERY)
 target_sources(${COMPONENT_LIB} PRIVATE "../../transient4-handshake/control_wire.c" "../../transient4-handshake/control_tls_esp.c")
 target_link_libraries(${COMPONENT_LIB} PRIVATE idf::esp-tls)
 target_compile_definitions(${COMPONENT_LIB} PRIVATE TR4_MTLS_RECOVERY=1)
endif()
if(TR4_PRODUCTION_RECOVERY)
 if(NOT TR4_MTLS_RECOVERY OR TR4_LAB_RESET_RESTORE)
  message(FATAL_ERROR "Production recovery requires mTLS and no synthetic fault mode")
 endif()
 target_sources(${COMPONENT_LIB} PRIVATE "../../transient4-production/handoff.c" "time_bootstrap.c")
 target_include_directories(${COMPONENT_LIB} PRIVATE "../../transient4-production")
 target_compile_definitions(${COMPONENT_LIB} PRIVATE TR4_PRODUCTION_RECOVERY=1)
 target_link_libraries(${COMPONENT_LIB} PRIVATE idf::esp_driver_usb_serial_jtag)
endif()

# Explicit size probe: link the MQTT byte relay without enabling the runtime.
# Never use this probe as a deployable OTA image.
if(TR4_MQTT_PROXY_SIZE_PROBE OR TR4_MQTT_TRANSPORT)
  target_sources(${COMPONENT_LIB} PRIVATE
    "../../mqtt-transient/wire.c" "../../mqtt-transient/mqtt_minimal.c" "../../mqtt-transient/proxy_esp.c")
  target_include_directories(${COMPONENT_LIB} PRIVATE "../../mqtt-transient")
  if(TR4_MQTT_PROXY_SIZE_PROBE)
    target_link_libraries(${COMPONENT_LIB} INTERFACE "-Wl,-u,crmt_proxy_open" "-Wl,-u,crmt_proxy_stop")
  endif()
  if(TR4_MQTT_TRANSPORT)
    target_compile_definitions(${COMPONENT_LIB} PRIVATE TR4_MQTT_TRANSPORT=1)
    target_link_libraries(${COMPONENT_LIB} INTERFACE "-Wl,-u,crmt_recovery_capability")
  endif()
endif()
