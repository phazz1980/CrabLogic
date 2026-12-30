# Shared minimal MQTT transport. Unreferenced functions are discarded by the
# linker; normal non-managed builds never activate remote maintenance.
set(MQTT_ROOT "${CMAKE_CURRENT_LIST_DIR}/../../../../specs/modular-master-ota/mqtt-transient")
idf_component_register(SRCS "${MQTT_ROOT}/wire.c" "${MQTT_ROOT}/mqtt_minimal.c" "${MQTT_ROOT}/proxy_esp.c"
 INCLUDE_DIRS "${MQTT_ROOT}" REQUIRES esp_timer lwip mbedtls esp_hw_support freertos)
