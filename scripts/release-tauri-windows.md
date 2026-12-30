## Windows Tauri release from a clean checkout

1. Check out the release commit and run `git submodule update --init --recursive`. Do not edit the dashboard submodule. The desktop editor owns two tracked files in `crates/crab-web/src/dashboard_overlay`.
2. Install Rust stable, the ESP Rust toolchain and ESP-IDF 5.3.3, and the pinned WAMR/wamrc as documented in `firmware/master-rs/README.md`. Install Node 22+ and run `npm ci`, then `npm run build -w ui`.
3. In PowerShell, set `$env:CRAB_RELEASE='1'`. Build `cargo build --locked --release --workspace --features crab-tauri/custom-protocol`, then `cargo build --locked --release -p crab-tauri --bin crablogic-tauri --features custom-protocol`. The workspace build also includes the desktop binary, whose release guard requires the embedded UI. Pass the release output folder as `BinRoot`.
4. From `firmware/master-rs`, build each target with `cargo +esp build --locked --release --target <target>`. Use the same source commit for all targets. Copy each resulting app ELF, without running a flash command, to `<MasterRoot>/<chip>/crab-master-rs.elf`.

| chip | target |
| --- | --- |
| esp32 | xtensa-esp32-espidf |
| esp32s3 | xtensa-esp32s3-espidf |
| esp32c3 | riscv32imc-esp-espidf |
| esp32c6 | riscv32imac-esp-espidf |

AOT is enabled by default on C6. For the current Zigbee-RS C6 profile, add --features zigbee-rs to the C6 command (this matches the first C6 MODCAPS profile checked by the packager). On Windows use a short Cargo target directory if ESP-IDF rejects the output path. The packager also rejects masters without the new scope_stream,scope_mask,rate protocol; old editor/master combinations are not supported for the new debug modes.

5. Run `scripts/package-tauri-release.ps1 -BinRoot <release binaries> -MasterRoot <fresh ELFs> -ToolsRoot <pinned tools> -OutputDirectory <new output>`. ToolsRoot must contain `wamrc-2.4.5/wamrc.exe` and `wamrc-esp-2.4.5/wamrc.exe`. The script creates the flat Tauri ZIP and verifies each archived file against the staging directory. It does not publish or flash anything.

When building on a personal Windows account, remap the Cargo and rustup home prefixes in compiler diagnostics. Set `CARGO_ENCODED_RUSTFLAGS` in the build shell before step 3. For step 4 keep the ESP-IDF time configuration because the environment overrides target rustflags.

```powershell
$espHome = (Get-Item (rustc +esp --print sysroot)).Parent.Parent.Parent.FullName
$homes = @($env:USERPROFILE, $espHome) | Select-Object -Unique
$maps = foreach ($homePath in $homes) {
  $alias = Join-Path ([IO.Path]::GetPathRoot($homePath)) 'BuildUser'
  "--remap-path-prefix=$homePath=$alias"
  "--remap-path-prefix=$($homePath.Replace('\','/'))=$($alias.Replace('\','/'))"
}
$env:CARGO_ENCODED_RUSTFLAGS = $maps -join [char]31   # desktop
# After building the desktop, before compiling the four masters:
$env:CARGO_ENCODED_RUSTFLAGS = (@('--cfg', 'espidf_time64') + $maps) -join [char]31
```

Before publishing, confirm the release stamp is only the version, the freshly built master version and partition table match each chip, and the generated checksums match the upload.

## Обязательное обновление публичного сайта при релизе

Релиз считается завершённым только после публикации ZIP и проверки актуализированного сайта https://phazz1980.github.io/CrabLogic/. GitHub Pages публикует `main:/docs`, а не ветку или тег релиза.

GitHub Actions Update release information on website автоматически сверяет последний стабильный релиз, ZIP и SHA-256, читает версии всех четырёх мастеров из архива и обновляет ссылки, номера версий и ссылку на описание во всех шести языках. Workflow запускается после публикации стабильного релиза, вручную и каждые 6 часов; предварительные релизы не заменяют стабильную версию. При ошибке проверки сайт не меняется. Скриншоты и новые описания функций по-прежнему проверяются вручную.

1. Сверить опубликованный стабильный релиз и загруженные артефакты GitHub: версия редактора, версии мастеров для поддерживаемых чипов, точное имя ZIP и SHA-256. Не менять сайт на промежуточную сборку, draft или prerelease.
2. Обновить `docs/index.html` во всех шести языках: заголовок, статус и футер, описание изменений, список плат и возможностей, быстрый старт, ссылки на точный ZIP, checksum и описание релиза. Не объявлять невыпущенные возможности. Сверить подсказки кнопок с текущей версией. Не показывать недоступное браузерное демо.
3. Проверить и при изменениях интерфейса обновить `docs/img/editor.png` и `docs/img/web-designer.png` скриншотами именно опубликованной версии на открытых примерах без личных данных. Проверить адаптивность, переключение языка и диалог загрузки.
4. Опубликовать только изменения сайта и документации в `main:/docs` и дождаться успешной сборки GitHub Pages; не переносить в main несогласованные изменения ядра или редактора. Проверить публичную страницу, ссылки на архив и SHA-256, изображения и версию после публикации. Зафиксировать URL сайта и результат проверки в итоговом сообщении о релизе.

## Лицензии в дистрибутиве

В каждый новый ZIP включать корневые `LICENSE`, `THIRD_PARTY_NOTICES.md` и `licenses/`. Перед публикацией проверить также полный набор применимых уведомлений и условия распространения фактически включённых сторонних компонентов и инструментов. Не менять лицензии стороннего кода.
