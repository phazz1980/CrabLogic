# Third-party licenses / Сторонние компоненты

Лицензия [MIT](LICENSE) распространяется на оригинальный код CrabLogic, принадлежащий phazz1980. Сторонние компоненты, исходники, шрифты, инструменты и зависимости не перелицензируются; для них сохраняются собственные условия и уведомления об авторстве.

- [CrabDashbord](https://github.com/phazz1980/CrabDashbord) — отдельный общий проект с собственной лицензией MIT (подмодуль и используемые из него ресурсы).
- `experiments/zigbee-rs-lab/upstream/` — Zigbee-RS, MIT OR Apache-2.0; существующие `LICENSE-MIT` и `LICENSE-APACHE` сохранены.
- Roboto: Apache-2.0, см. `crates/crab-editor/fonts/LICENSE-Roboto.txt`.
- OpenGost: SIL OFL 1.1, см. `crates/crab-pdf-render/fonts/OFL-OpenGost.txt` и `README.md` в той же папке.
- [WAMR 2.4.5](https://github.com/bytecodealliance/wasm-micro-runtime/tree/WAMR-2.4.5) и [ESP-IDF 5.3.3](https://github.com/espressif/esp-idf/tree/v5.3.3) — отдельные проекты со своими лицензиями и уведомлениями; тексты основных лицензий сохранены в `licenses/`.
- Остальные библиотеки и средства сборки (включая системные компоненты) подчиняются собственным лицензионным условиям. Этот список не является исчерпывающим аудитом всех транзитивных зависимостей.

При распространении сборок сохраняйте применимые тексты лицензий и атрибуции всех компонентов, которые действительно вошли в дистрибутив. MIT не снимает обязанности по сторонним лицензиям. Пользовательские схемы и созданные пользователями блоки не становятся автоматически MIT только из-за использования CrabLogic.

- OTA enrollment uses rcgen 0.13.2 (MIT OR Apache-2.0), pem 3.0.6 (MIT) and yasna 0.5.2 (MIT OR Apache-2.0); see `licenses/`. The pinned C6 bootloader is built from ESP-IDF 5.3.3, same upstream license.
