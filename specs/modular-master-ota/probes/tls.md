# C3 MQTT SSL, контрольная сборка

Две release-сборки ESP32-C3 (`riscv32imc-esp-espidf`), один staging `.m/t/firmware/master-rs`, один target `.m/tg`, `--locked -j 1`, ESP-IDF v5.3.3 из `.embuild`, одинаковые toolchain и штатные features. В staging изменён только `CONFIG_MQTT_TRANSPORT_SSL` с `n` на `y`. Сравнение фактических sdkconfig показало только это отличие. В обоих `CONFIG_MBEDTLS_TLS_CLIENT_ONLY=y`, WebSocket выключен.

| Показатель, байт | Полный | SSL | Разница |
|---|---:|---:|---:|
| App image | 1 729 328 | 1 732 272 | +2 944 |
| .iram0.text | 93 560 | 93 560 | 0 |
| .iram0.text_end | 136 | 136 | 0 |
| .dram0.data | 22 308 | 22 308 | 0 |
| .dram0.bss | 22 344 | 22 344 | 0 |

Образы получены `espflash save-image --skip-update-check --chip esp32c3 --flash-mode qio --flash-freq 80mhz --flash-size 4mb` без платы. SHA-256 полного образа `AC18EF8A65D8CE9B27787CF0E1D227592168DB7E5FCB7B9E12083F80086B8F4A`, SSL `8740A49E698D6E6173893446094B8465C4EBEEF1F12236DC6CE07128A6E27C7E`. ELF, bin и sdkconfig сохранены локально в `.m/probe-results/tls-{full,ssl}.*`.

В ELF с SSL появился `esp_transport_ssl_init` (114 байт) и функции `esp_transport_ssl_*`. В обоих есть `esp_mqtt_client_init`, `mbedtls_ssl_handshake`, `mbedtls_ssl_setup`, `mbedtls_ssl_read` и `mbedtls_ssl_write`. Наличие mbedTLS в полном ELF означает, что весь TLS нельзя считать добавленным этим флагом. `nm -S` и `objdump -h` использованы для проверки символов и секций. Разница образов включает компоновку и выравнивание.

Это измерение размера и статических секций. TLS handshake, проверка сертификата, расход heap/stack и работа на плате не проверялись. Рабочая прошивка и поставка не изменялись.
