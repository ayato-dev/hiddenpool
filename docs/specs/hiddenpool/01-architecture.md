# HiddenPool: архитектура, процессы и жизненный цикл

Статус: черновик спецификации области. Дата: 2026-12-13. Главный документ: [../2026-12-13-hiddenpool-design.md](../2026-12-13-hiddenpool-design.md). Если этот текст с ним расходится, верен главный документ.

## Зачем этот документ

Главный документ выбрал устройство «приложение и сетевые воркеры» (§4, §6) и перечислил крейты. Здесь это устройство расписано так, чтобы по нему можно было планировать и писать код без уточнений. В документе описаны раскладка workspace и правила зависимостей, настройки линтеров, шина команд, процессы и их жизненный цикл, запуск дочерних процессов на Windows, протокол между приложением и воркером, подхват процессов после падения, мост между интерфейсом и ядром, ошибки, логи, настройки, единственный экземпляр приложения и трей. Подробности движков, сети, отпечатков, расширений, MCP, интерфейса, хранения и шифрования профилей лежат в соседних спецификациях `02`–`09` этой папки. Здесь описаны только точки, где они стыкуются. Шифрованием профилей целиком владеет спецификация 09: здесь только то, как оно встраивается в процессы, жизненный цикл профиля, файл состояния, старт, выход и коды ошибок, со ссылками на её разделы.

Пометка «решение исполнителя спецификации» стоит там, где исследования не дают ответа, а главный документ вопрос не закрывает. Пометка «проверить на спайке M0» означает, что без прототипа решение не окончательное.

---

## 1. Термины

| Термин | Значение |
|---|---|
| Приложение, app | Процесс `hiddenpool.exe` без подкоманды: GUI, ядро (`hp-core`), MCP-сервер |
| Воркер | Процесс `hiddenpool.exe net-worker`, один на маршрут в работе (главный документ §6.1) |
| Сайдкар | Внешняя программа за воркером: `xray.exe`, `hysteria.exe`, `lyrebird.exe` |
| Браузер | Процесс движка профиля (`chrome.exe` AliasMode, `camoucat.exe`) со всеми его дочерними процессами |
| Сеанс (session) | Один запуск профиля от `Launch` до полной остановки. Идентификатор `SessionId` (UUID v7) |
| Слушатель (listener) | Вход SOCKS5 воркера на `127.0.0.1:<port>` для одного профиля или для трафика самого приложения |
| Обычный режим | Браузер запущен без канала автоматизации. Переживает падение приложения |
| Управляемый режим | Браузер запущен с каналом автоматизации по pipe (CDP или Juggler). При разрыве канала браузер закрывается сам |
| Операция | Долгая команда (запуск, проверка маршрута, загрузка) с `OperationId`, прогрессом и отменой |
| Зашифрованный профиль | Профиль с паролем (главный документ §13.1). Пока он не запущен, его данные лежат только в архиве `sealed\`. Термины «ключ данных», «рабочая копия», «открыть», «запечатать» — по таблице терминов 09 |
| Заблокирован, разблокирован | Ключей данных профиля нет или есть в памяти приложения (09 §3.6, §9.1). Это не состояние выполнения: запущенный профиль тоже бывает заблокирован (§5.1) |
| Процесс `memfs` | `hiddenpool.exe memfs --profile <id>`: держит рабочую копию зашифрованного профиля в режиме «в памяти» на томе WinFsp (главный документ §6.1, 09 §8.7) |

---

## 2. Workspace и крейты

### 2.1 Раскладка репозитория

```
HiddenPool/
├── Cargo.toml              # [workspace], [workspace.package], [workspace.dependencies], [workspace.lints]
├── Cargo.lock              # в репозитории: это приложение, сборка воспроизводимая
├── rust-toolchain.toml     # точная стабильная версия
├── rustfmt.toml
├── clippy.toml
├── deny.toml
├── about.toml              # cargo-about для THIRD_PARTY_LICENSES (главный документ §15)
├── .github/workflows/ci.yml
├── crates/
│   ├── hp-domain/
│   ├── hp-platform/
│   ├── hp-crypto/
│   ├── hp-ipc/
│   ├── hp-store/
│   ├── hp-fingerprint/
│   ├── hp-engines/
│   ├── hp-net/
│   ├── hp-net-client/
│   ├── hp-memfs/
│   ├── hp-extensions/
│   ├── hp-automation/
│   ├── hp-mcp/
│   ├── hp-core/
│   ├── hp-ui/
│   └── hp-app/             # единственный бинарник: hiddenpool(.exe)
└── docs/
```

`[workspace.package]`: `edition = "2024"`, `license = "MIT OR Apache-2.0"`, `publish = false`, `repository = "<url репозитория>"`. В edition 2024 резолвер 3 включён по умолчанию. Все версии внешних крейтов задаются один раз в `[workspace.dependencies]`, крейты подключают их через `dep = { workspace = true }`.

**Имя репозитория на GitHub — одна константа** (главный документ §15): `hp_domain::app_id::GITHUB_REPO = "<owner>/<repo>"`. Из неё строятся адреса обновлений и индекса движков, идентификатор приложения `APP_ID` и AppUserModelID (спецификация 08 §6.3, §7.1, §8.3). Тест сверяет с ней `repository` из `[workspace.package]`. Значение задаёт владелец до первого публичного релиза; потом его можно сменить только вместе с переездом всех пользователей.

`[profile.release]`: `lto = "thin"`, `codegen-units = 1`, `debug = "line-tables-only"` (номера строк в бэктрейсах аварийных отчётов, §11.3), `panic = "unwind"`. Упаковку и отделение отладочных символов описывает спецификация 08.

### 2.2 Крейты: ответственность и разрешённые зависимости

Зависимости идут только сверху вниз (главный документ §6.2). В таблице перечислены все разрешённые рёбра между нашими крейтами. Любого другого ребра быть не должно, это проверяет тест из §2.3.

| Крейт | Публичная ответственность | Может зависеть от наших крейтов | Ключевые внешние крейты |
|---|---|---|---|
| `hp-domain` | Типы предметной области без ввода-вывода (главный документ §7). Идентификаторы (`ProfileId`, `RouteId`, `SessionId`, `OperationId`, `RequestId`). `Secret<T>`. Типы шины команд: `Request`, реестр команд, `Envelope`, `Caller`, `Reply`, `CommandMeta`, `CoreEvent`, `ErrorCode`, `UserMessage`, трейт `CommandBus` (§4). Трейт `Clock`. Типы шифрования профилей без ввода-вывода: `StorageMode`, `SealState`, `PasswordTicket` и прочее по 09 §14.4. Константы `app_id::GITHUB_REPO` и `app_id::APP_ID` (§2.1, спецификация 08 §7.1) | — | `serde`, `serde_json`, `uuid`, `thiserror`, `zeroize`, `tokio` только с фичей `sync` |
| `hp-platform` | Платформенный код. Запуск процессов (§3.2), Job Objects (§3.3), личность процесса (PID, время создания, путь образа), обход дерева процессов, защищённые named pipe и UDS (§7.1), блокировка единственного экземпляра, `AppPaths` (пути по спецификации 08), keychain (спецификация 08), `AttachConsole` для CLI, окно фатальной ошибки до старта GUI, состояние Smart App Control. Для шифрования профилей: `fs::{create_private_dir, rename_durable, set_not_indexed, free_space, volume_caps, cloud_sync_root}`, `mem::available_physical`, `wer::no_heap_in_reports` (§11.3), `shutdown::{HiddenWindow, block_reason}` (§9.7), `winfsp::detect`, путь `mnt\` и остальное по 09 §14.4. **Единственный крейт с `unsafe`** | `hp-domain` | `windows` 0.101.0, `sysinfo` 0.40.5, `tokio` |
| `hp-crypto` | Криптопримитивы всего проекта: Argon2id, конверт ключа, обёртка ключей, потоковое AEAD-шифрование архивов, правила пароля, обнуление ключей (главный документ §6.2, 09 §14.2). Без `unsafe`, без ввода-вывода, кроме `Read` и `Write`, без знания о профилях. `CryptoError` не реализует `HasErrorCode`: код ему назначают `hp-core`, `hp-store` и `hp-memfs`, когда заворачивают ошибку с контекстом (§11.1) | — | по 09 §14.1 |
| `hp-ipc` | Транспорт между процессами: кадрирование, JSON-RPC 2.0, корреляция запросов, тайм-ауты, рукопожатие и версии. Схемы трёх протоколов: воркера (`hp_ipc::worker`), канала управления приложением (`hp_ipc::control`) и процесса `memfs` (`hp_ipc::memfs`, 09 §8.7) | `hp-domain`, `hp-platform` | `tokio` (`net`, `io-util`, `time`), `tokio-util` (`codec`), `bytes`, `serde_json` |
| `hp-store` | SQLite, миграции, актор записи, хранилище секретов (спецификация 08), таблицы шифрования профилей (09 §5.1, §14.4) | `hp-domain`, `hp-platform`, `hp-crypto` | `rusqlite` (`bundled`), по спецификации 08 |
| `hp-fingerprint` | Модель идентичности, сэмплер, правила согласованности, гео (спецификация 04) | `hp-domain` | по спецификации 04 |
| `hp-engines` | Контракт адаптера движка, адаптеры AliasMode и Camoucat, менеджер пакетов движков (спецификация 02). Адаптер строит `LaunchPlan`: программу, аргументы, окружение, файлы для записи, нужен ли канал автоматизации, как ждать готовности. План выполняет исполнитель `EngineRunner` этого крейта через `hp_platform::spawn` по команде `hp-core` (02 §3.4); запись сеанса в файл состояния до и после `spawn` делает `hp-core` (§5.3) | `hp-domain`, `hp-fingerprint`, `hp-platform` | по спецификации 02 |
| `hp-net` | Код воркера (§6, спецификация 03): вход SOCKS5, исходящие протоколы, DNS, проверки, сайдкары. Точка входа `hp_net::run_worker(bootstrap) -> WorkerExit` | `hp-domain`, `hp-ipc`, `hp-platform` | по спецификации 03 |
| `hp-net-client` | Сторона приложения: запуск воркера, передача bootstrap, подключение, типизированные вызовы, heartbeat, подхват (§6, §7) | `hp-domain`, `hp-ipc`, `hp-platform` | `tokio` |
| `hp-memfs` | Код процесса `memfs` (09 §8, §14.3): файловая система в памяти на WinFsp, загрузка и запечатывание архива, канал `hp.memfs`. Точка входа `hp_memfs::run(args) -> ExitCode`. На macOS и Linux заглушка. Базу не трогает | `hp-domain`, `hp-crypto`, `hp-ipc`, `hp-platform` | `winfsp_wrs` 0.4.1 (только `cfg(windows)`), `parking_lot`, `tokio` |
| `hp-extensions` | Загрузка, проверка и раскладка расширений (спецификация 05) | `hp-domain`, `hp-platform` | по спецификации 05 |
| `hp-automation` | Свой CDP-клиент и свой Juggler-клиент поверх готовых pipe-концов от `hp-platform`, общий API страницы (спецификация 06) | `hp-domain`, `hp-platform` | `tokio`, `serde_json` |
| `hp-mcp` | MCP-сервер на rmcp поверх трейта `CommandBus` из `hp-domain`, мост `hiddenpool mcp` (спецификация 06). Про `hp-core` ничего не знает | `hp-domain`, `hp-ipc`, `hp-platform` | `rmcp` 3.13.0 |
| `hp-core` | Сервисы, реализация шины команд, операции, лимиты, события, супервизор процессов (профили, воркеры, браузеры, `memfs`), файл состояния, реестр портов, обновления, запуск MCP-сервера. Модуль `seal`: ключи сеанса, открытие и запечатывание, восстановление, билеты пароля, клиент `memfs` (§5.7, 09 §14.4) | все крейты выше, кроме `hp-net` и `hp-memfs` | `tokio` (`full`), `tokio-util` |
| `hp-ui` | Обёртки над gpui-component, дизайн-токены, темы, иконки (спецификация 07). Остальной интерфейс к gpui-component напрямую не обращается | `hp-domain` | `gpui` =0.3.0, gpui-kit (§2.4) |
| `hp-app` | Бинарник `hiddenpool`. Разбор аргументов, подкоманды, tokio runtime, окна и экраны, модели GPUI, мост к ядру (§10), трей, i18n. `anyhow` разрешён только здесь. `build.rs` вызывает `winfsp_wrs_build::build()` (отложенная загрузка DLL WinFsp, 09 §8.2) | все | `clap` 4, `anyhow` 1, `gpui`, `tray-icon` 0.28.0, `rust-i18n` 4.2.4, `rfd` 0.18.0 |

Ребро `hp-ui → hp-core` в главном документе разрешено, но в v1 не используется: компонентам достаточно типов из `hp-domain`. Экраны и модели живут в `hp-app`, как и сказано в §6.2 главного документа.

Шина команд должна быть ниже `hp-mcp`: в главном документе `hp-core` зависит от `hp-mcp`, значит `hp-mcp` не может зависеть от `hp-core`. Поэтому типы команд, событий и трейт `CommandBus` лежат в `hp-domain` (так и записано в главном документе §6.2: это типы без ввода-вывода, `tokio` только с фичей `sync`). `hp-core` реализует трейт и передаёт `Arc<dyn CommandBus>` в `hp-mcp` при запуске сервера. По той же схеме `hp-core` сам запускает клиенты автоматизации, загрузчик расширений и адаптеры движков (решение исполнителя спецификации: иначе граф главного документа не замкнуть без цикла).

Ветка шифрования повторяет граф главного документа §6.2: `hp-memfs → hp-crypto`, `hp-core → hp-crypto`, `hp-store → hp-crypto`. `hp-core` не зависит от `hp-memfs`: с процессом `memfs` он говорит только по каналу `hp.memfs`, схема которого лежит в `hp-ipc`. Базу правит только приложение (09 §14.4). Если режим «в памяти» не прошёл спайк M0 (главный документ §18), в v1 нет крейта `hp-memfs`, подкоманды `memfs`, зависимости `winfsp_wrs` и вызова в `build.rs` (09 §8).

Подкоманды `hp-app` сопоставлены с крейтами так:

| Запуск | Что вызывает |
|---|---|
| `hiddenpool` (без подкоманды), флаги `--background`, `--data-dir <dir>` | GUI: `hp-app` + `hp-core`. С `--background` окно не показывается, только трей (§9.6). `--data-dir` задаёт корень данных (08 §1.3) |
| `hiddenpool net-worker --worker <uuid> --route <uuid>` | `hp_net::run_worker`. Конфигурация и секреты приходят через stdin (§7.7) |
| `hiddenpool memfs --profile <uuid>` | `hp_memfs::run`. Ключи данных и параметры тома приходят через stdin (§7.7, 09 §8.7) |
| `hiddenpool memfs --probe` | `hp_memfs::run`: проба WinFsp, короткий инструмент (09 §8.8) |
| `hiddenpool mcp [опции по спецификации 06]` | `hp_mcp::bridge::run_stdio` |
| `hiddenpool cli <команда> [--json '<параметры>'] [--wait] [--yes]`, `hiddenpool cli --list` | Клиент канала управления (§7.8) |
| `hiddenpool instance-status`, `uninstall-cleanup`, `rollback-apply` | Служебные подкоманды установщика, удаления и отката обновления (08 §1.5, §6, §7.7). GUI и ядро не поднимают |

**Воркер в отдельном бинарнике (запасной путь, главный документ §9).** Воркер — подкоманда того же `hiddenpool.exe`. Если версии `libsqlite3-sys` у `arti-client` (arti хранит каталог Tor в SQLite) и у `rusqlite` из `hp-store` разойдутся, воркер выносится в отдельный бинарник `hiddenpool-net.exe` с той же точкой входа `hp_net::run_worker` и теми же аргументами. Меняются только `program` при запуске (§6.2) и имя образа при поиске сирот (§8.3). Протокол, bootstrap, Job, подхват и шлюз обновления (§9.5: exe воркера так же заблокирован, пока воркер работает) остаются прежними. Оговорка: cargo допускает в одном графе разрешения только один пакет с `links = "sqlite3"`, а граф у всего workspace общий. Поэтому `hiddenpool-net.exe` собирается из отдельного workspace со своим `Cargo.lock`, крейты `hp-net`, `hp-ipc`, `hp-domain` и `hp-platform` подключаются по путям. Проверить на спайке M0 сборкой с `arti-client` (`cargo tree -i libsqlite3-sys`; главный документ §9, 03 §17 п. 8).

### 2.3 Проверка графа зависимостей

Правила проверяются тестом `crates/hp-app/tests/dependency_rules.rs`. Тест читает `cargo metadata --format-version 1` и сверяет прямые зависимости каждого члена workspace с матрицей из таблицы §2.2. Кроме того, он следит за тем, где подключены внешние крейты:

| Внешний крейт | Где разрешён напрямую |
|---|---|
| `windows`, `windows-sys` | только `hp-platform` |
| `gpui`, `gpui_platform`, gpui-kit | `hp-ui`, `hp-app` |
| `tray-icon`, `rfd`, `rust-i18n`, `anyhow`, `clap` | `hp-app` (у `hp-ui` свой `rust-i18n`, если это потребуется gpui-kit) |
| `rusqlite` | `hp-store`; `hp-engines` перешифровывает им куки AliasMode |
| `rmcp` | `hp-mcp` |
| `sysinfo` | `hp-platform` |
| `argon2`, `aes-gcm`, `aead-stream`, `hkdf`, `secrecy`, `tar`, `unicode-normalization`, `zxcvbn` | `hp-crypto` (секреты и экспорт 08 вызывают его, а не эти крейты, 09 §14.2) |
| `winfsp_wrs`, `winfsp_wrs_sys` | `hp-memfs`, только `cfg(windows)` |
| `winfsp_wrs_build` | `[build-dependencies]` `hp-app` |

Тест вызывает `cargo` как внешний процесс. Это единственное место вне `hp-platform`, где разрешён `std::process::Command`, и в нём стоит `#[allow(clippy::disallowed_methods, reason = "...")]`.

### 2.4 Внешние зависимости workspace

Ниже версии, проверенные в исследованиях на 2026-12-13. У строк без проверенной версии указана мажорная линия. Точную версию фиксирует `Cargo.lock` при старте M1. Обновления делаются по одной зависимости, отдельными коммитами.

| Крейт | Версия | Где | Источник |
|---|---|---|---|
| `tokio` | 1 | всюду, кроме `hp-domain` (там только `sync`) | 04 §14.2 |
| `tokio-util` | 0.7 | `hp-ipc`, `hp-core`, `hp-net` (`CancellationToken`, `codec`) | 04 §14.2 |
| `gpui`, `gpui_platform` | =0.3.0 | `hp-ui`, `hp-app` | 05 §12 |
| gpui-kit (`gpui-component`, `gpui-base`, `gpui-kit-assets`) | первая опубликованная версия на официальном `gpui =0.3.x` (ожидается 0.14). До её выхода git-зависимость на конкретный коммит | `hp-ui` | 05, проверка фактов, п. 1 |
| `tray-icon` | 0.28.0 | `hp-app` | 05 §12 |
| `rfd` | 0.18.0 | `hp-app` | 05 §12 |
| `rust-i18n` | 4.2.4 | `hp-app` | 05 §12 |
| `async-compat` | 0.2.7 | `hp-app`, только если будущему tokio нужен реактор на исполнителе GPUI (§10.2) | 05 §3.6 |
| `rmcp` | 3.13.0 | `hp-mcp` | 06 |
| `windows` | 0.101.0 | `hp-platform` | 02 §11.4 |
| `sysinfo` | 0.40.5 | `hp-platform` | 02 §11.4 |
| `subtle` | 2.6.1 | `hp-ipc` (сравнение ключа сеанса) | 06, проверка фактов |
| `serde`, `serde_json` | 1 | всюду | — |
| `thiserror` | 2 | все библиотечные крейты | — |
| `anyhow` | 1 | только `hp-app` | главный документ §16 |
| `tracing` | 0.1 | всюду | главный документ §16 |
| `tracing-subscriber` (`env-filter`, `fmt`) | 0.3 | `hp-app`, `hp-net`, `hp-memfs` | — |
| `tracing-appender` | 0.2 | `hp-app`, `hp-net`, `hp-memfs` | — |
| `uuid` (`v4`, `v7`, `serde`) | 1 | `hp-domain` | — |
| `zeroize` | 1 | `hp-domain`, `hp-crypto`, `hp-memfs` | 09 §14.1 |
| `clap` (`derive`) | 4 | `hp-app` | — |
| `bytes` | 1 | `hp-ipc` | — |
| `sha2` | 0.11.3 | `hp-ipc` (хэш имени экземпляра), `hp-engines`, `hp-crypto` | 02 §11.2 |
| Крейты шифрования (`argon2`, `aes-gcm`, `aead-stream`, `hkdf`, `secrecy`, `getrandom`, `tar`, `unicode-normalization`, `zxcvbn`) | версии по 09 §14.1, через `=` | `hp-crypto` | 09 §14.1 |
| `winfsp_wrs`, `winfsp_wrs_sys`, `winfsp_wrs_build` | =0.4.1 | `hp-memfs`, `build.rs` `hp-app`; только `cfg(windows)` | 09 §8.2 |
| `parking_lot` | 0.13.0 | `hp-memfs` | 09 §14.1 |

### 2.5 Toolchain, форматирование, линтеры, cargo-deny

**`rust-toolchain.toml`.** `channel` равен точной стабильной версии на момент старта M1 (по исследованию 02 на 2026-12-13 это 1.100.1), `components = ["rustfmt", "clippy"]`, `targets = ["x86_64-pc-windows-msvc"]`. Версию поднимают раз в месяц отдельным PR вместе с GPUI (главный документ §18). Нужна именно MSVC: GPUI на Windows с GNU-тулчейном не собирается (05 §3.2).

**`rustfmt.toml`** (только стабильные опции):

```toml
edition = "2024"
style_edition = "2024"
max_width = 100
newline_style = "Unix"
use_field_init_shorthand = true
```

**`[workspace.lints]` в корневом `Cargo.toml`.** Каждый крейт подключает их строкой `[lints] workspace = true`.

```toml
[workspace.lints.rust]
unsafe_code = "deny"               # hp-platform снимает запрет точечно (см. ниже)
unsafe_op_in_unsafe_fn = "deny"
unused_must_use = "deny"
missing_debug_implementations = "warn"

[workspace.lints.clippy]
pedantic = { level = "warn", priority = -1 }
# осознанные исключения из pedantic
module_name_repetitions = "allow"
missing_errors_doc = "allow"
missing_panics_doc = "allow"
must_use_candidate = "allow"
similar_names = "allow"
# запреты из группы restriction
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
unreachable = "deny"
todo = "deny"
unimplemented = "deny"
dbg_macro = "deny"
print_stdout = "deny"
print_stderr = "deny"
exit = "deny"
mem_forget = "deny"
undocumented_unsafe_blocks = "deny"
allow_attributes_without_reason = "deny"
disallowed_methods = "deny"
```

Почему сделаны эти исключения:

| Исключение | Причина |
|---|---|
| `module_name_repetitions` | Имена вида `profile::ProfileId` в предметной области нормальны |
| `missing_errors_doc` | У каждого крейта свой `thiserror`-enum, варианты документированы на самом типе ошибки. Повторять их в каждом `# Errors` значит дублировать |
| `missing_panics_doc` | Паник в рабочем коде нет: их запрещают `unwrap_used`, `expect_used`, `panic` и `unreachable` |
| `must_use_candidate` | Даёт шум на каждом геттере. Нужные `#[must_use]` ставятся руками, а `unused_must_use` переведён в deny |
| `similar_names` | Пары вида `rx`/`tx` и `up_bytes`/`down_bytes` нормальны |

`unsafe` в `hp-platform`: модули `sys::windows` и `sys::unix` помечены `#[allow(unsafe_code, reason = "FFI к ОС")]`. Каждый блок `unsafe` предваряет комментарий `// SAFETY:`, его наличие требует `undocumented_unsafe_blocks`. У каждой функции с `unsafe` внутри есть тест (главный документ §16).

**`clippy.toml`:**

```toml
allow-unwrap-in-tests = true
allow-expect-in-tests = true
allow-dbg-in-tests = true
allow-print-in-tests = true
too-many-lines-threshold = 150
disallowed-methods = [
  { path = "std::process::Command::new", reason = "дочерние процессы запускаются только через hp_platform::process::spawn (§3.2)" },
  { path = "tokio::process::Command::new", reason = "то же" },
  { path = "std::env::set_var", reason = "глобальное изменяемое состояние; окружение ребёнка задаётся в SpawnSpec" },
  { path = "std::env::remove_var", reason = "то же" },
  { path = "tokio::runtime::Handle::block_on", reason = "блокирует поток; в UI запрещено (§10.4)" },
]
```

В крейте, где путь из списка не разрешается (например, `tokio::runtime` в `hp-domain`, у которого включена только фича `sync`), clippy может предупредить о недействительном пути. Под `-D warnings` такое предупреждение уронит CI. Это нужно проверить на версии clippy при старте M1. Если предупреждение появится, у записи ставится `allow-invalid = true`, если версия clippy поддерживает этот ключ, иначе запись переносится в `#![...]`-атрибуты нужных крейтов.

`tokio::runtime::Runtime::block_on` разрешён только в `hp-app/src/main.rs` для подкоманд `net-worker`, `memfs`, `mcp` и `cli`, через `#[allow(..., reason)]` на функции.

**`deny.toml`** (cargo-deny, версия закрепляется в CI):

```toml
[graph]
targets = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin", "x86_64-unknown-linux-gnu"]

[advisories]
version = 2
yanked = "deny"
ignore = []   # каждое исключение: id, причина, дата пересмотра в комментарии

[licenses]
version = 2
confidence-threshold = 0.93
allow = [
  "MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause",
  "ISC", "0BSD", "Zlib", "Unicode-3.0", "MPL-2.0", "CC0-1.0", "Unlicense", "BSL-1.0",
  "CDLA-Permissive-2.0",
]
# GPL-*, LGPL-*, AGPL-* и SSPL в allow нет, значит запрещены.
# Так ловится, например, фича arti `hs-pow-full` (LGPL, 04 §10.8).

[bans]
multiple-versions = "warn"   # deny нереален с деревом GPUI; дубликаты разбираются при ежемесячном обновлении
wildcards = "deny"
deny = [
  { crate = "socks5-impl" },        # GPL-3.0-or-later (04, проверка фактов)
  { crate = "pxsolver-camoufox" },  # AGPL-3.0-or-later (03 §5.1)
  { crate = "winfsp" },             # GPL-3.0 без исключения; берём MIT-крейт winfsp_wrs (09 §8.2)
  { crate = "winfsp-sys" },         # то же
]

[sources]
unknown-registry = "deny"
unknown-git = "deny"
allow-git = ["https://github.com/longbridge/gpui-kit"]   # только до выхода gpui-kit на официальном gpui
```

`MPL-2.0` в списке разрешённых нужен потому, что в него попадают транзитивные зависимости вроде `option-ext` (через `directories`). Новая лицензия добавляется в `allow` только через ревью, с комментарием, какой крейт её принёс.

**Шлюзы CI** (Windows x64, каждый PR). В M9 их пять: формат, `clippy` с тестовыми возможностями и без них, тесты, `cargo deny`, лицензии (`cargo about`). WinFsp не ставится: режима «в памяти» нет. Перед сборкой на раннер ставится WinFsp 2.2 из MSI: `build.rs` у `winfsp_wrs_build` читает путь установки из реестра (09 §8.2); если режим «в памяти» не вошёл в v1, шага нет. Затем `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo deny check`, проверка актуальности `THIRD_PARTY_LICENSES` (спецификация 08). Смоук-тесты реальных движков описаны в спецификации 02.

### 2.6 Правила кода, которые касаются архитектуры

- **Нет глобального изменяемого состояния.** Нет `static mut`, нет `static` с `Mutex` или `RwLock`, нет `lazy_static`. Зависимости передаются явно, через конструкторы и структуры `*Deps`. Есть два исключения, и оба навязаны библиотеками. Первое: глобальный подписчик `tracing`, его ставит `hp-app` один раз в `main`. Второе: `Global` в GPUI (§10.1). Это состояние приложения GPUI, его передают через контекст, а внутри лежат только неизменяемые хэндлы.
- **Время и ОС за трейтами.** `Clock` (в `hp-domain`), `ProcessApi` и `PortProbe` (в `hp-platform`), `WorkerApi` (в `hp-net-client`), `EngineApi` (в `hp-engines`). В тестах ядро получает фейки этих трейтов, без настоящих процессов.
- **Акторы вместо разделяемых структур.** Изменяемое состояние ядра принадлежит одной задаче tokio. Остальные общаются с ней через ограниченные `mpsc`-каналы (ёмкость 64) и `oneshot` для ответа (§5.6).
- **Блокирующая работа** (хэши, распаковка, чтение больших файлов, Argon2id, шифрование и расшифровка архивов профилей) идёт только в `tokio::task::spawn_blocking` или на выделенном потоке актора хранилища.
- **Без прав администратора и без драйверов** (главный документ §3). Приложение не просит повышения прав (манифест `asInvoker`, 08 §6.6), не ставит драйверы, службы и TUN-адаптеры. Единственное исключение необязательное: драйвер WinFsp для режима «в памяти». Его один раз ставит сам пользователь, приложение только проверяет, что он есть (`hp_platform::winfsp::detect`, 09 §8.8), и никогда не ставит и не обновляет его.
- **Комментарии в коде, doc-комментарии и сообщения коммитов пишутся на английском.** Проект открытый, публикуется на GitHub. Тексты интерфейса локализованы (ru, en). Спецификации написаны на русском (решение исполнителя спецификации: так код могут читать внешние участники).
- **Платформенный код только в `hp-platform`.** В остальных крейтах нет `cfg(windows)`, кроме выбора путей в тестах.

---

## 3. Модель процессов

### 3.1 Обзор

```
hiddenpool.exe  (GUI + hp-core + MCP-сервер; сервер каналов -ctl и -mcp)
 ├── hiddenpool.exe net-worker --worker W --route R   ← один на маршрут в работе; свой Job, без KILL_ON_JOB_CLOSE
 │     │  (воркер — сервер pipe -w-W; приложение — клиент)
 │     └── [вложенный Job воркера с KILL_ON_JOB_CLOSE]
 │           ├── xray.exe / hysteria.exe               ← сайдкары; конфиг: stdin (xray), одноразовый pipe (hysteria), §7.7
 │           └── lyrebird.exe                          ← запускает arti внутри воркера
 ├── chrome.exe (AliasMode) / camoucat.exe            ← один на запущенный профиль; свой Job, без KILL_ON_JOB_CLOSE
 │     └── дочерние процессы движка (рендереры, GPU, content)
 ├── hiddenpool.exe memfs --profile P                 ← один на открытый зашифрованный профиль «в памяти»; свой Job, без KILL_ON_JOB_CLOSE
 │        (memfs — сервер pipe -m-P; ключи через stdin; браузер профиля работает на его томе)
 └── короткие инструменты: --fingerprint-explain, проба GPU Camoucat, пробный запуск
       движка после установки (02 §5.12), memfs --probe, пустой том самопроверки
                                                     ← общий Job «tools» с KILL_ON_JOB_CLOSE

Вне дерева приложения:
 hiddenpool.exe mcp   ← запускает MCP-клиент; клиент канала -mcp
 hiddenpool.exe cli   ← запускает пользователь; клиент канала -ctl
```

| Процесс | Сколько | Кто запускает | Живёт до | Переживает падение приложения | Job | Канал с приложением |
|---|---|---|---|---|---|---|
| Приложение | 1 на каталог данных (§9.2) | пользователь, MCP-мост (§9.6) | «Выйти» | — | свой не создаёт | — |
| Воркер | 1 на маршрут в работе | приложение | `shutdown` или самозавершение (§6.4) | да | свой, без `KILL_ON_JOB_CLOSE`, хэндл у приложения | named pipe, сервер в воркере (§7) |
| Сайдкар | по протоколу маршрута | воркер (lyrebird запускает arti) | смерть воркера | нет: умирает вместе с воркером | вложенный Job воркера с `KILL_ON_JOB_CLOSE`, хэндл у воркера | конфиг через stdin (Xray) или путь одноразового pipe (hysteria, §7.7); stdout и stderr в лог воркера |
| Браузер, обычный режим | 1 на запущенный профиль | приложение | закрытие окна или «Остановить» | да | свой, без `KILL_ON_JOB_CLOSE`, хэндл у приложения | нет; stdout и stderr в лог профиля |
| Браузер, управляемый режим | то же | приложение | то же | **нет**: движок закрывается сам при разрыве pipe (§3.4) | то же | pipe автоматизации (CRT fd 3/4) |
| `memfs` | 1 на открытый зашифрованный профиль в режиме «в памяти» | приложение | `sealed` или `discard` после остановки браузера (09 §8.7) | **да**: держит открытые данные и сам запечатывает профиль, когда браузер выйдет (09 §8.7 п. 5) | свой, без `KILL_ON_JOB_CLOSE`, хэндл у приложения | stdin (ключи, §7.7); named pipe, сервер в `memfs` (`proto = "hp.memfs"`) |
| Короткий инструмент | по запросу | приложение | несколько секунд; пустой том самопроверки — до конца самопроверки | нет | общий «tools», `KILL_ON_JOB_CLOSE` | stdout; у тома самопроверки pipe `-m-…-s` |
| `hiddenpool mcp` | 1 на сессию MCP-клиента | MCP-клиент | жизнь клиента | не связан | не наш | pipe `-mcp` |
| `hiddenpool cli` | 1 на вызов | пользователь | конец команды | не связан | не наш | pipe `-ctl` |

Arti (Tor) работает внутри воркера, отдельного процесса у него нет (04 §10.8).

У зашифрованного профиля в режиме «на диске» своего процесса нет: открытием и запечатыванием рабочей копии занимается приложение (§5.7). Процесс `memfs` появляется только в режиме «в памяти». Если этот режим не прошёл спайк M0, `memfs` в v1 нет вовсе, а с ним канала `-m-`, списка `memfs` в файле состояния и пробы WinFsp (главный документ §18, 09 §8).

### 3.2 Запуск дочерних процессов на Windows (`hp_platform::process`)

**Задача.** Дочерний процесс должен наследовать только свои хэндлы. Иначе при параллельном запуске второй браузер получит pipe или конфиг первого (00-gaps C4, C4b). В stable Rust `std::process::Command` на Windows наследует все наследуемые хэндлы процесса, а ограничивающие методы (`raw_attribute`, `inherit_handles`) есть только в nightly (02 §11.5, проверка фактов). Поэтому **все** дочерние процессы приложения и воркера запускаются одной функцией `hp_platform::process::spawn` через прямой `CreateProcessW`. `std::process::Command` и `tokio::process::Command` запрещены линтером (§2.5).

**Решение конфликта C4 одним механизмом (решение исполнителя спецификации).** Pipe автоматизации передаётся обоим движкам одинаково: как CRT-дескрипторы 3 и 4 через `STARTUPINFO.lpReserved2`, плюс явный список наследуемых хэндлов `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`. Так на Windows делает Playwright через libuv и для Chromium, и для Firefox, то есть путь проверен массовым использованием. Факты такие:
- Camoucat. Патченный `wmain` сам выставляет `PW_PIPE_READ` и `PW_PIPE_WRITE` из `_get_osfhandle(3/4)`, если их нет. Launcher-процесс Firefox всегда передаёт `_get_osfhandle(3/4)` в браузерный процесс (03 §5.2, проверка фактов). Отсюда два правила: `PW_PIPE_*` мы **не выставляем** и вычищаем из окружения ребёнка, иначе `wmain` возьмёт чужие значения. Вариант «выставить `PW_PIPE_*` самим» из 06 §C2 отвергнут: launcher всё равно читает fd 3/4.
- AliasMode (Chromium). `devtools_pipe_handler.cc` берёт хэндлы через `_get_osfhandle(3/4)` (Chromium main, проверено 2026-12-13). Ключ `--remote-debugging-io-pipes=<in>,<out>` (06, проверка фактов) оставлен запасным путём: на него переходим, только если спайк M0 покажет, что `lpReserved2` с AliasMode не работает. Проверить на спайке M0.
- `--remote-debugging-io-pipes` не делает `std::process::Command` пригодным: без списка хэндлов утечка C4b остаётся. Поэтому вывод 06 «хватит `std::process::Command`» не принят.

**Описание запуска:**

```rust
pub struct SpawnSpec {
    pub program: PathBuf,                 // абсолютный путь; поиск по PATH не используется
    pub args: Vec<OsString>,
    pub env: EnvSpec,                     // Inherit { remove: Vec<OsString>, set: Vec<(OsString, OsString)> } | Exact(Vec<...>)
    pub cwd: Option<PathBuf>,
    pub stdin: StdioSpec,                 // Null | Pipe | File { path, append: bool }
    pub stdout: StdioSpec,
    pub stderr: StdioSpec,
    pub automation_pipe: bool,            // true: создать пару pipe и отдать ребёнку как CRT fd 3/4
    pub job: JobSpec,                     // None (только запуск приложения мостом, §9.6) | Own { kill_on_close: bool } | Existing(JobRef)
    pub console: ConsoleSpec,             // NoWindow (консольные дети: воркер, сайдкары) | Default (GUI-движки)
}

pub struct ChildProcess {
    pub identity: ProcessIdentity,        // pid, creation_time (FILETIME, u64), image_path
    pub process: OwnedHandle,
    pub job: Option<JobObject>,
    pub stdin: Option<PipeWriter>,        // асинхронные концы tokio
    pub stdout: Option<PipeReader>,
    pub stderr: Option<PipeReader>,
    pub automation: Option<AutomationPipe>, // { to_child: PipeWriter, from_child: PipeReader }
}

pub async fn spawn(spec: SpawnSpec) -> Result<ChildProcess, SpawnError>;
```

**Алгоритм `spawn` на Windows:**

1. **Командная строка.** Аргументы квотируются по правилам `CommandLineToArgvW` (как в std). Для этого есть золотые тесты на пробелы, кавычки и обратные слэши. `lpApplicationName` равен абсолютному `program`, чтобы исключить подмену через порядок поиска.
2. **Окружение.** Блок UTF-16 с флагом `CREATE_UNICODE_ENVIRONMENT`, отсортированный без учёта регистра. При `Inherit` из окружения пользователя всегда удаляются `PW_PIPE_READ`, `PW_PIPE_WRITE`, все `CAMOU_*`, `CAMOUFOX_*` и `CAMOUCAT_*`, `HIDDENPOOL_*`, `RUST_LOG`, `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY` (в любом регистре). После этого добавляются переменные из `set`.
3. **Стандартные потоки.** `Null` открывает `NUL`. `File` открывается через `CreateFileW` (append, `FILE_SHARE_READ | FILE_SHARE_WRITE`). `Pipe` делается не анонимным pipe, а парой named pipe `\\.\pipe\hiddenpool-<inst>-io-<128 бит случайных hex>`: сторона родителя создаётся как сервер tokio (overlapped, `first_pipe_instance`, `reject_remote_clients`, DACL текущего пользователя, §7.1), сторона ребёнка открывается синхронно через `CreateFileW`. Анонимные pipe не поддерживают overlapped I/O, а родителю нужен асинхронный конец.
4. **Pipe автоматизации** (если `automation_pipe`). Две такие же пары: «ребёнок читает» (fd 3) и «ребёнок пишет» (fd 4).
5. Все хэндлы стороны ребёнка создаются **ненаследуемыми**. Прямо перед `CreateProcessW` на них ставится `HANDLE_FLAG_INHERIT` через `SetHandleInformation`.
6. **Блок `lpReserved2`** (только при `automation_pipe`), раскладка как у libuv. Сначала `int32` со значением 5, затем 5 байт флагов, затем 5 значений `HANDLE` (по 8 байт на x64), всё без выравнивания. Записи 0–2 повторяют `hStdInput`, `hStdOutput` и `hStdError`. Флаги: `FOPEN` (0x01), для pipe ещё `FPIPE` (0x08), для `NUL` ещё `FDEV` (0x40). Записи 3 и 4 содержат концы pipe автоматизации с флагами `FOPEN | FPIPE`. Раскладку проверяет золотой тест побайтно.
7. **Список атрибутов.** `InitializeProcThreadAttributeList` на 2 атрибута. `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` содержит уникальные хэндлы стороны ребёнка: std-потоки и fd 3/4. Дубликаты убираются, потому что stdout и stderr могут указывать на один файл, а повтор в списке даёт `ERROR_INVALID_PARAMETER`. `PROC_THREAD_ATTRIBUTE_JOB_LIST` содержит Job процесса (§3.3), так ребёнок создаётся сразу в Job, без гонки «создан, ещё не назначен».
8. **`CreateProcessW`** с `bInheritHandles = TRUE` при непустом списке (иначе `FALSE`). Флаги: `EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT`, `CREATE_NO_WINDOW` при `ConsoleSpec::NoWindow`, и `CREATE_BREAKAWAY_FROM_JOB`, если приложение само в чужом Job, который разрешает выход (§3.3). В `STARTUPINFOEXW` стоит `STARTF_USESTDHANDLES`, а при `automation_pipe` ещё `cbReserved2`/`lpReserved2`.
9. Хэндл потока закрывается. Хэндл процесса остаётся. Время создания берётся через `GetProcessTimes`, путь образа через `QueryFullProcessImageNameW`.
10. Хэндлы стороны ребёнка **сразу закрываются в родителе**. Иначе EOF на pipe не наступит, а окно, в котором они наследуемы, растянется.
11. При ошибке на любом шаге всё созданное закрывается. Код ошибки сопоставляется с вариантом `SpawnError`:

| `GetLastError` | `SpawnError` | Код для пользователя (§11.2) |
|---|---|---|
| 2, 3 (`FILE_NOT_FOUND`, `PATH_NOT_FOUND`) | `ProgramNotFound` | `ENGINE_NOT_INSTALLED` или `INSTALL_DAMAGED` |
| 193 (`BAD_EXE_FORMAT`) | `BadExecutable` | `INSTALL_DAMAGED` |
| 577 (`INVALID_IMAGE_HASH`) | `BlockedByCodeIntegrity` | `ENGINE_BLOCKED_BY_OS` (Smart App Control или WDAC; проверить на спайке M0) |
| 225, 226 (`VIRUS_INFECTED`, `VIRUS_DELETED`) | `BlockedByAntivirus` | `ENGINE_BLOCKED_BY_OS` |
| 5 (`ACCESS_DENIED`) | `AccessDenied` | `ENGINE_BLOCKED_BY_OS` с подсказкой про антивирус |
| остальные | `Os(code)` | `INTERNAL` |

**Остаточный риск и как он закрыт.** Хэндлы ребёнка наследуемы только между шагами 5 и 10, то есть микросекунды. Чужой код в процессе мог бы за это время запустить процесс через `std::process::Command`, и тот унаследовал бы их. Наш код так сделать не может, это запрещено линтером. Сторонние крейты в приложении процессов не запускают: GPUI открывает ссылки через `ShellExecuteW`. Если новая зависимость начнёт запускать процессы, это ловит ревью зависимостей при обновлении. В воркере arti запускает lyrebird через std, поэтому воркер при старте снимает флаг наследования со своих std-хэндлов, а stdin закрывает после чтения bootstrap (§6.2). Других наследуемых хэндлов у воркера нет. Процесс `memfs` дочерних процессов не запускает, его stdin с ключами закрывается сразу после чтения (09 §8.7).

**Прочие функции `hp_platform::process`:**
- `ProcessIdentity::probe(&self) -> Probe::{Alive(OwnedHandle), Dead, Reused}` открывает процесс по PID с `PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE | PROCESS_TERMINATE` и сравнивает время создания и путь образа.
- `wait_exit(&OwnedHandle) -> impl Future<Output = ExitStatus>` ждёт выхода через `RegisterWaitForSingleObject` и `oneshot`.
- `request_close(pids: &[u32])` посылает `WM_CLOSE` видимым окнам верхнего уровня этих процессов (`EnumWindows` + `GetWindowThreadProcessId`).
- `job_pids(&JobObject)` (`JobObjectBasicProcessIdList`), `terminate_job(&JobObject, code)`, `job_memory(&JobObject)` для монитора.
- `process_tree(root: &ProcessIdentity) -> Vec<ProcessIdentity>` строится по снимку Toolhelp32. Процесс попадает в дерево, только если цепочка родителей ведёт к корню и он создан не раньше своего родителя (защита от повторно использованного PID). Нужна для сеансов, подхваченных без Job (§3.3).
- `find_processes_under(dir: &Path) -> Vec<(ProcessIdentity, Vec<OsString>)>` через `sysinfo` 0.40.5 (путь образа и командная строка). Используется для поиска сирот (§8.3).

### 3.3 Job Objects

| Что | Job | `KILL_ON_JOB_CLOSE` | Кто держит хэндл | Зачем |
|---|---|---|---|---|
| Браузер | свой на сеанс | **нет** | приложение | Убить всё дерево при остановке (`TerminateJobObject`), включая зависшие content-процессы (03 §6.2). Получить список процессов для `WM_CLOSE` и память для монитора. Без `KILL_ON_JOB_CLOSE`, потому что браузер должен пережить падение приложения (главный документ §6.1) |
| Воркер | свой на процесс | **нет** | приложение | Убить зависший воркер. Воркер переживает падение приложения |
| Сайдкары | вложенный Job воркера (ниже) | **да** | воркер | Умирают вместе с воркером (04 §14.1) |
| `memfs` | свой на процесс | **нет** | приложение | Получить PID и память для монитора. Убивать `memfs` приложение не должно никогда: с ним пропадают изменения за запуск (09 §8.7 п. 7). Он переживает падение приложения и сам запечатывает профиль |
| Короткие инструменты | общий «tools» | **да** | приложение | Не переживают приложение. Сюда же `memfs --probe` и пустой том самопроверки (09 §8.7, §8.8): данных профиля в них нет |

Во всех Job **не** выставлены `JOB_OBJECT_LIMIT_BREAKAWAY_OK` и `JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK`: потомки не должны уходить из Job. Песочницы Chromium и Firefox создают свои Job для дочерних процессов. На Windows 8 и новее вложенные Job поддерживаются, но с нашими движками это нужно проверить на спайке M0. Если песочница не стартует внутри нашего Job, остаётся одна мера: `BREAKAWAY_OK` с последующим обходом дерева (`process_tree`) при остановке. На неё переходим только по результату спайка.

**Вложенный Job воркера.** Сразу после чтения bootstrap воркер создаёт Job `sidecars` с `KILL_ON_JOB_CLOSE` и помещает в него себя (`AssignProcessToJobObject(job, GetCurrentProcess())`). Новый пустой Job становится вложенным в Job, который создало приложение. Все дочерние процессы воркера попадают в оба Job. Это касается и lyrebird, которого arti запускает своим кодом, мимо `hp_platform::spawn`. Когда воркер завершается или падает, последний хэндл `sidecars` закрывается, и ОС убивает сайдкары. Само назначение работает на Windows 8 и новее; проверить на спайке M0 вместе с остальными Job.

**Если приложение само в чужом Job.** Так бывает при запуске из IDE, некоторых терминалов или `cargo run`. При старте `hp-platform` вызывает `IsProcessInJob(GetCurrentProcess(), NULL)`, а затем `QueryInformationJobObject(NULL, JobObjectExtendedLimitInformation)`.
- Чужой Job разрешает выход (`BREAKAWAY_OK`): браузеры и воркеры создаются с `CREATE_BREAKAWAY_FROM_JOB`. Совместимость этого флага с `PROC_THREAD_ATTRIBUTE_JOB_LIST` проверить на спайке M0.
- Выход запрещён, и у чужого Job стоит `KILL_ON_JOB_CLOSE`: в лог пишется предупреждение, в настройках «Система» показывается строка «Браузеры не переживут закрытие программы, из которой запущен HiddenPool». Больше ничего не делается.

**Сеанс, подхваченный после падения, остаётся без Job.** Безымянный Job нельзя открыть заново. Даже именованный объект ядра пропадает из пространства имён, когда закрыт его последний хэндл, а процессы держат на Job только ссылку, не хэндл. Поэтому такой сеанс помечается `reattached = true` и останавливается так: `WM_CLOSE` процессам из `process_tree`, ожидание 10 с, затем `TerminateProcess` по всему дереву и итоговый проход `find_processes_under(<каталог профиля>)`. Память такого сеанса монитор показывает как сумму по дереву. Подхваченный `memfs` тоже остаётся без Job, но его не останавливают по дереву: он выходит сам после `sealed` или `discard` (§8.2).

### 3.4 Режимы запуска браузера и падение приложения

| Движок | Обычный режим | Управляемый режим | Что при разрыве канала |
|---|---|---|---|
| AliasMode | без `--remote-debugging-pipe` | `--remote-debugging-pipe`, CDP-клиент `hp-automation` | Chromium вызывает `ChromeDevToolsManagerDelegate::CloseBrowserSoon`, когда чтение из pipe обрывается (`chrome/browser/devtools/remote_debugging_server.cc`, `content/browser/devtools/devtools_pipe_handler.cc`, main, проверено 2026-12-13) |
| Camoucat | без `-juggler-pipe` | `-juggler-pipe`, Juggler-клиент `hp-automation` | Juggler вызывает `Browser.close` (03 §5.2) |

Отсюда правило главного документа (§5, §6.1). У обоих движков два режима, обычный (`normal`) и управляемый (`managed`). Режим запуска — настройка профиля `launch_mode` (колонка `profile.launch_mode`; в интерфейсе «Режим запуска: обычный / управляемый», по умолчанию обычный, 07-ui §3.9.7), запуск из интерфейса идёт в нём. MCP, запуская остановленный профиль, по умолчанию берёт `managed`, настройку профиля это не меняет (§4.2). Автоматизация страницы через MCP, импорт и экспорт cookies запущенного профиля (M9) и внешний CDP-адрес AliasMode работают только в управляемом режиме. Если такая операция приходит к профилю в обычном режиме, нужен перезапуск в управляемом (`profile_restart`, §4.2), а по запросу MCP — с подтверждением в окне (06 §5.1). Подтверждение нужно для смены режима в любую сторону: и в управляемый, и обратно в обычный (главный документ §6.1, 06 §8.1); перезапуск в том же режиме подтверждения не требует. У зашифрованного профиля такой перезапуск не перешифровывает рабочую копию (§5.7, 09 §7.2). Два режима нужны потому, что браузер с каналом по pipe не переживает падения приложения (таблица выше).

Самопроверка отпечатка (главный документ §10) перезапуска не требует. Она всегда идёт во временном экземпляре профиля в управляемом режиме, даже если профиль уже запущен в любом режиме (04-fingerprints §11.1): это обычный процесс браузера со своим Job, как у сеанса. У Camoucat управляемый режим сам немного меняет то, что видит страница, поэтому интерфейс говорит, что самопроверка не доказывает, как выглядит обычный режим (главный документ §10). У зашифрованного профиля временный экземпляр требует разблокировки и пишет только в `work.selfcheck-<8 hex>\` с узким DACL, а в режиме «в памяти» — на отдельный пустой том `memfs` (09 §6.4, §8.7).

Итог по падению приложения:
- браузеры в обычном режиме и все воркеры продолжают работать, трафик идёт через свои маршруты;
- браузеры в управляемом режиме закрываются сами за несколько секунд;
- сайдкары живут, пока жив их воркер;
- процессы `memfs` живут и, когда их браузер выйдет, сами запечатывают профиль (09 §8.7 п. 5);
- открытые рабочие копии зашифрованных профилей в режиме «на диске» остаются на диске. Если браузер к следующему старту вышел, старт запечатывает копию; если жив, профиль подхватывается и запечатывается при остановке (§8.2, 09 §7.5);
- после перезапуска приложение подхватывает живые процессы (§8).

### 3.5 Unix: macOS есть, Linux во втором этапе

**Как сделано на macOS** (`hp-platform/src/sys/macos`):
- Дети запускаются через `posix_spawn` со своим списком дескрипторов: остальные закрываются, даже если их открыла чужая библиотека. Ребёнок рождается уже в своей группе.
- Вместо Job группа процессов со сторожем: первый процесс группы ждёт, пока закроется другой конец его канала, и тогда завершает всю группу. Система закрывает этот конец, как бы ни кончилась программа, поэтому группа её не переживает. Браузерам и воркерам, которые должны пережить приложение, сторож не ставится.
- За концом чужого процесса следит `kqueue`. Процесс узнаётся по PID вместе с временем рождения.
- Каналы IPC: UDS в `~/Library/Application Support/HiddenPool/run/`, папка `0700`. Адрес сокета не длиннее 104 байт, поэтому при длинном имени домашней папки каналы лежат в личной временной папке пользователя (`_CS_DARWIN_USER_TEMP_DIR`). Обе стороны сверяют пользователя на другом конце.
- На Mac программа живёт и без окон, поэтому профиль закрывается, когда у его браузера не осталось ни одного окна. У AliasMode для этого выключена анимация окон: при погашенном экране она не доходит до конца, и окно не исчезало бы.

Дальше общий замысел для Linux.
- Наследования дескрипторов там не бывает по ошибке: Rust и наш код открывают всё с `O_CLOEXEC`. Дескрипторы 3/4 ставятся через `dup2` в `pre_exec` (`command-fds` 0.3.4, 03 §5.2).
- Вместо Job используются группы процессов: `setsid` в `pre_exec`, остановка через `kill(-pgid, SIGTERM)`, затем `SIGKILL`. По умолчанию дети не умирают вместе с родителем. `PR_SET_PDEATHSIG` ставится только коротким инструментам и сайдкарам (у сайдкаров родитель — воркер).
- Каналы IPC: UDS в `$XDG_RUNTIME_DIR/hiddenpool/` (каталог `0700`, сокет `0600`).

---

## 4. Шина команд

### 4.1 Кто вызывает

```
 Интерфейс (hp-app) ── CoreClient::call ──────────────────────────────┐
 MCP по HTTP (hp-mcp в процессе приложения) ── Arc<dyn CommandBus> ───┤
 hiddenpool mcp ── pipe -mcp ──► hp-mcp в приложении ─────────────────┤──► hp-core: конвейер (§4.3) ──► сервисы
 hiddenpool cli ── pipe -ctl ──► hp-core: сервер канала управления ───┤
 Внутренние триггеры (подписки, авто-перезапуски) ── Caller::System ──┘
```

У всех вызывающих одна реализация: проверка, права, подтверждение, лимиты, аудит и события не расходятся между каналами.

### 4.2 Типы

Всё перечисленное лежит в `hp_domain::command` и `hp_domain::event`.

```rust
pub trait Request: Serialize + DeserializeOwned + Send + 'static {
    /// Общее имя для MCP, CLI и аудита, формат `область_действие` (главный документ §12).
    const NAME: &'static str;
    const META: CommandMeta;
    type Output: Serialize + DeserializeOwned + Send + 'static;
}

pub struct CommandMeta {
    pub read_only: bool,          // для аннотации readOnly в MCP и пропуска аудита чтения
    pub dangerous: bool,          // главный документ §12: JS, экспорт cookies и данных, удаление, маршруты с секретами
    pub kind: CommandKind,        // Immediate | Operation
    pub target: TargetKind,       // None | Profile | Route | Engine | Extension: ключ однопоточности (§4.5)
    pub limiter: LimiterClass,    // None | Launch | RouteStart | Check | Download | Seal (§4.6)
    pub ui_only: bool,            // только Caller::Ui: команды с билетом пароля и команды шифрования из списка ниже (09 §14.4)
}

pub enum Caller {
    Ui,
    Cli,
    Mcp { agent_id: AgentId, name: String },   // имя, под которым агента знает человек (06, «Что есть в M8»)
    System,
}

pub struct Envelope {
    pub request_id: RequestId,    // UUID v7; присылает вызывающий, иначе ядро генерирует
    pub caller: Caller,
    pub command: Command,
}

pub enum Reply {
    Done(serde_json::Value),      // результат Immediate-команды (типизированный Output через Request)
    Started(OperationRef),        // { op_id, already_running: bool }
}

pub trait CommandBus: Send + Sync {
    fn dispatch(&self, env: Envelope)
        -> Pin<Box<dyn Future<Output = Result<Reply, CommandError>> + Send + '_>>;
    fn wait(&self, op: OperationId, timeout: Duration)
        -> Pin<Box<dyn Future<Output = Result<OperationOutcome, CommandError>> + Send + '_>>;
    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<CoreEvent>;
}
```

**Реестр команд.** Декларативный макрос `commands! { ... }` в `hp-domain` перечисляет все типы `Request`. Из этого списка генерируются `enum Command` (по варианту на запрос), `enum CommandName`, функция `Command::from_json(name, params)` для MCP и CLI и функция `Command::meta()`. Добавить команду значит написать тип запроса, тип ответа и строку в макросе. Сами команды своих областей перечисляют спецификации 02–09 (команды шифрования профилей — 09 §14.4). Архитектура задаёт только служебные:

| Имя | Вид | Что делает |
|---|---|---|
| `operation_cancel` | Immediate | Отменить операцию по `op_id`. Повторная отмена и отмена завершённой операции дают успех без действия |
| `operation_get` | Immediate, чтение | Состояние и прогресс операции |
| `system_snapshot` | Immediate, чтение | Состояния выполнения всех профилей, маршрутов и операций с ревизиями (§4.7) |
| `system_status` | Immediate, чтение | Версия, лимиты, число процессов, состояние обновления |
| `profile_launch`, `profile_stop`, `profile_kill`, `profile_restart`, `profile_geo_decision` | Operation / Immediate | Жизненный цикл (§5). Параметры определены здесь, MCP-обёртку описывает спецификация 06 |
| `app_quit` | Operation | Выход по правилам §9.4 |

Параметры `profile_launch`: `{ profile_id, launch_mode: "normal" | "managed" (по умолчанию: UI и CLI → `profile.launch_mode`, настройка профиля «Режим запуска», §3.4; MCP при запуске остановленного профиля → managed, 06 §8.1, настройку профиля это не меняет), host_policy: "ask" | "align" | "as_is" | "fail", geo_policy: "ask" | "align" | "as_is" | "fail", direct_confirmed?: bool, start_urls?: [..], headless?: bool }`. `host_policy` — решение гейта «Компьютер изменился»: что значат `align` и `as_is` для каждого расхождения, задаёт 04 §4.3, в MCP это параметр `on_host_change` (06 §7.3), как `geo_policy` — параметр `on_geo_mismatch`. Значение `ask` у обоих гейтов разрешено только для `Caller::Ui`. Для MCP и CLI по умолчанию у обоих стоит `fail` (§5.2, строки 1в и 11). `direct_confirmed` передаёт только интерфейс после своего окна подтверждения запуска с маршрутом Direct (§4.3, шаг 4). `headless` задаёт только MCP-параметр `profile_launch.headless` (06 §7.3) и только при `managed`; в интерфейсе такой настройки нет (02 §12).

Параметры `profile_restart`: `{ profile_id, launch_mode?: "normal" | "managed" }`, без `launch_mode` — прежний режим. Своего `headless` у перезапуска нет: он есть только у `profile_launch` (06 §7.3). Перезапуск в `managed` сохраняет `headless` текущего запуска, в `normal` браузер всегда с окном. Сменить режим запущенного профиля можно только перезапуском (главный документ §6.1). Зашифрованный профиль перезапускается на той же рабочей копии, без запечатывания и расшифровки (строка 37 §5.2, 09 §7.2).

**Пароль мимо шины.** Пароль профиля не проходит через шину, аудит и логи (09 §3.6). Поле пароля в интерфейсе отдаёт `SecretString` вызовом `CoreClient::deposit_password(SecretString) -> PasswordTicket` прямо в `hp-core::seal`, в процессе приложения, и получает одноразовый билет `pwt_…` (30 с, одна команда). Команды шины несут только билет. У всех команд с билетом стоит `ui_only = true`. Тот же признак стоит у команд шифрования, которые решает только человек у компьютера: `profile_storage_mode_set`, `profile_seal_retry`, `profile_workcopy_resolve`, `profile_archive_salvage`, `seal_kdf_calibrate`, `seal_winfsp_check`. Для `Caller::Mcp` и `Caller::Cli` команд с `ui_only` нет ни в списках (`tools/list`, `bus.list`), ни в разборе `Command::from_json`, ответ как на неизвестную команду (09 §14.4): ни MCP, ни `hiddenpool cli` вызвать их не могут. У `profile_clone` поле `password` с билетом нового пароля принимается только от `Caller::Ui`; MCP выбирает пароль копии через запрос `pwd_…` в окне (09 §10.7).

### 4.3 Конвейер обработки

1. **Идентификатор запроса.** Если `request_id` уже есть в кэше выполненных (§4.5), возвращается сохранённый ответ.
2. **Разбор и проверка.** Конструкторы `hp-domain` проверяют инварианты. Ошибка даёт `VALIDATION_ERROR` с указанием поля (то же имя кода, что в спецификациях 05 и 06).
3. **Права.** `Ui`, `Cli` и `System` имеют все права. Для `Mcp` права токена проверяет `hp-mcp` (спецификация 06), ядро получает результат проверки в `Caller`. Команда с `ui_only` от другого вызывающего сюда не доходит (§4.2).
   - **Блокировка профиля.** Команда к заблокированному зашифрованному профилю получает `PROFILE_LOCKED` до подтверждения и лимитов. Исключения — команды, которым ключ не нужен (список 06 §7.1, 09 §10.10). Интерфейс до такой ошибки не доходит: «Запустить» и правка заблокированного профиля сначала открывают окно разблокировки (09 §10.2).
4. **Подтверждение.** Если `META.dangerous`:
   - `Caller::Mcp`: ядро шлёт событие `ApprovalRequested` и ждёт ответа в окне. Тайм-аут и тексты задаёт спецификация 06. Отказ даёт `APPROVAL_DENIED`;
   - `Caller::Cli`: нужен флаг `--yes`, иначе `CONFIRMATION_REQUIRED` с подсказкой «Повторите с --yes»;
   - `Caller::Ui`: интерфейс подтверждает сам до вызова (спецификация 07). Ядро второй раз не спрашивает.
   - **Запуск с маршрутом Direct** (политика `launch.direct_policy`, §13). Проверяет ядро, одинаково для всех вызывающих, хотя `profile_launch` не `dangerous`. При `deny` ответ `DIRECT_ROUTE_DENIED` без подтверждения. При `ask`, если у профиля не стоит `skip_direct_prompt`, нужно подтверждение в окне приложения: `Caller::Ui` показывает окно 07 §8.2 до вызова и передаёт `direct_confirmed: true` (без него ядро отвечает `CONFIRMATION_REQUIRED`), флажок «Не спрашивать для этого профиля» ставит `skip_direct_prompt`; `Caller::Mcp` получает обычный запрос подтверждения, как выше (`NEEDS_APPROVAL`, 06 §5); `Caller::Cli` тоже получает запрос в окне приложения и ждёт решения, `--yes` его не заменяет. При `allow` подтверждения нет.
5. **Однопоточность по цели** (§4.5).
6. **Лимитер** (§4.6). У `Operation` ожидание слота входит в операцию и видно как прогресс «в очереди: N».
7. **Выполнение** в сервисе. События публикуются по ходу работы.
8. **Аудит.** Все изменяющие команды любого вызывающего пишутся в `AuditEntry` (главный документ §7: «кто — токен или интерфейс»). Формат и хранение задаёт спецификация 06. Команды с `read_only = true` аудируются только для `Caller::Mcp`. Билет пароля в параметрах заменяется строкой `"<ticket>"` (09 §14.4); сайт, на котором действовал агент, хранится только как `схема://хост` (главный документ §12).
9. **Ответ.** Ошибка возвращается как `CommandError { code, message: UserMessage, error_id, retryable }` (§11).

У одного вызывающего не может быть больше заданного числа команд в работе одновременно: `Cli` — 8, у `Ui` предела нет. При превышении возвращается `BUSY`. Для `Mcp` предел на токен (16 вызовов в работе) проверяет `hp-mcp` до шины и отвечает `RATE_LIMITED` (06 §4.4); шина для `Mcp` своего предела не держит.

### 4.4 Долгие операции

- Команда вида `Operation` сразу отвечает `Reply::Started { op_id }`. Дальше идут события `OperationEvent::{Started, Progress, Finished}`.
- `CommandBus::wait(op_id, timeout)` ждёт завершения. MCP-инструменты с `wait: true` и `hiddenpool cli ... --wait` используют именно его.
- **Реестр операций** в `hp-core`. Это актор, он хранит `op_id`, вид, цель, вызывающего, время начала, последний прогресс, `CancellationToken` и результат. Результат хранится 10 минут после завершения, затем удаляется. Одновременно в реестре не больше 20 000 записей, при переполнении старейшие завершённые удаляются первыми.
- **Прогресс:**
  ```rust
  pub struct OperationProgress {
      pub op_id: OperationId,
      pub step: StepKind,              // HostGate | Queued | Unsealing | PreparingRoute | CheckingExit | GeoGate | ... | Sealing | Download | Unpack | ...
      pub step_index: u8,
      pub step_count: u8,
      pub fraction: Option<f32>,       // 0.0..=1.0, если шаг измерим
      pub detail: ProgressDetail,      // QueuePosition(u32) | TorBootstrap(u8) | Bytes { done, total } | None
  }
  ```
  На одну операцию приходится не больше 10 событий прогресса в секунду: промежуточные значения сливаются, последнее значение каждого шага отправляется всегда.
- **Отмена.** `operation_cancel` срабатывает через `CancellationToken`. У каждого шага есть дочерний токен, и шаг сам убирает то, что успел создать (§5.3). Отмена через событие приходит как `OperationEvent::Finished { outcome: Cancelled }`, а вызывающий `wait` получает `CANCELLED`. Отмена с точки зрения отменяющего не ошибка: `operation_cancel` отвечает успехом.

### 4.5 Идемпотентность и однопоточность по цели

- **Кэш запросов.** Ключ — пара (вызывающий, `request_id`), значение — ответ, срок хранения 10 минут, LRU на 10 000 записей. Повтор запроса, который ещё выполняется, получает тот же `op_id`. Интерфейс генерирует `request_id` на каждое действие пользователя. Повторная отправка того же действия (двойной клик, повтор после сбоя моста) приходит с тем же `request_id`. Как MCP передаёт ключ идемпотентности, описывает спецификация 06.
- **Естественная идемпотентность жизненного цикла:**
  - `profile_launch` на профиле в `HostGate…Running` (включая `AwaitingGateDecision`) ничего не запускает и отвечает `Started { op_id текущего запуска или сеанса, already_running: true }`. Если явно запрошен другой `launch_mode` (например, managed при работе в normal), ответ `PROFILE_MODE_MISMATCH` с подсказкой вызвать `profile_restart`;
  - `profile_stop` на `Stopped` или `Failed` отвечает успехом без действия, на `Sealing` тоже: профиль уже остановлен, запечатывание доводится до конца;
  - `profile_launch` во время `Stopping` откладывается: после остановки профиль снова становится в очередь, и `op_id` новый. Во время `Sealing` действует правило 09 §7.2 (строка 38 §5.2).
- **Однопоточность по цели.** Команды жизненного цикла одного профиля обрабатывает его актор `ProfileActor` по очереди (§5.6). Команды изменения маршрута, который используется (`route_update` и подобные), согласуются с `RouteActor` (§6.1). `profile_stop` во время запуска отменяет операцию запуска и переводит профиль в `Stopping`.

### 4.6 Лимиты параллельности, очереди, обратное давление

| Лимитер | По умолчанию | Диапазон | Ключ в `settings.toml` | Что ограничивает |
|---|---|---|---|---|
| `Launch` | 4 | 1–16 | `limits.parallel_launches` | Шаг `Launching`: запись конфига, запуск движка, ожидание готовности |
| `RouteStart` | 8 | 1–32 | `limits.parallel_route_starts` | Запуск воркера, `route.start`, открытие слушателя |
| `Check` | 16 | 1–64 | `limits.parallel_checks` | Проверки маршрута, включая шаг `CheckingExit` |
| `Download` | 2 | 1–4 | `limits.parallel_downloads` | Загрузки движков, сайдкаров, баз (спецификации 02, 03, 08) |
| `Seal` | 2 | не настраивается | — | Расшифровка (`Unsealing`) и запечатывание (`Sealing`) зашифрованных профилей, общий на оба шага: узкое место — диск (09 §7.2, §7.3). Пока профиль ждёт слот для запечатывания, строка показывает «Ждёт шифрования» (09 §12.1). Слоты `RouteStart` и `Launch` на время расшифровки не заняты |

Значения по умолчанию — решение исполнителя спецификации, кроме `Seal` (09 §7.2). Их подтверждают замеры M2 и M3. Целевого числа одновременно запущенных профилей нет (00-gaps G26, «Открытые вопросы», п. 1).

- Лимитеры сделаны на `tokio::sync::Semaphore`, он выдаёт слоты по порядку (FIFO).
- **Пауза между запусками** (`limits.launch_pause_seconds` в `settings.toml`, 0–60 с, по умолчанию 0; в интерфейсе «Пауза между запусками», 07 §8.2). Между началами двух шагов `Launching.Spawning` любых профилей проходит не меньше заданного числа секунд, для всех вызывающих. Ожидание паузы входит в `Launching.WaitingSlot` и отменяется так же. 0 — без паузы.
- **Пакетные запуски** (`profiles_launch_batch` из спецификации 06, массовые действия интерфейса) сначала проходят через дополнительный семафор на `parallel_launches - 1` слотов (не меньше 1). Так одиночный запуск из интерфейса не стоит за сотней пакетных: под него всегда свободен хотя бы один слот (решение исполнителя спецификации).
- **Глубина очереди** запусков ограничена 10 000 ожидающих. Дальше команда получает `QUEUE_FULL`. В очереди висит только задача без ресурсов: воркер, порт и процесс до получения слота не создаются.
- **Обратное давление на события** описано в §4.7. На хранилище — в спецификации 08 (у актора записи ограниченный почтовый ящик).

### 4.7 События ядра и снимки

```rust
pub enum CoreEvent {
    ProfilesChanged { ids: Vec<ProfileId>, revision: u64 },        // CRUD, теги, группы
    ProfileRuntime { id: ProfileId, state: ProfileRuntimeState, revision: u64 },
    RoutesChanged { ids: Vec<RouteId>, revision: u64 },
    RouteRuntime { id: RouteId, worker: WorkerStateView, revision: u64 },
    Operation(OperationEvent),
    ApprovalRequested(ApprovalView), ApprovalResolved { id: ApprovalId },
    Notification { level: Level, message: UserMessage, profile_id: Option<ProfileId> },
    Update(UpdateStateView),
    SettingsChanged,
    // спецификации областей добавляют свои варианты: EnginesChanged, ExtensionsChanged, McpStatus, ...
}
```

- Канал `tokio::sync::broadcast` ёмкостью 4096.
- У каждого вида состояния своя монотонная ревизия. Получатель по ней отбрасывает устаревшее.
- **Отставание.** `RecvError::Lagged(n)` значит, что получатель пропустил события. Тогда он вызывает `system_snapshot` и заменяет своё состояние целиком. Ничего не теряется, просто наверстывание идёт одним снимком.
- **Шифрование профилей.** Разблокировка и блокировка публикуют `ProfilesChanged` по затронутым id: от этого зависит, какие поля строки видны (09 §12.1). Смена состояния шифрования (§5.1) приходит в `ProfileRuntime`. У заблокированного профиля в события и снимки попадают только открытые поля (09 §2.3).
- **Метрики через события не идут.** Трафик и счётчики соединений обновляются раз в секунду на каждом слушателе. Ядро хранит последние значения в памяти, интерфейс раз в секунду забирает их командой `metrics_get { profile_ids }` только для видимых строк (§10.3).

---

## 5. Жизненный цикл профиля

**Что есть в M2 (решения исполнителя).** Состояния: `AwaitsBrowser` (браузер ещё качается или проверяется, место среди запусков не занято), `Queued`, `Starting`, `Running`, `Closing { stuck }`, `Failed { problem }`; закрытого профиля в списке нет. `profile_launch` и `profile_stop` отвечают сразу, состояние отдаёт `session_list`, событие `SessionsChanged` говорит, когда его перечитать. Запись в файл состояния делается сразу после запуска, а не до него; браузер, потерянный за эти миллисекунды, находит проверка занятого профиля. Отмена до появления окна завершает браузер сразу. Вопроса о запуске без прокси нет до M3: выбирать пока не из чего.

### 5.1 Состояния

Состояние выполнения живёт в памяти ядра (`ProfileActor`) и в файле состояния (§8). В БД пишутся только итоги сеанса: время последнего запуска и остановки, последний исход и код ошибки (спецификация 08). У зашифрованного профиля эти итоги лежат в зашифрованном блоке настроек и записываются при запечатывании (09 §5.2, §7.3 шаг 6). Колонка статуса в БД источником правды не служит. Этап (`stage`) и закрепление (`pinned`) — данные профиля, а не состояние выполнения: они лежат в БД (08 §2.4; у зашифрованного профиля — в блоке настроек, 09 §5.2), меняются обычной правкой профиля и на жизненный цикл не влияют.

**Отмена запуска.** Запуск отменяется на любом шаге, в том числе в очереди пакетного запуска: событие `Cancel` (из интерфейса, `profile_stop` по профилю в запуске, `operation_cancel` по `op_id` запуска) переводит профиль в `Stopped { Cancelled }` по строкам 3, 4а, 14, 17 и 32 §5.2, а уборку делает столбец «Что убирает при отмене или ошибке» §5.3. Интерфейс показывает ход запуска кольцом на кнопке запуска: каждый шаг таблицы §5.3 — равная доля, загрузка движка — по процентам (07 §3.6).

**Смена маршрута у запущенного профиля.** Сеанс работает с маршрутом, с которым запущен. Новый `route_id` у запущенного профиля пишется в БД сразу и на сеанс не влияет: новый маршрут берётся при следующем запуске или `profile_restart` (07 §3.16, 06 `profile_update`).

| Состояние | Что значит | Что видит пользователь (спецификация 07 задаёт вид) |
|---|---|---|
| `Stopped { last }` | Не запущен. `last`: `Ok`, `Cancelled` или `ExitedWhileAppClosed` | «Остановлен» |
| `Failed { code, error_id }` | Не запущен. Последний запуск или сеанс закончился ошибкой. Можно запускать снова, кроме кодов из строки 46 §5.2 | «Ошибка: <краткий текст>» прямо в строке, полный текст и подсказка в панели |
| `Reattaching` | Только при старте приложения, пока идёт подхват (§8.2), а у зашифрованных профилей ещё и уборка с восстановлением (09 §7.5) | «Проверка…» |
| `HostGate` | Первая часть предстартового гейта: сверка полей идентичности, привязанных к компьютеру, со свежим снимком («Компьютер изменился», спецификация 04 §4.3). Маршрут и рабочая копия для неё не нужны | — (мгновенно) |
| `Unsealing { sub, progress }` | Только у зашифрованного профиля, до `Queued`. `sub`: `WaitingSlot` (слот `Seal`), `Decrypting` (архив в рабочую копию на диске, 09 §7.2) или `Loading` (процесс `memfs` грузит том, 09 §8.7) | «Расшифровка 42 %» |
| `Queued { position }` | Ждёт слота `RouteStart` | «В очереди (N)» |
| `PreparingRoute` | Воркер маршрута запущен или найден, `route.start`, открыт слушатель | «Подключение маршрута» |
| `CheckingExit` | Проверка выхода через свой слушатель | «Проверка выхода» |
| `GeoGate` | Вторая часть предстартового гейта: сверка гео выхода с идентичностью (спецификация 04 §8) | — (мгновенно) |
| `AwaitingGateDecision { gate }` | Ждёт выбора человека (только `Caller::Ui`). `gate`: `Host { changes }` (04 §4.3) или `Geo { mismatch }` (04 §8.6). Окно само по таймеру не закрывается | Окно «Компьютер изменился» с вариантами 04 §4.3 или окно гео-гейта «Подогнать / Запустить как есть / Отмена» (07 §12) |
| `Launching { sub }` | `sub`: `WaitingSlot`, `WritingConfig`, `Spawning`, `WaitingReady` или `AttachingAutomation` | «Запуск браузера» |
| `Running { route, launch_mode, reattached }` | `route`: `Healthy` или `Reconnecting { attempt }`. `launch_mode`: `Normal` или `Managed` | «Работает». При `Reconnecting`: «Маршрут перезапускается, сети нет» |
| `Stopping { reason }` | Остановка и уборка. `reason`: `User`, `BrowserClosed`, `Error`, `Cancelled`, `RouteLost`, `Forced`, `Restart` | «Остановка» |
| `Sealing { sub, progress, recovery }` | Только у зашифрованного профиля: часть уборки после смерти браузера (§5.4, шаг 3а). `sub`: `WaitingSlot`, `Encrypting`, `Verifying`, `Finishing`. `recovery: true` — запечатывание брошенной копии при старте (09 §7.5) | «Ждёт шифрования» (`WaitingSlot`), «Шифрование 42 %» (`Encrypting`), «Проверка архива» (`Verifying`), «Шифрование после сбоя 40 %» (09 §12.1) |

**Состояние шифрования** — второе измерение рядом с состоянием выполнения. Его несёт `ProfileRuntimeState` в поле `seal: Option<SealView>` (у незашифрованного профиля `None`):
- `locked` — есть ли ключи профиля в `SessionKeys` (09 §3.6). Блокировка состояние выполнения не меняет. «Заблокировать» у запущенного профиля ставит `lock_on_stop`, и ключи стираются после запечатывания (09 §9.2). Запущенный и при этом заблокированный профиль бывает после подхвата (09 §7.5): у копии на диске ключи лежат в сеансовой записи, у `memfs` — в самом процессе `memfs`.
- Разблокировка — не состояние, а команда `profile_unlock_submit` с билетом пароля (09 §10.2); из MCP — запрос `pwd_…` через `profile_unlock` (06 §5, 09 §10.10). Пока окно пароля открыто, состояние выполнения не меняется.
- `seal_state` — значение `profile_seal.state` из базы (09 §5.1) и код из `state_detail`. Оно переживает перезапуск приложения и объясняет, что видно у остановленного профиля:

| `seal_state` | Состояние выполнения | Что видит пользователь (09 §12.1) |
|---|---|---|
| `sealed` | `Stopped` или `Failed` | «Заблокирован» или как у незашифрованного профиля; предупреждения по `state_detail`: «Открытая копия не удалена» (`WORKCOPY_DELETE_PENDING`), «Изменения потеряны» (`MEMFS_CHANGES_LOST`) |
| `opening` | `Unsealing` | «Расшифровка 42 %» |
| `open` | от `Queued` до `Stopping` | как у незашифрованного профиля |
| `sealing` | `Sealing` | «Ждёт шифрования», «Шифрование 42 %» |
| `needs_password` | `Stopped` | «Ждёт пароля»: после сбоя осталась открытая копия, а ключа нет (09 §7.5) |
| `failed` | `Failed { code }`, код из `state_detail` | «Мало места», «Архив повреждён», «Данные не найдены», «Неизвестная открытая копия» (09 §13.1) |

### 5.2 Переходы

| # | Из | Событие | Условие | В | Действие |
|---|---|---|---|---|---|
| 1 | `Stopped`, `Failed` | `Launch` | — | `HostGate` | создать операцию и `SessionId` |
| 1а | `HostGate` | совпадение (04 §4.3) | — | `Queued` | у зашифрованного профиля без открытой копии `Unsealing { WaitingSlot }` (строка 30) |
| 1б | `HostGate` | расхождение | `align` или `as_is` (явный выбор: `host_policy` у CLI, `on_host_change` у MCP, 04 §4.3) | как 1а | железо меняется по выбранному варианту и сохраняется в идентичности, прежняя уходит в историю с причиной `host_changed` (04 §4.3). Вариант, которого у этого расхождения нет, считается `fail` |
| 1в | `HostGate` | расхождение | `fail` (по умолчанию для MCP и CLI) | `Failed { HOST_CHANGED }` | в ошибке расхождения и допустимые варианты, чтобы агент повторил с явным выбором (параметр MCP, 06 §7.3). Убирать нечего: ни воркера, ни рабочей копии ещё нет |
| 1г | `HostGate` | расхождение | `ask` (UI) | `AwaitingGateDecision { Host }` | событие `Notification` с действием; при пакетном запуске одно окно на пакет (04 §4.3) |
| 1д | `AwaitingGateDecision { Host }` | выбор варианта | — | как 1а | как 1б |
| 2 | `Queued` | слот `RouteStart` получен | — | `PreparingRoute` | запись о сеансе в файле состояния, фаза `preparing` |
| 3 | `Queued` | `Cancel` или `Stop` | — | `Stopped { Cancelled }` | — |
| 4 | `PreparingRoute` | слушатель открыт (`port`) | — | `CheckingExit` | порт в реестре портов (§6.5), в файле состояния |
| 4а | `PreparingRoute`, `CheckingExit` | `Cancel` или `Stop` | — | `Stopping { Cancelled }` → `Stopped { Cancelled }` | закрыть слушатель; воркер, запущенный только для этого профиля, остановится сам через 30 с простоя (§6.4) |
| 5 | `PreparingRoute` | ошибка маршрута или воркера | — | `Stopping { Error }` → `Failed` | коды `WORKER_SPAWN_FAILED`, `ROUTE_START_FAILED`, `ROUTE_AUTH_FAILED`; `VAULT_LOCKED`, если секреты маршрута для bootstrap не расшифровать (08 §3.6) |
| 6 | `CheckingExit` | выход определён | — | `GeoGate` | результат проверки в сеансе |
| 7 | `CheckingExit` | выход не определён | — | `Stopping` → `Failed { EXIT_UNKNOWN }` | главный документ §10: запуск блокируется |
| 8 | `GeoGate` | совпадение | — | `Launching { WaitingSlot }` | — |
| 8а | `GeoGate` | расхождение | профиль ни разу не запускался (`last_launch_at` пусто) и у него включено «Подгонять под выход»; любой `Caller` | `Launching` | как строка 9, без окна и без `GEO_MISMATCH`: подгонка сохраняется в идентичности, прежняя уходит в историю с причиной `align`, привязка к выходу получает пометку первого запуска (решение владельца 2026-12-13, 04 §8.6) |
| 9 | `GeoGate` | расхождение | `align` (явный выбор: `geo_policy` у CLI, `on_geo_mismatch` у MCP) | `Launching` | язык, часовой пояс и геолокация подгоняются и сохраняются в идентичности, прежняя уходит в историю (главный документ §10, спецификация 04 §8.6). Флажок профиля «Подгонять под выход» сам подгоняет только первый запуск (строка 8а); в остальных запусках он в интерфейсе выбирает кнопку по умолчанию в окне гейта (строка 12) |
| 10 | `GeoGate` | расхождение | `as_is` | `Launching` | расхождение принято для этого выхода: запись в `accepted_mismatches` идентичности (04 §8.6), при том же выходе гейт дальше даёт совпадение (строка 8) |
| 11 | `GeoGate` | расхождение | `fail` (по умолчанию для MCP и CLI) | `Stopping` → `Failed { GEO_MISMATCH }` | в ошибке детали расхождения, чтобы агент повторил с `align` или `as_is` (в MCP параметр `on_geo_mismatch`, 06-mcp-automation §7.3) |
| 12 | `GeoGate` | расхождение | `ask` (UI) | `AwaitingGateDecision { Geo }` | событие `Notification` с действием. Слушатель остаётся открытым |
| 13 | `AwaitingGateDecision { Geo }` | выбор `align` или `as_is` | — | `Launching` | как в 9 и 10: подгонка сохраняется в идентичности |
| 14 | `AwaitingGateDecision` | `Cancel` или `Stop` | — | `Stopping { Cancelled }` → `Stopped` | окно гейта само по таймеру не закрывается (спецификация 04 §4.3, §8.6): решение остаётся за человеком. У `Host` убирать нечего |
| 15 | `Launching` | готов | — | `Running { Healthy }` | файл состояния: фаза `running`, PID. БД: время запуска |
| 16 | `Launching` | ошибка запуска, процесс вышел до готовности или тайм-аут | — | `Stopping` → `Failed` | `ENGINE_*` (§11.2), хвост stderr в журнал профиля |
| 17 | `Launching` | `Cancel` или `Stop` | — | `Stopping { Cancelled }` | — |
| 18 | `Running` | `Stop` | — | `Stopping { User }` | — |
| 19 | `Running` | браузер вышел с кодом 0 | — | `Stopping { BrowserClosed }` → `Stopped { Ok }` | только уборка |
| 20 | `Running` | браузер вышел с кодом не 0 | — | `Stopping` → `Failed { ENGINE_CRASHED }` | — |
| 21 | `Running { Healthy }` | воркер умер или завис | — | `Running { Reconnecting }` | браузер не трогаем. Сети нет по построению, порт закрыт |
| 22 | `Running { Reconnecting }` | воркер перезапущен на том же порту | — | `Running { Healthy }` | фоновая проверка выхода. Если страна или часовой пояс выхода изменились, предупреждение в строке профиля (§6.3) |
| 23 | `Running { Reconnecting }` | порт не занять, бюджет перезапусков исчерпан или новый воркер не стал `Ready` | — | `Stopping { RouteLost }` → `Failed` | `PORT_UNAVAILABLE` (порт), `WORKER_CRASHED_REPEATEDLY` (бюджет, §6.3) или `ROUTE_LOST` (главный документ §6.1) |
| 24 | `PreparingRoute`, `CheckingExit`, `AwaitingGateDecision { Geo }`, `Launching` | воркер умер | — | `Stopping` → `Failed { ROUTE_LOST }` | запуск не повторяется автоматически |
| 25 | любое активное | `Kill` | — | `Stopping { Forced }` | без мягкой фазы |
| 26 | `Stopping` | уборка завершена | — | `Stopped` или `Failed` | по причине |
| 27 | `Reattaching` | итог подхвата | — | `Running { reattached: true }`, `Stopped { ExitedWhileAppClosed }` или `Stopped` | §8.2 |
| 28 | любое | паника внутри актора | — | `Stopping` → `Failed { INTERNAL }` | актор перезапускается, уборка по файлу состояния |

Строки 29–46 касаются зашифрованных профилей (подробности 09 §7.2, §7.3, §7.5, §8.7) и общего перезапуска. Строка 1 у зашифрованного профиля заменяется строками 29 и 30.

| # | Из | Событие | Условие | В | Действие |
|---|---|---|---|---|---|
| 29 | `Stopped`, `Failed` | `Launch` | профиль заблокирован | без перехода | ответ `PROFILE_LOCKED`. Интерфейс сюда не доходит: он сначала открывает окно разблокировки (09 §10.2) |
| 30 | `Stopped`, `Failed` | `Launch` | разблокирован, открытой копии нет | `HostGate`, затем `Unsealing { WaitingSlot }` | создать операцию и `SessionId`, пройти `HostGate` (строки 1а–1д), ждать слот `Seal`, затем открыть копию: на диске 09 §7.2 шаги 2–7, в памяти запуск `memfs` (§5.7). До этого проверяется, что маршрут из блока настроек существует: если его удалили, пока профиль был заблокирован, ответ `ROUTE_NOT_FOUND` без перехода и без расшифровки (03 §13). `HostGate` идёт по настройкам в памяти, до слота `Seal`: «Отмена» в его окне не создаёт `work\` (09 §7.2 шаг 1) |
| 31 | `Unsealing` | копия открыта (в памяти — `ready` от `memfs`) | — | `Queued` | дальше как строка 2; пути движка из `ProfilePaths` с корнем `work\` (09 §4.2) |
| 32 | `Unsealing` | `Cancel` или `Stop` | — | `Stopped { Cancelled }` | временная папка и сеансовая запись удаляются, `state = 'sealed'` (09 §7.2); `memfs` получает `discard` |
| 33 | `Unsealing` | ошибка | — | `Failed { code }` | коды 09 §13.1: `DISK_FULL`, `ARCHIVE_*`, `MEMFS_*`, `CLOUD_SYNC_FOLDER`, `SEAL_LOCK_BUSY` |
| 34 | `Stopping` | браузер мёртв, слушатель закрыт (§5.4 шаг 3) | зашифрованный, причина не `Restart` | `Sealing { WaitingSlot }` | слот `Seal`, затем запечатывание: на диске 09 §7.3, в памяти команда `seal` процессу `memfs` (§5.7) |
| 35 | `Sealing` | новое поколение зафиксировано, копия удалена (в памяти — `sealed`) | — | `Stopped` или `Failed` по причине остановки | §5.4 шаги 4–7; при `lock_on_stop` ключи забываются (09 §7.3 шаг 9) |
| 36 | `Sealing` | ошибка запечатывания | — | `Failed { code }` | `DISK_FULL`, `SEAL_VERIFY_FAILED`, `SEAL_FILE_BUSY`, `SEAL_UNENCODABLE_NAME`. Рабочая копия и прежний архив целы, сеансовая запись остаётся. Повтор: `profile_seal_retry` или следующий старт (09 §13). В памяти данные остаются в `memfs` до `retry_seal` или `discard` (09 §8.7 п. 6) |
| 37 | `Running` | `Restart { launch_mode }` | — | `Stopping { Restart }` → `Queued` | §5.4 шаги 1–4, затем запуск по строке 2 с тем же `op_id` и новым режимом. У зашифрованного профиля `Sealing` и `Unsealing` пропускаются: браузер запускается на той же рабочей копии, маркер и сеансовая запись не меняются, `memfs` получает новый `watch` (09 §7.2) |
| 38 | `Sealing` | `Launch` | — | `Queued` или `Unsealing` | запечатывание ещё не дошло до переименования нового поколения (09 §7.3 шаг 5): оно отменяется под `seal.lock`, копия используется как есть, дальше `Queued`. Шаг 5 уже начался: запечатывание доводится до конца, затем строка 30 (09 §7.2). В режиме «в памяти» `memfs` по команде `seal` сразу размонтирует том (09 §8.7 п. 4), поэтому запечатывание всегда доводится до конца. `HostGate` идёт до всего этого, по настройкам в памяти. При `fail` и расхождении ответ `HOST_CHANGED`, запечатывание доводится до конца (строка 35). Если нужен выбор человека (`ask`), запечатывание тоже доводится до конца, затем `AwaitingGateDecision { Host }`, после выбора — строка 30 |
| 39 | `Sealing` | `Stop`, `Kill` или `Cancel` | — | без перехода | успех без действия: браузер уже мёртв, а прерывать шифрование нельзя. Исключение — «Выйти, не дожидаясь» при выходе (§9.4) |
| 40 | `Reattaching` | брошенная копия, браузер мёртв, сеансовая запись расшифровалась | — | `Sealing { recovery: true }` | 09 §7.5; при двух слотах конверта ключом слота B (09 §3.8) |
| 41 | `Reattaching` | брошенная копия, ключа нет | — | `Stopped` с `seal_state = needs_password` | копию не трогаем (09 §7.5) |
| 42 | `Reattaching` | живой `memfs` этого профиля | — | по фазе `memfs` (§8.2, шаг 2а) | ключи остаются у `memfs`, профиль заблокирован |
| 43 | `Unsealing`, `Running`, `Stopping`, `Sealing` | процесс `memfs` вышел без `sealed` | — | `Stopping { Forced }` → `Failed { MEMFS_CHANGES_LOST }` | браузер останавливается по Job; архив прошлой остановки цел (09 §7.5, §8.7 п. 7) |
| 44 | `Stopped` с `needs_password` | `Launch` | профиль разблокирован | `Sealing { recovery: true }`, затем как строка 30 | ввод пароля сначала запечатывает брошенную копию (09 §7.5) |
| 45 | `Failed` после строки 36 | `Launch` | режим «на диске» | `HostGate`, затем `Queued` | копия новее архива, она используется как есть, как в строке 38. В режиме «в памяти» том уже размонтирован: запуск недоступен до `retry_seal` или `discard` |
| 46 | `Failed` с `ARCHIVE_*`, `ENVELOPE_INVALID`, `WORKCOPY_UNKNOWN` | `Launch` | — | без перехода | ответ тем же кодом. Выход — действия 09 §7.5 и §10.12 (`profile_workcopy_resolve`, `profile_archive_salvage`) |

Переходы, которых нет в таблице, не случаются. Неожиданное событие пишется в лог на уровне `warn` и игнорируется. Таблица полностью покрывается табличным тестом (§«Тесты»).

### 5.3 Шаги запуска подробно

Порядок задан главным документом §6.1: у зашифрованного профиля сначала разблокировка и расшифровка рабочей копии, затем воркер маршрута, проверка выхода, гео-гейт, запись конфигурации движка, запуск браузера, подключение автоматизации. Проверка «Компьютер изменился» входит в предстартовый гейт вместе с гео-гейтом, но идёт первой (`HostGate`): ей не нужны ни маршрут, ни рабочая копия, а у зашифрованного профиля она идёт до расшифровки (09 §7.2 шаг 1).

| Шаг | Что делает | Тайм-аут | Что убирает при отмене или ошибке |
|---|---|---|---|
| `HostGate` | сравнение полей идентичности, привязанных к компьютеру, со снимком компьютера (спецификация 04 §4.3); при расхождении — по `host_policy` (строки 1б–1г §5.2) | — | — |
| `Unsealing` (только зашифрованный) | Слот `Seal`, затем `seal.lock`, проверки места и облачной папки, сеансовая запись, расшифровка в `work.opening-*` и переименование в `work\` (09 §7.2). В режиме «в памяти»: проверка WinFsp и памяти, запуск `memfs` и ожидание `ready` (§5.7, 09 §8.7). Прогресс по байтам архива | без предела (зависит от размера), отменяемо. Рукопожатие `memfs` 10 с, как у воркера (§6.1) | временная папка и сеансовая запись; `memfs` получает `discard` |
| `PreparingRoute` | `RouteActor` находит готовый воркер маршрута или запускает новый (§6.2). Ждёт `Ready`, затем `listener.open { owner: profile, port: 0, avoid_ports }` | запуск и рукопожатие воркера 10 с; `route.start` по типу маршрута из спецификации 03 §2.4: Direct, прокси, цепочки и SS готовы сразу, WG и AWG 10 с, Xray и hysteria 10 с (30 с при первом запуске сайдкара), Tor 120 с без мостов и 300 с с мостами; `listener.open` 5 с | закрыть слушатель. Если воркер запускался только для этого профиля, через 30 с простоя он остановится сам (§6.4) |
| `CheckingExit` | `route.check` через слушатель профиля. Гео обогащает приложение (спецификация 04) | 15 с (спецификация 03 §8.1) | ничего |
| `GeoGate` | сравнение (спецификация 04) | — | — |
| `Launching.WaitingSlot` | слот `Launch` | без предела, отменяемо | — |
| `Launching.WritingConfig` | адаптер строит `LaunchPlan`, ядро пишет файлы профиля (`user.js`, расширения, спецификации 02 и 05). Все пути адаптер берёт из `ProfilePaths`; у зашифрованного профиля её корень — `work\`, и вне `sealed\` и `work*\` ничего не пишется (09 §4.2). Перед первым запуском профиля AliasMode без снимка `--fingerprint-explain` сначала идёт шаг «Подготовка отпечатка» (правило 04 §6.3, 02 §6.7): таймаут даёт `TIMEOUT`, отказ движка — `ENGINE_REJECTED_CONFIG`, запуск останавливается. Следующие запуски explain не ждут | 30 с; «Подготовка отпечатка» ещё до 30 с | файлы, которые надо откатить, перечисляет адаптер |
| `Launching.Spawning` | `hp_platform::spawn` с Job без `KILL_ON_JOB_CLOSE`. Перед вызовом в файл состояния пишется сеанс в фазе `launching` без PID, после вызова — PID и время создания. В режиме «в памяти» после вызова процессу `memfs` уходит `watch { pid, created }` (09 §8.7) | 5 с | `terminate_job` |
| `Launching.WaitingReady` | условия готовности задаёт спецификация 02 §10.3: обычный режим — видимое окно верхнего уровня у процесса из Job (у AliasMode отказ приходит как код 1 и строка `apostate: …` в stderr, 02 §6.1). Управляемый режим: AliasMode отвечает на `Browser.getVersion`, у Camoucat в stdout появилась строка `Juggler listening to the pipe` (03 §5.2) | по спецификации 02 §10.3: AliasMode 45 с; Camoucat 60 с, при первом запуске профиля 90 с | `terminate_job` |
| `Launching.AttachingAutomation` | только в управляемом режиме: `Browser.enable` и прочее по спецификации 06 | 15 с | `terminate_job` |

### 5.4 Остановка

1. **Мягко.** В управляемом режиме уходит `Browser.close` по каналу автоматизации. В обычном — `request_close` всем процессам Job (`WM_CLOSE` окнам верхнего уровня). Ожидание выхода не дольше 10 с. Исключение задаёт спецификация 02 §10.6: при остановке одного профиля кнопкой интерфейса после 10 с в строке появляется «Браузер не закрывается — [Завершить]», и жёсткая фаза начинается по решению пользователя.
2. **Жёстко.** `terminate_job(job, 1)` или, для подхваченного сеанса, `TerminateProcess` по `process_tree`. Ожидание выхода не дольше 5 с. Если процессы не завершились (например, их держит антивирус), результат `Failed { STOP_FAILED }` со списком PID. Слушатель всё равно закрывается: браузер без сети безопасен.
3. Закрыть слушатель: `listener.close`. Слушатель закрывается **после** смерти браузера, чтобы последние запросы страницы при выгрузке ушли через маршрут.
3а. **Только зашифрованный профиль:** `Sealing` (строка 34 §5.2). Начинается, когда в Job браузера не осталось процессов; у подхваченного сеанса — когда опустело дерево процессов (§3.3). На диске запечатывает приложение (09 §7.3). В памяти приложение шлёт `seal` процессу `memfs`, ждёт `sealed` и само делает шаги 6, 8 и 8а 09 §7.3. Уборка исполнителя движка (шаг 6) у зашифрованного профиля выполняется до 3а: после запечатывания рабочей копии уже нет. При `Stopping { Restart }` шаг пропускается (строка 37).
4. Убрать сеанс из файла состояния. Порт уходит из реестра (браузер мёртв, §6.5). Запись `memfs` убирается после `sealed` или `discard` (§8.1).
5. Записать в БД время остановки и исход. У зашифрованного профиля они уже попали в блок настроек на шаге 3а (09 §7.3 шаг 6).
6. Уборка исполнителя движка после остановки (02 §10.6 п. 5–6): процессы, оставшиеся в Job, и у одноразового профиля (`profile.kind = disposable`) удаление `browser-<launch_id>\` (02 §10.9). Устаревшие `lockfile` и `parent.lock` снимать не нужно: блокировку держит открытый хэндл, она уходит вместе с процессом (02 §10.6). Больше ничего своего для движка после остановки не выполняется: хуков адаптера после остановки в v1 нет.
7. Опубликовать событие `ProfileRuntime`.

`Kill` начинает сразу с шага 2. Шаг 3а выполняется и после `Kill`: убит браузер, а не данные.

### 5.5 Сбои во время работы

| Что упало | Как замечаем | Что видит пользователь | Восстановление |
|---|---|---|---|
| Браузер | `wait_exit` | код 0: «Остановлен»; иначе «Ошибка: браузер аварийно завершился (код N)» с хвостом stderr в журнале профиля | вручную, запуском. Адаптер может предложить «Открыть на версии N-1» (спецификация 02) |
| Воркер | `wait_exit` или 3 пропущенных heartbeat (§7.6) | у профилей маршрута строка «Маршрут перезапускается, сети нет» | §6.3; при неудаче профили останавливаются (§5.2, строка 23) |
| Сайдкар | его перезапускает воркер (спецификация 03) | маршрут в `Degraded`, у профилей «Маршрут восстанавливается» | воркер сам; если не вышло, `route.state = failed`, дальше как при смерти воркера |
| Приложение | — | после перезапуска уведомление «Прошлый сеанс HiddenPool завершился аварийно. Подхвачено профилей: N» | §8.2; брошенные копии на диске запечатываются по 09 §7.5, `memfs` запечатывает сам (09 §8.7 п. 5) |
| Актор профиля (паника) | `JoinError` | «Ошибка: внутренняя ошибка, код <error_id>» | §5.2, строка 28 |
| Процесс `memfs` | `wait_exit` без `sealed` или `discard` перед ним | «Изменения потеряны» (`MEMFS_CHANGES_LOST`), браузер остановлен | §5.2, строка 43. Архив прошлой остановки цел. Перезапускать `memfs` нечего: данные были только в нём |
| Запечатывание | ошибка шага 09 §7.3 | «Мало места» или текст кода (09 §13) | §5.2, строка 36; повтор `profile_seal_retry` |

### 5.6 Устройство внутри `hp-core`

- `ProfileActor` — одна задача на профиль. Её создаёт первая команда жизненного цикла, и она завершается, когда профиль 60 с простоял в `Stopped` или `Failed`. Актор владеет машиной состояний и `CancellationToken` текущей операции.
- `RouteActor` — одна задача на маршрут в работе. Владеет `WorkerHandle` из `hp-net-client` и учитывает слушатели.
- `PortRegistry` и `StateFileWriter` — отдельные акторы (§6.5, §8.1).
- `SealService` (`hp-core::seal`, 09 §14.4) — один актор на приложение. Владеет `SessionKeys`, хранилищем билетов пароля и очередью запечатывания. `MemfsHandle` — сторона приложения у одного процесса `memfs` (§5.7), им владеет `ProfileActor` своего профиля.
- `Supervisor` создаёт акторы, держит по ним реестр (воркеры, сеансы, `memfs`) и выполняет подхват при старте.
- Все очереди ограничены. Отправка в заполненную очередь актора ждёт: эти очереди внутренние, их заполнение означает ошибку, а не нагрузку, поэтому в метрики пишется предупреждение.

### 5.7 Зашифрованный профиль в ядре

Подробности принадлежат 09. Здесь то, что нужно тому, кто пишет жизненный цикл и супервизор.

- **Ключи.** `SessionKeys` (09 §3.6) — состояние `SealService`. Другие акторы получают ключ только на время своей операции и не хранят его. Ключи, KEK и расшифрованные настройки обнуляются по «Заблокировать все» (у запущенных профилей — после запечатывания, 09 §9.2) и перед выходом (§9.4). Пароль в ядро приходит только через `deposit_password` (§4.2).
- **Пути.** `ProfilePaths` строит только `hp-core::seal`. У зашифрованного профиля её корень — `work\`, адаптеры движков и расширений пишут только туда (09 §4.2).
- **`seal.lock`.** Блокировка файла `sealed\seal.lock` берётся на открытие, запечатывание и перенос папки профилей (09 §7.7). Живой `memfs` держит её всё время своей работы, приложение отпускает её перед его запуском (09 §8.7 п. 2). Не взялась — `SEAL_LOCK_BUSY`: профиль обрабатывает другой процесс.
- **Процесс `memfs`** (09 §8.7). Супервизор ведёт его почти как воркер:
  1. Перед запуском проверить WinFsp (`hp_platform::winfsp::detect`, 09 §8.8) и память (09 §8.6). Записать `memfs` в файл состояния синхронно до `spawn` (запись перед запуском, §8.1).
  2. `hp_platform::spawn`: программа — текущий `hiddenpool.exe`, аргументы `memfs --profile <profile_id>`, `job = Own { kill_on_close: false }`, `console = NoWindow`, `stdin = Pipe`, `stdout = Null`, `stderr = File(<logs>\memfs\<profile_id>.stderr.log)`, `automation_pipe = false`, окружение `Inherit` с обычной очисткой (§3.2). В stdin пишутся ключи и параметры тома (§7.7), затем stdin закрывается, буфер обнуляется.
  3. PID и время создания — в файл состояния. Подключение к `\\.\pipe\hiddenpool-<inst>-m-<profile_id без дефисов>` с повтором каждые 50 мс, не дольше 10 с, затем `hello` с `proto = "hp.memfs"` и ключом сеанса (§7.4).
  4. `progress` идёт в прогресс `Unsealing`, `ready` — строка 31 §5.2. После запуска браузера `watch`, после его остановки `seal`, в ответ `sealed { gen, key_id, archive_bytes, unpacked_bytes }` или `seal_failed { code }`.
  5. Heartbeat нет: за браузером следит сам `memfs` (`watch`), за `memfs` — приложение (`wait_exit`), фазу показывает `stats`.
  6. Приложение никогда не убивает `memfs`: ни при остановке профиля, ни при выходе, ни как сироту (§8.3). Он завершается только после `sealed`, после `discard` (отмена открытия или решение человека после `seal_failed`) или от собственного сбоя.
- **Перезапуск без запечатывания** (строка 37 §5.2, 09 §7.2) меняет только процесс браузера. На нём держится смена режима `normal` ↔ `managed` у зашифрованного профиля.
- **Самопроверка** (§3.4) и вызов `--fingerprint-explain` AliasMode (02-engines §6.7) у зашифрованного профиля пишут только в `work.selfcheck-<8 hex>\`, а не в `%TEMP%`. В режиме «в памяти» туда монтируется пустой том `memfs` (в stdin `"archive": null`, `"seal": false`, пустой `keys`) в Job «tools», канал `…-s`. После проверки экземпляр останавливается, том получает `discard`, папка удаляется; остатки после сбоя удаляет уборка при старте (09 §6.4, §7.5).
- **Операции над группами** (задать пароль, сменить пароль) идут операциями с прогрессом (§4.4). Argon2id считается один раз на группу пароля (09 §3.5) и всегда в `spawn_blocking` (§2.6).

---

## 6. Жизненный цикл воркера

### 6.1 Состояния (сторона приложения, `WorkerHandle`)

| Состояние | Что значит | Переходы |
|---|---|---|
| `Spawning` | `spawn` выполнен, bootstrap записан в stdin, stdin закрыт | → `Connecting`; процесс вышел → `Failed { WORKER_SPAWN_FAILED }` с кодом выхода и хвостом stderr-файла |
| `Connecting` | подключение к pipe воркера с повтором каждые 50 мс | → `Handshaking`; 10 с без успеха → `terminate_job`, `Failed` |
| `Handshaking` | `hello` (§7.4) | → `Starting`; несовместимая версия → `Incompatible` |
| `Starting` | `route.start`, уведомления `route.progress` | → `Ready`; ошибка → `Failed { ROUTE_START_FAILED / ROUTE_AUTH_FAILED }` |
| `Ready` | маршрут работает | → `Degraded` по `route.state`; → `Restarting` при смерти или зависании |
| `Degraded` | маршрут временно не работает: WG без handshake дольше 180 с, сайдкар перезапускается. Новые соединения отклоняются | → `Ready`; → `Failed` по `route.state = failed` |
| `Restarting { attempt }` | §6.3 | → `Ready` или `Failed` |
| `Stopping` | `shutdown` | → `Stopped` |
| `Detached` | связь потеряна, процесс жив. Бывает только при подхвате | → `Handshaking` при переподключении; иначе `terminate_job` |
| `Incompatible` | другая мажорная версия протокола | `terminate_job` и дальше как при смерти воркера (§8.2) |
| `Stopped`, `Failed` | конечные | — |

Сторона воркера: `Bootstrapping` → `AwaitingApp` → `Serving { app_connected }` → `Draining` → выход.

### 6.2 Запуск воркера

1. `RouteActor` создаёт `worker_id` (UUID v4) и сессионный ключ: 32 байта из ОС через `getrandom` (транзитивно через `rand` или `uuid`, отдельной зависимости не нужно).
2. Запись воркера в файле состояния (§8.1) без PID.
3. `spawn`: программа — текущий `hiddenpool.exe` (`std::env::current_exe`; `hiddenpool-net.exe` рядом с ним, если воркер вынесен в отдельный бинарник, §2.2), аргументы `net-worker --worker <id> --route <route_id>`, `stdin = Pipe`, `stdout = Null`, `stderr = File(<logs>/workers/<worker_id>.stderr.log, append = false)`, `console = NoWindow`, `job = Own { kill_on_close: false }`.
4. В stdin пишется bootstrap (§7.7), затем stdin закрывается. Буфер bootstrap в приложении обнуляется (`zeroize`).
5. PID и время создания пишутся в файл состояния.
6. `Connecting`, затем `Handshaking`, затем `route.start`.

Порядок внутри воркера:
1. Убрать кучу из аварийных отчётов Windows (`wer::no_heap_in_reports`, §11.3): в ней будут секреты маршрута. Затем прочитать stdin до EOF: не больше 4 МиБ, не дольше 10 с, иначе выход с кодом 10.
2. Разобрать bootstrap, обнулить сырой буфер.
3. Снять флаг наследования со своих std-хэндлов.
4. Создать вложенный Job `sidecars` и поместить в него себя (§3.3).
5. Включить логирование.
6. Создать сервер pipe (`first_pipe_instance`).
7. Ждать подключения приложения не дольше 30 с, иначе выход с кодом 14.

Коды выхода воркера:

| Код | Значение | Что показывает приложение |
|---|---|---|
| 0 | нормальное завершение (`shutdown` или самозавершение) | — |
| 10 | bootstrap не прочитан или неверен | `WORKER_SPAWN_FAILED`: «Не удалось запустить сетевой процесс» |
| 11 | не создать pipe (имя занято) | то же |
| 12 | не создать Job `sidecars` | то же |
| 13 | приложение не прошло рукопожатие | `INCOMPATIBLE_WORKER` |
| 14 | приложение не подключилось за 30 с | только лог |
| 20 | маршрут невозможен в принципе (конфиг не разобран, сайдкар не найден или не прошёл проверку хэша) | `ROUTE_START_FAILED` с причиной |
| 101 | паника (код Rust по умолчанию) | `WORKER_CRASHED` |

### 6.3 Перезапуск на тех же портах

- **Когда.** Процесс воркера вышел, пока в нём были слушатели, или три подряд пропущенных heartbeat (§7.6). Во втором случае сначала `terminate_job`.
- **Как.** Новый процесс получает новый `worker_id` и ключ, тот же маршрут и ту же генерацию конфигурации. После `route.start` для каждого прежнего слушателя вызывается `listener.open { port: P }` с точным портом, затем `listener.attach_holder`.
- **Бинд того же порта.** Слушатели создаются с `SO_EXCLUSIVEADDRUSE`, чтобы чужой процесс не мог занять порт через `SO_REUSEADDR`. После смерти старого процесса бинд повторяется каждые 100 мс в течение 5 с (TIME_WAIT). Как Windows ведёт себя здесь, проверить на спайке M0. Если порт так и не занят, этот профиль останавливается (`PORT_UNAVAILABLE`), остальные профили маршрута продолжают работать.
- **Бюджет.** Первый перезапуск сразу, затем через 1 с, затем через 4 с. Если за 60 с было 3 перезапуска, маршрут уходит в `Failed`, а все его профили — в `Stopping { RouteLost }` с кодом `WORKER_CRASHED_REPEATEDLY`.
- После перезапуска проверка выхода идёт в фоне. Если страна или часовой пояс выхода отличаются от тех, с которыми запускался браузер, в строке профиля появляется предупреждение «После перезапуска маршрута выход изменился: <было> → <стало>». Профиль не останавливается: утечки нет, расхождение отпечатка с выходом решает пользователь (решение исполнителя спецификации).

### 6.4 Режим без приложения и самозавершение

Воркер следит за связью с приложением по своему pipe, а не по PID родителя: PID приложения после перезапуска другой.

| Ситуация | Что делает воркер |
|---|---|
| Приложение подключено | Завершается только по `shutdown` |
| Связь потеряна (падение или выход с оставлением браузеров) | Режим без приложения. Продолжает обслуживать слушателей, у которых жив держатель (браузер). Слушатель владельца «приложение» закрывается сразу |
| Без приложения: держатель слушателя вышел | Слушатель закрывается (сигнал через `OpenProcess(SYNCHRONIZE)` на PID держателя с проверкой времени создания) |
| Без приложения: слушатель без держателя (запуск прервался до `attach_holder`) | Закрывается через 30 с |
| Без приложения: слушателей не осталось | Через 30 с воркер останавливает сайдкары и завершается с кодом 0. Пауза нужна, чтобы быстро перезапущенное приложение успело подхватить воркер |
| Сайдкары, пока приложения нет | Воркер перезапускает их сам (спецификация 03) |

Простой при живом приложении. Когда у маршрута не осталось слушателей, `RouteActor` вызывает `shutdown` через 30 с, а для Tor через 5 мин: начальная загрузка Tor дорогая (решение исполнителя спецификации).

**Изменение маршрута, который сейчас используется.** Новая конфигурация сохраняется в БД с новой генерацией. Работающий воркер остаётся на старой конфигурации, потому что два воркера с одним ключом WG держать нельзя (04 §3.4). Интерфейс предлагает «Применить сейчас (маршрут перезапустится у N профилей)» или «Позже». «Применить сейчас» — это перезапуск по §6.3 с новой генерацией и проверкой выхода. Пока изменение не применено, новые запуски на этом маршруте идут через работающий воркер, а маршрут помечен «изменения не применены». Тексты и вид задаёт спецификация 07.

### 6.5 Реестр портов

Правило из 04 §7 и §15: порт слушателя нельзя отдать другому профилю, пока жив браузер, который на него настроен. Иначе трафик профиля A уйдёт в маршрут B.

- `PortRegistry` (актор в `hp-core`) хранит `port → { owner: Profile(id, session) | App, state: Active | Orphaned }`.
- Порт попадает в реестр, когда слушатель открылся. Он остаётся там, пока жив браузер-держатель, даже если воркер умер (`Orphaned`).
- Каждый `listener.open { port: 0 }` передаёт `avoid_ports`, то есть все занятые порты реестра. Если ОС выдала порт из этого списка, воркер переоткрывает сокет, до 16 попыток.
- `PortRegistry::all_local_ports()` отдаёт все наши loopback-порты: слушатели, MCP HTTP, CDP-прокси. Список нужен для `--aliasmode-closed-loopback-ports` (спецификация 02).
- Порты браузеров-сирот (§8.3), которые известны по их командной строке или `user.js`, тоже резервируются, пока сирота не убит.

---

## 7. IPC: приложение и воркер

### 7.1 Транспорт и защита канала

- **Windows: named pipe, сервер в воркере, клиент — приложение.** Так приложение после своего падения может подключиться к живому воркеру заново. Если бы сервером было приложение, канал умирал бы вместе с ним. По той же причине сервер канала `memfs` — сам процесс `memfs` (09 §8.7).
- **Имена каналов.** `inst` — первые 16 hex-символов SHA-256 от строки `<SID пользователя>|<канонический путь корня данных в нижнем регистре>` (корень данных — спецификация 08 §1.3; там же, в §1.5, это значение называется `instance-id`). При установке это `%LOCALAPPDATA%\HiddenPool`: все данные приложения, включая базу и `settings.toml`, лежат там, перемещаемого корня `%APPDATA%` больше нет (главный документ §13). SID нужен потому, что пространство имён pipe общее для всех сеансов машины. Путь нужен, чтобы установленная и портативная копии не мешали друг другу.

  | Канал | Имя |
  |---|---|
  | воркер | `\\.\pipe\hiddenpool-<inst>-w-<worker_id без дефисов>` |
  | `memfs` | `\\.\pipe\hiddenpool-<inst>-m-<profile_id без дефисов>`; пустой том самопроверки — то же с суффиксом `-s` (09 §8.7). Полный ID, потому что первые символы у тысяч профилей могут совпасть |
  | управление приложением | `\\.\pipe\hiddenpool-<inst>-ctl` |
  | MCP-мост | `\\.\pipe\hiddenpool-<inst>-mcp` |
  | std-потоки детей (§3.2) | `\\.\pipe\hiddenpool-<inst>-io-<128 бит hex>` |
  | конфиг hysteria (одноразовый, сервер — воркер, клиент — только PID запущенной hysteria; 03 §5.8) | `\\.\pipe\hiddenpool-hy-<128 бит hex>.yaml`; окончание `.yaml` нужно hysteria для выбора разбора, имя случайное, поэтому `inst` не нужен |

- **Защита.** Дескриптор безопасности `O:<SID>D:P(A;;GA;;;<SID>)`: защищённый DACL, полный доступ только текущему пользователю, без наследования ACE. Создаётся в `hp-platform` через `ConvertStringSecurityDescriptorToSecurityDescriptorW` и передаётся в `tokio::net::windows::named_pipe::ServerOptions::create_with_security_attributes_raw`. Это `unsafe`, поэтому код живёт в `hp-platform`. Обязательны `first_pipe_instance(true)` (если имя уже кто-то занял, ошибка и выход с кодом 11, без подключения к чужому серверу) и `reject_remote_clients(true)`.
- **Ключ сеанса.** 32 случайных байта. Воркер и `memfs` получают его через stdin, приложение хранит в файле состояния (§8.1) и предъявляет в `hello`. Сравнение в постоянное время (`subtle`). Ключ не защищает от вредоносного процесса того же пользователя: такой процесс может прочитать и файл состояния, и файлы профилей (06 §B6 признаёт то же). Ключ защищает от путаницы: вторая копия приложения или старая версия не подключится к чужому воркеру.
- **Unix (этап 2):** UDS с теми же именами в каталоге из §3.5.

### 7.2 Кадрирование

- Кадр — это 4 байта длины N (u32, big-endian), за которыми идут N байт UTF-8 JSON.
- Допустимо 1 ≤ N ≤ 1 МиБ. Ноль, превышение или невалидный UTF-8 считаются ошибкой протокола: соединение закрывается, в лог пишется `warn`.
- Реализация — `tokio_util::codec::LengthDelimitedCodec` с `max_frame_length = 1 << 20` и `length_field_length = 4`.
- Тем же кадрированием пользуется канал управления (§7.8).

### 7.3 JSON-RPC 2.0

- Запрос: `{"jsonrpc":"2.0","id":<u64>,"method":"<имя>","params":{...}}`. Ответ: `{"jsonrpc":"2.0","id":<u64>,"result":{...}}` или `{"jsonrpc":"2.0","id":<u64>,"error":{"code":<i32>,"message":"<англ. текст для лога>","data":{...}}}`. Уведомление — запрос без `id`.
- Обе стороны могут слать уведомления. Запросы шлёт только клиент, то есть приложение.
- В работе на одном соединении не больше 64 запросов. Сверх этого клиент сам отвечает `Busy` без отправки.
- Коды ошибок:

| Код | Имя | Когда |
|---|---|---|
| -32700, -32600, -32601, -32602, -32603 | стандартные | разбор, запрос, метод, параметры, внутренняя ошибка |
| -32001 | `NotReady` | маршрут ещё не `Ready` |
| -32002 | `PortUnavailable { port }` | точный порт занят |
| -32003 | `RouteFailed { kind: auth / unreachable / protocol / sidecar }` | — |
| -32004 | `ListenerNotFound` | — |
| -32005 | `Unauthorized` | неверный ключ в `hello` |
| -32006 | `IncompatibleVersion { worker: {major, minor} }` | — |
| -32007 | `Busy` | — |
| -32008 | `HandshakeRequired` | любой метод до `hello` |
| -32010 | `CommandFailed` | канал `-ctl` (§7.8): команда шины вернула ошибку, `CommandError` лежит в `data` |

### 7.4 Рукопожатие и версии

- Первый кадр клиента — `hello`. Он должен прийти за 5 с после подключения, иначе соединение закрывается.
  - `params`: `{ "proto": "hp.worker", "major": 1, "minor": 0, "app_version": "0.1.0", "session_key": "<base64>" }`.
  - `result`: `{ "major": 1, "minor": 0, "worker_version": "0.1.0", "worker_id": "<uuid>", "route_id": "<uuid>", "route_generation": 3, "state": "<route_state>" }`.
- **Совместимость.** Мажорные версии должны совпадать. Минорная версия растёт при добавлении необязательных полей и методов. Обе стороны игнорируют неизвестные поля (без `deny_unknown_fields`) и не вызывают методы, которых нет в минорной версии собеседника. Удаление или смена смысла поля или метода повышает мажорную версию.
- Схемы всех методов закреплены золотыми JSON-файлами в `crates/hp-ipc/tests/golden/worker/`. Случайное изменение протокола ломает тест.
- **Канал `memfs`** устроен так же: кадрирование §7.2, JSON-RPC §7.3, `hello` с `"proto": "hp.memfs"` и ключом сеанса, те же правила версий. Методы и события (`ready`, `progress`, `watch`, `seal`, `sealed`, `seal_failed`, `retry_seal`, `discard`, `stats`) задаёт 09 §8.7, золотые файлы лежат в `crates/hp-ipc/tests/golden/memfs/`. Ключи по этому каналу не ходят никогда (§7.7).

### 7.5 Методы и уведомления

Запросы приложения к воркеру:

| Метод | Параметры | Результат | Тайм-аут |
|---|---|---|---|
| `hello` | §7.4 | §7.4 | 5 с |
| `route.start` | `{}` (конфигурация уже в bootstrap) | `{ state: "ready" }` | по типу маршрута (§5.3) |
| `listener.open` | `{ listener_id, owner: {kind:"profile", profile_id, session_id} \| {kind:"app"}, port: 0 \| P, avoid_ports: [u16], udp: "auto" \| "off", tcp_persona?: "windows" \| "macos" \| "linux", http_connect: bool }` (`tcp_persona` и `http_connect` — спецификация 03 §8.8 и §3.5) | `{ port }` | 5 с (+5 с на повторы бинда при точном порте) |
| `listener.attach_holder` | `{ listener_id, pid, created }` (`created` — FILETIME u64) | `{}` | 2 с |
| `listener.close` | `{ listener_id }` | `{}` | 5 с |
| `route.check` | `{ listener_id?, parts: ["exit","latency","udp","ipv6"], timeout_ms }`; для Tor `listener_id` обязателен (выход зависит от изоляции профиля) | `CheckReport` из спецификации 03 §8.1 без поля `geo` | `timeout_ms` + 2 с |
| `stats.subscribe` | `{ interval_ms: 1000 }` | `{}` | 2 с |
| `state.dump` | `{}` | `{ route_state, route_generation, listeners: [{listener_id, owner, port, holder?: {pid, created}}], sidecars: [{name, pid, state}] }` | 2 с |
| `health` | `{}` | `{ state, uptime_s, listeners, wg_last_handshake_s?, sidecars_ok: bool }` | 2 с |
| `shutdown` | `{ grace_ms }` | `{}`, затем выход | `grace_ms` + 2 с |

`route.check` возвращает сырые IP. Гео, ASN и часовой пояс определяет приложение по своей MMDB (решение исполнителя спецификации: база загружена в память один раз и не размножается по воркерам). Состав проб и форму `CheckReport` задаёт спецификация 03 §8.

Уведомления воркера приложению:

| Уведомление | Поля |
|---|---|
| `route.progress` | `{ phase, percent? }` (Tor bootstrap, запуск сайдкара) |
| `route.state` | `{ state: "starting" \| "ready" \| "degraded" \| "failed", reason? }` |
| `listener.state` | `{ listener_id, state: "open" \| "closed", reason? }` |
| `holder.exited` | `{ listener_id, pid }` |
| `stats.tick` | `{ listeners: [{ listener_id, up_bytes, down_bytes, active_conns, udp_assocs, rejected }] }` (накопленные с открытия; `rejected` — отказы по лимитам спецификации 03 §2.9) |
| `route.problem` | `{ code, detail }`: ошибка уровня маршрута (отказ авторизации, сайдкар упал), не чаще раза в 10 с на один код (спецификация 03) |
| `route.exit_changed` | `{ old: {v4, v6}, new: {v4, v6} }`: периодическая сверка выхода увидела новый IP (спецификация 03 §8.6) |

### 7.6 Тайм-ауты и heartbeat

- Тайм-ауты запросов перечислены в §7.5. Если тайм-аут истёк, клиент считает запрос проваленным, а пришедший позже ответ отбрасывает.
- Heartbeat: каждые 5 с приложение шлёт `health`. Ответ должен прийти за 2 с. Три пропуска подряд значат, что воркер завис: `terminate_job` и перезапуск (§6.3).
- Воркер своего heartbeat не шлёт: разрыв связи он видит как EOF или ошибку pipe и уходит в режим без приложения (§6.4).

### 7.7 Как передаются секреты

- Единственный путь секретов от приложения к воркеру — **stdin при запуске**, в составе bootstrap (главный документ §6.2). По pipe секреты не ходят никогда. Это проверяется типами: у `Secret<T>` нет реализации `Serialize`, а `Bootstrap` сериализуется своим сериализатором через `Secret::expose_for_bootstrap()`. Ни один тип параметров методов §7.5 не содержит `Secret`.
- Bootstrap (тип `WorkerInit`; сетевые поля `route`, `hops`, `bootstrap_dns`, `probes`, `first_sidecar_start` и `state_dir` задаёт спецификация 03 §2.2; `run_dir` — каталог `run\` корня данных (§8.1), нужен только запасному файлу конфига hysteria, 03 §5.8):
  ```json
  {
    "proto": { "major": 1, "minor": 0 },
    "worker_id": "…", "route_id": "…", "route_generation": 3,
    "pipe_name": "\\\\.\\pipe\\hiddenpool-<inst>-w-<id>",
    "session_key": "<base64>",
    "route": { "...": "RouteSpec из hp-domain, с секретами (спецификация 03)" },
    "hops": [],
    "bootstrap_dns": "system",
    "probes": { "...": "эхо-сервисы, STUN, generate_204 из подписанного индекса (спецификация 03 §8.2)" },
    "first_sidecar_start": false,
    "tools": { "xray": { "path": "…", "sha256": "…" } },
    "state_dir": "…",
    "run_dir": "…",
    "log": { "dir": "…", "level": "info" },
    "runtime": { "worker_threads": 2 }
  }
  ```
- Воркер передаёт секреты сайдкарам мимо обычных файлов (главный документ §9): Xray получает конфиг через stdin (`xray -config stdin:`, 04 §12), hysteria читает его только по пути, поэтому получает путь одноразового named pipe; запасной путь, если pipe не пройдёт спайк M0, — временный файл с доступом только для пользователя, удаляемый сразу после чтения (спецификация 03). Браузер секретов не получает вообще: вход SOCKS5 без пароля (главный документ §9).
- Если секреты маршрута изменились, воркер перезапускается (§6.4, изменение маршрута). Дослать новые секреты в живой воркер нельзя.
- **Процесс `memfs`** получает ключи данных профиля тем же путём: только stdin при запуске, тип `MemfsInit` с ключами в `Secret` и своим сериализатором (09 §8.7). По каналу `hp.memfs` ключи не ходят никогда, в файл состояния не пишутся. Пароль профиля не покидает процесс приложения вовсе (§4.2, 09 §3.6).

### 7.8 Канал управления приложением и MCP-канал

- **`-ctl` (сервер — приложение).** Кадрирование и JSON-RPC такие же, `proto = "hp.control"`, ключа нет: ОС пускает только текущего пользователя.

  | Метод | Назначение |
  |---|---|
  | `hello` | версии |
  | `app.activate { argv }` | второй запуск приложения: показать окно (§9.2) |
  | `bus.list` | список команд для `hiddenpool cli --list`, без команд с `ui_only` (§4.2) |
  | `bus.dispatch { name, params, request_id, yes: bool }` | `Caller::Cli` |
  | `bus.wait { op_id, timeout_ms }` | `--wait` |

- **`hiddenpool cli`.** Окну нужна подсистема Windows GUI, а такая программа не может писать в терминал, из которого запущена: `>` в cmd и PowerShell даёт пустой файл, `AttachConsole` этого не исправляет (спайк M0, G23). Поэтому рядом лежит маленькая консольная программа `hiddenpool-console.exe`, которую установщик кладёт как `hiddenpool.com`: терминал находит её первой. Команду `cli` она выполняет сама, с остальными аргументами запускает `hiddenpool.exe`. Если приложение не запущено, CLI выходит с кодом 3 и пишет «HiddenPool не запущен. Запустите приложение и повторите». Коды выхода CLI: 0 успех, 1 ошибка команды (в stderr код и текст), 2 неверные аргументы, 3 приложение не запущено, 4 нужно подтверждение (`--yes`).
- **`-mcp` (сервер — приложение, `hp-mcp`).** Протокол, рукопожатие и права описывает спецификация 06. Архитектура задаёт только имя и защиту канала (§7.1) и автозапуск приложения (§9.6).

---

## 8. Файл состояния, подхват после сбоя, сироты

### 8.1 Формат и запись

- Путь: `%LOCALAPPDATA%\HiddenPool\run\state.json`, в портативном режиме `<каталог данных>\run\state.json` (спецификация 08). Как и все данные приложения, файл лежит в `%LOCALAPPDATA%`, а не в перемещаемом профиле Windows (главный документ §13).
- Пишет только актор `StateFileWriter`. Запись атомарная: `state.json.tmp`, затем `FlushFileBuffers`, затем `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)`.
- Изменения в пределах 50 мс сливаются в одну запись. Исключение — **запись перед запуском** (write-ahead): сеанс в фазе `launching`, воркер без PID и `memfs` без PID записываются синхронно до `spawn`. Так после падения между `spawn` и записью PID остаётся след, по которому процесс находится (§8.3).

```json
{
  "format": 1,
  "inst": "9f2c4a1b0e7d3c55",
  "app": { "pid": 4120, "created": 133789123456789012, "version": "0.1.0", "started_at": "2026-12-13T10:00:00Z" },
  "workers": [
    {
      "worker_id": "…", "route_id": "…", "route_generation": 3,
      "pid": 5012, "created": 133789123460000000, "exe": "C:\\Users\\<user>\\AppData\\Local\\Programs\\HiddenPool\\hiddenpool.exe",
      "pipe": "\\\\.\\pipe\\hiddenpool-9f2c4a1b0e7d3c55-w-…",
      "session_key": "<base64>",
      "proto": { "major": 1, "minor": 0 },
      "listeners": [ { "listener_id": "…", "owner": { "kind": "profile", "profile_id": "…", "session_id": "…" }, "port": 50123 } ]
    }
  ],
  "sessions": [
    {
      "session_id": "…", "profile_id": "…",
      "engine": "aliasmode", "engine_version": "159.0.8154.34-aliasmode.1",
      "launch_mode": "normal", "phase": "running",
      "pid": 6020, "created": 133789123470000000, "exe": "…\\chrome.exe",
      "profile_dir": "…\\profiles\\<uuid>\\browser",
      "worker_id": "…", "listener_id": "…", "port": 50123,
      "applied_extensions": { "items": [ { "extension_id": "…", "version_id": "…", "browser_id": "…" } ], "fingerprint": "<sha256>" },
      "started_at": "2026-12-13T10:01:00Z"
    }
  ],
  "memfs": [
    {
      "profile_id": "…", "pid": 7104, "created": 133789123480000000,
      "exe": "…\\hiddenpool.exe", "pipe": "\\\\.\\pipe\\hiddenpool-9f2c4a1b0e7d3c55-m-…",
      "session_key": "<base64>", "proto": { "major": 1, "minor": 0 },
      "mount": "…\\profiles\\<dir_name>\\work", "archive_gen": 14,
      "phase": "ready", "started_at": "2026-12-13T10:01:00Z"
    }
  ]
}
```

- `created` — время создания процесса (FILETIME, интервалы по 100 нс от 1601 года) из `GetProcessTimes`. Пара (PID, `created`) однозначно определяет процесс.
- Ключ сеанса в файле не шифруется. Файл лежит в каталоге пользователя, обоснование в §7.1.
- `applied_extensions` — набор расширений, с которым запущен браузер, и его отпечаток (05-extensions §8.3). По нему после подхвата работают пометка «изменится при перезапуске» и защита файлов от сборщика версий (05 §4.3).
- **Зашифрованные профили** (09 §5.5). Запись сеанса такая же, как у незашифрованного профиля, но `profile_dir` указывает на `work\browser`. Путь движка и версия в ней допустимы: пока профиль работает, рабочая копия всё равно открыта. После остановки браузера запись удаляется. Запись `memfs` (формат 09 §8.7, `phase`: `loading`, `ready`, `sealing`, `seal_failed`) живёт от записи перед запуском до `sealed` или `discard`. Ключей данных в файле нет никогда. Если режим «в памяти» не вошёл в v1, списка `memfs` нет; читатель принимает файл и без него (`#[serde(default)]`), `format` остаётся 1.
- **Повреждённый файл** (не разбирается или `format` неизвестен) переименовывается в `state.json.bad-<UTC-время>`. Подхват тогда идёт только через поиск сирот (§8.3), и пользователь видит уведомление «Файл состояния повреждён, процессы найдены по признакам».

### 8.2 Подхват при старте

Подхват выполняется после открытия БД и до того, как ядро начнёт принимать команды для затронутых профилей. Затронуты профили из файла состояния и все зашифрованные профили (строка `profile_seal` или папка `sealed\`). Такие профили стоят в `Reattaching`, и команды к ним ждут до 30 с. Подхват работает в фоне, окно уже показано.

1. **Проверка процессов.** Для каждой записи `probe()`: PID, время создания, путь образа. Результат — `Alive`, `Dead` или `Reused` (последний считается как `Dead`).
2. **Воркеры.** У живого воркера подключение к его pipe, `hello` с ключом, `state.dump`. Ошибка рукопожатия или `IncompatibleVersion` → `terminate_job` (Job не открыть, поэтому `TerminateProcess` по `process_tree`), воркер считается мёртвым.
2а. **Процессы `memfs`** (09 §8.7). У живого `memfs` подключение к его каналу, `hello` с ключом, `stats {}`. Ошибка рукопожатия не повод его убивать: в нём единственная копия изменений. Такой профиль остаётся в «Проверка…», пока процесс не выйдет, затем шаг 3б. Дальше по фазе:

   | Фаза `memfs` | Браузер профиля (по шагу 1) | Состояние профиля |
   |---|---|---|
   | `loading`, `ready` | жив, обычный режим | `Running { reattached: true }`, заблокирован: ключи у `memfs`. `watch` отправляется заново |
   | `loading`, `ready` | мёртв, закрылся сам (управляемый режим) или не запускался | `Sealing { recovery: true }`: `memfs` запечатает сам по `watch` или после 10 с без открытых файлов (09 §8.7 п. 5) |
   | `sealing` | — | `Sealing { recovery: true }`, прогресс из `progress` |
   | `seal_failed` | — | `Failed { code }`. Данные в памяти `memfs`; повтор — `retry_seal`, отказ от изменений — `discard` по решению человека |
   | процесс мёртв | жив | браузер остановить по дереву: его файлы пропали. Итог `Failed { MEMFS_CHANGES_LOST }` |
   | процесс мёртв | мёртв | `Failed { MEMFS_CHANGES_LOST }`; архив прошлой остановки цел (09 §7.5) |

   После `sealed` у заблокированного профиля приложение без ключа делает то, что можно без ключа: поколение в базе, уборка младших поколений, повышение конверта по правилу 09 §3.8. Блок настроек обновится при разблокировке (09 §10.2).
3. **Сеансы.** Решение по таблице:

| Браузер | Режим | Воркер | Слушатель в `state.dump` | Действие |
|---|---|---|---|---|
| жив | обычный | жив | есть, порт совпадает | `Running { reattached: true }`. Вызвать `listener.attach_holder` повторно, на случай если прежний вызов не успел дойти |
| жив | обычный | жив | нет | `listener.open { port: P }`. Если не вышло, остановить браузер (`PORT_UNAVAILABLE`) |
| жив | обычный | мёртв | — | новый воркер маршрута, `listener.open { port: P }` (§6.3). Если не вышло, остановить браузер |
| жив | управляемый | любой | — | Канала нет, браузер закрывается сам. Ждать до 10 с, затем остановить по дереву. Итог `Stopped { ExitedWhileAppClosed }` |
| мёртв | любой | жив | есть | `listener.close`. Воркер без слушателей останавливается по правилу простоя при живом приложении: `shutdown` через 30 с, у Tor через 5 мин (§6.4) |
| мёртв | любой | мёртв | — | убрать записи. Итог `Stopped { ExitedWhileAppClosed }` |
| PID не записан (`phase = launching`) | — | любой | — | Найти процесс по `profile_dir` (§8.3). Найден — остановить по дереву: запуск не завершился, его состояние неизвестно. Дальше как «мёртв» |

   У зашифрованного профиля решение по браузеру то же. Подхваченный профиль в режиме «на диске» работает на ключах из сеансовой записи и отмечен «заблокируется после остановки» (09 §7.5); при остановке он запечатывается как обычно. Если браузер мёртв, рабочей копией занимается шаг 3б.

3б. **Зашифрованные профили: уборка и восстановление** по 09 §7.5 для каждого профиля со строкой `profile_seal` или папкой `sealed\`. Порядок обязателен: сначала шаги 1–3, затем поиск сирот (§8.3), затем 09 §7.5. Восстановление решает по тому, живы ли браузер и `memfs`, а браузер-сирота, который ещё пишет в `work\`, должен быть закрыт до того, как его копию запечатают. Профиль, чей `seal.lock` занят (живой `memfs`, в том числе сирота без записи), не трогается до выхода этого процесса. Профиль стоит в `Reattaching` до конца своей проверки; запечатывание брошенной копии идёт уже в `Sealing { recovery: true }`, копия без ключа оставляет профиль в «Ждёт пароля» (строки 40–42 §5.2).
4. **Итог.** Если подхвачен хотя бы один сеанс или есть свежий аварийный отчёт (§11.3), показывается уведомление: «Прошлый сеанс HiddenPool завершился аварийно. Подхвачено профилей: N, остановлено: M». К нему добавляется строка «Зашифровано после сбоя: N» (09 §7.5); профили, которые ждут пароля, видны в строке состояния (09 §12.8). Ссылка «Подробнее» ведёт к журналу.
5. Новый файл состояния записывается с `app.pid` текущего процесса.

### 8.3 Поиск сирот

Сирота — наш процесс, о котором нет записи в файле состояния. Такое бывает при повреждённом файле, при падении между `spawn` и записью PID и при ручном вмешательстве.

- **Как ищем.** `find_processes_under` по каталогам `engines\` и `sidecars\` текущего корня компонентов (`DataRoots.components`; по умолчанию сам корень данных, спецификация 08 §1.1; его можно перенести на другой диск, `paths.components_dir`, §13, 08 §1.6). Отдельно ищутся процессы с образом `hiddenpool.exe` (или `hiddenpool-net.exe`, §2.2) и аргументом `net-worker`, а также `hiddenpool.exe` с аргументами `memfs --profile <id>` (09 §8.7). У браузера-сироты профиль определяется по командной строке: `--user-data-dir=` у AliasMode, `-profile` у Camoucat; у зашифрованного профиля путь ведёт в `work\browser` или `work.selfcheck-*`. Его порт берётся из `--proxy-server=socks5://127.0.0.1:P` у AliasMode или из `user.js` профиля у Camoucat. Проверить на спайке M0, что `sysinfo` читает командную строку процессов того же пользователя на Windows 11.
- **Что делаем.** Порты сирот сразу резервируются в реестре (§6.5). Затем сироты **останавливаются автоматически**: браузеры по дереву, воркеры через `TerminateProcess`, сайдкары умирают вместе со своими воркерами. После этого показывается уведомление: «Найдены и закрыты процессы без контроля HiddenPool: профили <имена>, сетевых процессов N». Решение исполнителя спецификации. Причина: у сироты нет гарантии kill-switch, а ждать решения человека значит оставить окно для утечки (анти-цели главного документа §2).
- **Сирота `memfs` не останавливается** (09 §8.7 п. 5): в ней единственная копия изменений, а в сеть она не ходит. Она держит `seal.lock` и сама запечатает профиль, когда на томе не останется открытых файлов. Приложение следит за её выходом (`wait_exit` по найденному PID), профиль до этого остаётся в «Проверка…», затем идёт 09 §7.5. Сирот-браузеров на её томе останавливают как обычно, после чего `memfs` запечатывает.
- Поиск идёт в фоне при каждом старте, после подхвата и до восстановления зашифрованных профилей (§8.2, шаг 3б). Задержкой старта он не считается.
- В конце поиска удаляются запасные файлы конфигурации hysteria `run\hy-<worker_id>.yaml`, если воркера с таким `worker_id` нет среди живых (03 §5.8). Пока приложение работает, такой файл удаляет супервизор, как только видит смерть воркера.

---

## 9. Старт, выход, трей, один экземпляр, обновление

### 9.1 Порядок старта приложения

Все ошибки запуска собраны в одном типе (`hp-app/src/start_error.rs`): в журнал идёт английская причина, человек читает текст на своём языке из `locales`. Пока `settings.toml` не прочитан, это язык Windows, потом язык из настроек. Ни одна ошибка запуска не остаётся только в stderr: у оконной программы его никто не видит.

| # | Шаг | Ошибка | Что видит пользователь | Что дальше |
|---|---|---|---|---|
| 1 | Разбор аргументов (`clap`) | неверные аргументы | для GUI окно ошибки с текстом `clap`; для CLI текст в stderr и код 2 | выход |
| 1а | Аварийные отчёты Windows без кучи (`wer::no_heap_in_reports`, §11.3). Делается до того, как в памяти появятся ключи и секреты | — | — | — |
| 2 | `AppPaths` (спецификация 08), создание каталогов | нет прав на запись, диск полон | нативное окно `MessageBoxW`: «Нет доступа к папке <путь>: <причина>. Проверьте права или освободите место» | выход с кодом 1 |
| 3 | Блокировка экземпляра (§9.2) | занято | — | активировать первый экземпляр, выход с кодом 0 |
| 4 | Логирование (§12) | не открыть файл лога | лог только в память, плашка в окне | продолжить |
| 5 | `settings.toml` (§13) | не разбирается | плашка «Файл настроек повреждён, применены значения по умолчанию. Старый файл: <путь>» | продолжить |
| 6 | tokio runtime (§10.1) | — | — | — |
| 7 | БД и миграции (спецификация 08) | заблокирована, повреждена, миграция не прошла | окно ошибки с действиями из спецификации 08 (резервная копия, путь к логу) | выход с кодом 1 |
| 8 | Ядро: сервисы, лимиты, акторы | — | — | — |
| 9 | Одна фоновая задача, строго по порядку: подхват (§8.2, шаги 1–3), поиск сирот (§8.3), уборка и восстановление зашифрованных профилей (§8.2, шаг 3б; 09 §7.5) | — | профили в «Проверка…»; затем «Шифрование после сбоя», «Ждёт пароля» | в фоне |
| 10 | GPUI: окно (если нет `--background`) и трей. Скрытое окно для сообщений о завершении сеанса Windows (§9.7) | окно не создаётся (D3D11) | `MessageBoxW` с путём к логу | выход с кодом 1 |
| 11 | MCP-сервер, если включён (`mcp.enabled` в БД, §13; после установки выключен, спецификация 06) | порт занят | уведомление со ссылкой на настройки MCP | продолжить без HTTP-транспорта |
| 12 | Проверка обновлений (спецификация 08) | — | — | в фоне |

### 9.2 Один экземпляр

- Один экземпляр работает на один каталог данных. Установленная и портативная копии могут работать одновременно, у каждой свои данные.
- **Блокировка.** Файл `<корень данных>\instance.lock` (спецификация 08 §1.1, §1.5; при установке это `%LOCALAPPDATA%\HiddenPool`, главный документ §13), `std::fs::File::try_lock()` (стабилен в Rust 1.89). Ресурс держит открытый файл, а не его содержимое, поэтому ОС снимает блокировку при любом завершении процесса.
- **Второй запуск.** Подключиться к `-ctl` (3 с), `app.activate { argv }`, выйти с кодом 0. Первый экземпляр показывает и поднимает окно, даже если оно было скрыто в трей.
- **Первый экземпляр завис** (блокировка есть, `-ctl` не ответил за 3 с): окно «HiddenPool уже запущен, но не отвечает. Завершите процесс hiddenpool.exe без аргументов в диспетчере задач и запустите снова». Выход с кодом 1. Воркеры и браузеры в этом совете не названы: убивать их не нужно.
- Воркеры, `memfs`, `mcp` и `cli` блокировку не берут. Служебные подкоманды (§2.2) пробуют её взять: `instance-status` и `uninstall-cleanup` при занятой блокировке выходят с кодом 3, `rollback-apply` ждёт её освобождения до 30 с, иначе код 2 (08 §1.5, §7.7). Свободная блокировка не значит, что наших процессов нет: воркеры, `memfs` и браузеры живут и без приложения. Поэтому `uninstall-cleanup` перед удалением файлов проверяет по файлу состояния (§8.1) живые процессы `memfs`, воркеры и браузеры и ждёт их выхода или говорит об этом пользователю; пока они живы, она ничего не удаляет и выходит с кодом 4 (08 §1.5, §6.4).

### 9.3 Окно и трей

- **Трей** создаётся `tray-icon` 0.28.0 на главном потоке GPUI: на Windows ему нужен цикл сообщений на своём потоке, и у GPUI он есть (05 §12). Иконка живёт от старта до выхода.
- **Меню трея** (главный документ §14; состав, порядок и тексты задаёт спецификация 07 §10):
  - «Открыть HiddenPool»;
  - заголовок «Запущено: N»;
  - до 15 запущенных профилей, у каждого подменю «Остановить»;
  - если профилей больше, пункт «Ещё N…» открывает окно с фильтром «запущенные»;
  - «Остановить все»;
  - «Заблокировать все» (`profile_lock { all: true }`, 09 §12.8); недоступен, если открытых зашифрованных профилей нет;
  - «Ждёт подтверждения: N» и «Остановить всех агентов» (спецификация 06);
  - «Выход».

  Меню пересобирается по событиям `ProfileRuntime` и `ProfilesChanged` (блокировка, §4.7), не чаще раза в 500 мс. Левый клик по иконке показывает окно.
- **Закрытие окна (×).** Пока `app.close_to_tray` не задан (так после установки), первое закрытие показывает вопрос «Что делать дальше?» из спецификации 07 §8.2; ответ сразу записывается в `app.close_to_tray`, поменять его можно в настройках. При `app.close_to_tray = true` окно закрывается совсем, а приложение работает дальше рядом с часами и открывает новое окно по клику на значок, из меню или при втором запуске. Скрытое окно не держим: оно занимало бы память видеокарты. Системного уведомления при закрытии нет, о значке рядом с часами говорит сам вопрос. Раздел и открытая часть настроек помнятся вне окна.
- **Трей недоступен** (`tray-icon` вернул ошибку, например не запущен Explorer): в лог пишется `warn`, `close_to_tray` перестаёт действовать, в настройках показывается «Значок в трее недоступен». Как ведёт себя иконка при перезапуске Explorer (сообщение `TaskbarCreated`), проверить на спайке M0.

### 9.4 Выход

Выход запускается пунктом «Выйти» в трее, `Ctrl+Q`, крестиком при `close_to_tray = false` или командой `app_quit`.

Зашифрованные профили при выходе останавливаются и запечатываются всегда, в том числе при `keep_browsers_on_exit = true` (главный документ §6.1, §13.1; 09 §9.3): после выхода ключей в памяти нет, и зашифровать рабочую копию было бы нечем.

- **`app.keep_browsers_on_exit = false`** (по умолчанию, главный документ §6.1). Если запущены профили, появляется диалог «Выйти и остановить N профилей?» с кнопками «Выйти» и «Отмена» (тексты — спецификация 07 §10). Если среди них есть зашифрованные, диалог дополняется текстом 09 §9.3: шифрование перед выходом может занять около минуты. Затем:
  1. Остановка всех профилей по §5.4. Одновременно останавливается до 16 профилей, у каждого 10 с на мягкую фазу. Окно прогресса «Останавливаем профили: K из N». Через 15 с в нём появляется кнопка «Завершить принудительно» (`Kill` оставшимся). Общий предел 60 с, после него `Kill` автоматически. Профили в `Unsealing` отменяются (строка 32 §5.2). Предел 60 с относится только к остановке браузеров, не к запечатыванию.
  1а. **Дождаться запечатывания** (09 §9.3): очередь лимитера `Seal` пуста, и все `memfs` прислали `sealed`. Окно прогресса «Шифрование перед выходом: 2 из 3, 1,1 из 2,4 ГБ». Предела по времени нет: прерывать шифрование ради быстрого выхода нельзя, по умолчанию выход ждёт шифрования. Через 15 с появляется кнопка «Выйти, не дожидаясь» с прямым предупреждением: браузеры всё равно остановятся, но открытая копия останется на диске до следующего запуска HiddenPool, и он зашифрует её сам по сеансовой обёртке ключа (09 §3.7). Текст кнопки и предупреждения ведёт 09 §9.3, 07 §10 ссылается туда же. Это сознательный выбор человека. Кнопка отменяет запечатывание на диске под `seal.lock` (`.tmp` удаляется). Открытые копии остаются вместе с сеансовой записью, их запечатает следующий старт (§8.2, шаг 3б). Процессы `memfs` доводят запечатывание сами (09 §8.7 п. 5), их записи остаются в файле состояния. Ошибка запечатывания показывает диалог 09 §9.3 с кнопками «Открыть папку», «Выйти» и «Отмена»; «Выйти» оставляет копию до следующего старта.
  2. `shutdown` всем воркерам с `grace_ms = 3000`. Воркер, не ответивший за 5 с, получает `terminate_job`.
  3. MCP-сервер останавливается, канал `-mcp` закрывается. Подключённые мосты получают ошибку «HiddenPool завершает работу».
  4. Хранилище сбрасывается на диск (спецификация 08). Файл состояния пишется с пустыми списками, кроме записей `memfs`, которые ещё не прислали `sealed` (после «Выйти, не дожидаясь»).
  4а. `SessionKeys` очищается: ключи данных, KEK и расшифрованные настройки всех профилей обнуляются (09 §9.3).
  5. Лог сбрасывается, блокировка снимается, `cx.quit()`.
- **`app.keep_browsers_on_exit = true`.** Диалог есть, только если при выходе что-то закроется: запущены зашифрованные профили или профили в управляемом режиме. Он перечисляет эти профили по именам. Зашифрованные остановятся и зашифруются (диалог 09 §9.3 «Выйти из HiddenPool?» с кнопками «Отмена» и «Остановить и выйти»), управляемые закроются сами при разрыве pipe (02 §8). Если есть и те и другие, оба списка стоят в одном диалоге; тексты ведёт 07 §10 (про шифрование — 09 §9.3). Иначе диалога нет. Шаг 1 останавливает только зашифрованные профили, по тем же правилам, затем шаг 1а. Шаги 3–5 выполняются, шаг 2 нет. Хэндлы Job закрываются без убийства процессов, файл состояния сохраняет записи остальных сеансов, воркеров и `memfs`. Воркеры видят разрыв связи и уходят в режим без приложения; воркеры, у которых не осталось слушателей, завершатся сами (§6.4). Браузеры в управляемом режиме закрываются сами при разрыве pipe (§3.4); подпись к настройке говорит об этом и о зашифрованных профилях (07 §8.2, текст 09 §9.3). При следующем старте оставшиеся процессы подхватывают (§8.2).
- Вся остановка выполняется **до** `cx.quit()`: на macOS возврата из цикла GPUI может не быть.

### 9.5 Обновление при работающих браузерах

Механизм загрузки, проверки и установки описывает спецификация 08. Архитектура задаёт шлюз:
- Обновление устанавливается только при **нуле** запущенных профилей, воркеров, профилей в очереди запечатывания и процессов `memfs` (главный документ §15, 09 §9.3). Воркеры и `memfs` работают из того же `hiddenpool.exe`, а запущенный exe на Windows заблокирован.
- Пользователь нажал «Установить», а профили запущены. Диалог и тексты задаёт спецификация 07 §8.2, механизм — спецификация 08 §7.5. Кнопки «Остановить браузеры и обновить», «Дождаться закрытия браузеров», «Позже». После «Установить» обновление ставится само, когда всё перечисленное закроется, или сразу, если пользователь согласился всё остановить (главный документ §15).
  - «Остановить браузеры и обновить»: §9.4 с `keep_browsers_on_exit` = false, включая шаг 1а, затем установщик. Кнопки «Выйти, не дожидаясь» в этом пути нет: установщик всё равно ждёт запечатывания и выхода всех `memfs`.
  - «Дождаться закрытия браузеров»: ядро в состоянии `UpdatePending`. Запускать профили можно. Когда число профилей, воркеров, профилей в очереди запечатывания и процессов `memfs` станет 0 (воркеры доживают простой, §6.4), установка начинается сама (главный документ §15: «обновление ждёт, пока они закроются»; спецификация 08 §7.5). В строке состояния до этого «Обновление ждёт закрытия N профилей» с `[Отменить]`; N считает их вместе (09 §9.3).
- При `keep_browsers_on_exit = true` и ожидающем обновлении «Выйти» предупреждает: «Обновление установится после остановки всех профилей».
- Процессы `hiddenpool mcp`, которые запустили MCP-клиенты, тоже держат exe открытым и могут жить сколько угодно. Установщик должен заменять exe через переименование работающего файла (спецификация 08). Ждать завершения мостов нельзя.
- Протокол воркера при этом защищён рукопожатием (§7.4): если старый воркер всё же встретит новое приложение, оно его распознает.

### 9.6 Запуск приложения MCP-мостом

`hiddenpool mcp` не нашёл канал `-mcp`, а настройка «Запускать HiddenPool по запросу stdio-клиента» включена (`mcp.start_app_for_stdio` в `settings.toml` корня данных, §13; по умолчанию да, спецификация 06 §3.4; файла нет или он не разбирается — считается включённой). Тогда он запускает `hiddenpool.exe --background --started-by=mcp-shim` отдельным процессом: через `hp_platform::spawn` с `job: JobSpec::None`, процесс не привязан к мосту. Окружение — `Inherit` с обычной очисткой (§3.2): переменные `HIDDENPOOL_*`, в том числе токен клиента `HIDDENPOOL_MCP_TOKEN` (главный документ §12), до приложения не доходят. Поэтому корень данных, который мост вычислил не по умолчанию (08 §1.3), он передаёт приложению явным `--data-dir`. Если сам мост находится в Job MCP-клиента и этот Job разрешает выход, приложение создаётся с `CREATE_BREAKAWAY_FROM_JOB` (§3.3). Иначе закрытие MCP-клиента убило бы приложение, а вместе с ним и браузеры. Затем мост ждёт канал до 30 с, повторяя попытку каждые 250 мс (спецификация 06 §3.4). Приложение в фоне показывает только трей и системное уведомление «HiddenPool запущен MCP-клиентом». Исключение — портативный режим с паролем секретов: открывается окно ввода пароля, а мост до разблокировки получает `APP_LOCKED` (06 §3.4). Если MCP выключен (`mcp.enabled = false`; так и после установки, пока не создан первый токен клиента, §13), мост получает ошибку `MCP_DISABLED`, и MCP-клиент видит её текст (тексты для модели на английском задаёт спецификация 06), а приложение остаётся в трее. Решение исполнителя спецификации, оно закрывает вопрос 00-gaps G21. Причина: агентам нужна работа без ручного старта окна, а значок в трее и уведомление не прячут запуск от человека.

### 9.7 Выключение Windows

При выключении, перезагрузке и выходе из учётной записи Windows завершает процесс без видимого окна через 5 с, и отменить это он не может (09 §7.6 по документации Microsoft). Важно это только для открытых рабочих копий зашифрованных профилей. Решение (09 §7.6):
- **Скрытое окно.** `hp_platform::shutdown::HiddenWindow` — окно верхнего уровня, которое не показывается, на своём потоке со своим циклом сообщений. Оно только принимает `WM_QUERYENDSESSION` и `WM_ENDSESSION` (окна `HWND_MESSAGE` этих широковещательных сообщений не получают) и передаёт их ядру через `tokio::sync::mpsc`. Создаётся на шаге 10 §9.1, в том числе при `--background`.
- **Причина задержки** регистрирует главное окно: `shutdown::block_reason(main_hwnd, text)` вызывает `ShutdownBlockReasonCreate` из потока GPUI, создавшего это окно. Текст «HiddenPool шифрует профили», а если открытые копии есть только у `memfs` — «HiddenPool сохраняет профили из памяти» (09 §7.6, §8.7 п. 8). Причина стоит, пока есть открытые копии (запущенные зашифрованные профили, очередь запечатывания, живые `memfs`), и снимается `ShutdownBlockReasonDestroy`, когда их не осталось.
- **`WM_QUERYENDSESSION`.** Обработчик отвечает сразу и выключение не отменяет: задерживает его не ответ, а ожидание в `WM_ENDSESSION` вместе с причиной главного окна (09 §7.6). Если открытых копий нет, больше ничего не делается: обычные браузеры получают завершение сеанса от Windows сами, а записи файла состояния после перезагрузки разберёт подхват (§8.2).
- **`WM_ENDSESSION` с `wParam = TRUE`.** Ядро останавливает зашифрованные профили по §5.4, а обработчик на потоке скрытого окна ждёт, пока опустеет очередь запечатывания и все `memfs` пришлют `sealed`. Если ожидание дольше 5 с, Windows показывает экран выключения с причиной главного окна, и решает пользователь. При `wParam = FALSE` выключение отменено, ничего не делается.
- **Главное окно скрыто** (приложение в трее). Видимого окна нет, и Windows завершит приложение через 5 с. В режиме «на диске» открытые копии остаются вместе с сеансовой записью, их запечатает следующий старт (09 §7.5). В режиме «в памяти» `memfs` по своему скрытому окну сразу начинает запечатывать, но если не успеет, изменения за запуск пропадут (главный документ §13.1, 09 §8.7 п. 8). То же при выборе «Всё равно завершить».
- Проверить на спайке M0 (09 §15): скрытое окно рядом с циклом сообщений GPUI; видна ли причина главного окна на экране выключения Windows 11; сколько Windows реально ждёт.

---

## 10. Связь интерфейса и ядра

### 10.1 Владение tokio runtime

- `hp-app` в `main` создаёт `tokio::runtime::Builder::new_multi_thread().worker_threads(n).thread_name("hp-core").enable_all()`, где `n = clamp(логических ядер / 2, 2, 8)`. Runtime создаётся до запуска GPUI и живёт до конца процесса.
- Ядро стартует на этом runtime и отдаёт `CoreClient`: это `Clone`, внутри `Arc` на отправители акторов.
- В `Global` GPUI кладётся `CoreBridge { rt: tokio::runtime::Handle, core: CoreClient }`. Оба поля неизменяемые хэндлы. Других глобалов, кроме тех, что требует gpui-kit (тема, i18n), нет.
- Подкоманды `net-worker`, `memfs`, `mcp` и `cli` строят свой runtime и GPUI не запускают. У `net-worker` `worker_threads` берётся из bootstrap (по умолчанию 2, 04 §3.4).

### 10.2 Команды из интерфейса

```rust
// внутри обработчика действия, контекст GPUI
let bridge = cx.global::<CoreBridge>().clone();
cx.spawn(async move |this, cx| {
    let result = bridge.rt.spawn(async move { bridge.core.call(Caller::Ui, req).await }).await;
    this.update(cx, |view, cx| view.apply_result(result, cx))
})
.detach();
```

- Будущее ядра выполняется на runtime tokio. GPUI ждёт только `JoinHandle`, а это обычный `Future` (05 §3.6). `async-compat` нужен только там, где будущее с реактором tokio приходится исполнять на исполнителе GPUI. В v1 таких мест нет, и крейт подключается, только если такое место появится.
- `JoinError` (паника задачи ядра) превращается в `CommandError { code: INTERNAL }`.
- Долгие команды получают `op_id`. Дальше прогресс приходит событиями, на `wait` интерфейс не подписывается.
- **Поле пароля.** Значение из поля сразу уходит в `bridge.core.deposit_password(SecretString)` (§4.2), поле очищается, в модели GPUI хранится только билет `PasswordTicket`. Вызов дешёвый и не ждёт ввода-вывода; Argon2id считает уже команда, в `spawn_blocking` (§2.6). Буферы текстового поля GPUI мы не обнуляем и честно это признаём (09 §3.6).

### 10.3 События ядра и модели GPUI

- Одна задача на приложение, `EventPump` (foreground, `cx.spawn`), читает `broadcast::Receiver<CoreEvent>`. Получение `recv().await` работает на любом исполнителе: примитивы `tokio::sync` не привязаны к runtime (05 §3.6).
- **Пакетирование.** Первое событие открывает окно в 80 мс. Пока окно открыто, события собираются из канала без ожидания (`try_recv`) и по таймеру `cx.background_executor().timer(...)`. Потом за один `update` пакет раскладывается по моделям, и каждая затронутая модель делает один `cx.notify()`. 05 §3.10 рекомендует пакеты 50–100 мс, и критерий спайка (500 статусов по 10 раз в секунду) проверяется именно на этом окне.
- **Модели** (`Entity`) в `hp-app`: `ProfilesStore` (нормализованно: `Vec<ProfileId>` в порядке сортировки и `HashMap<ProfileId, RowVm>`, 05 §10.2), `RoutesStore`, `OperationsStore`, `ApprovalsStore`, `NotificationsStore`, `SettingsStore`. Таблица читает только видимые строки.
- **Отставание** (`Lagged`): вызвать `system_snapshot`, заменить состояние выполнения в моделях целиком, продолжить чтение.
- **Метрики трафика.** Таймер раз в 1 с вызывает `metrics_get` для видимых строк, если окно видимо. Когда окно скрыто, таймер стоит.
- **Справочные данные** (список профилей, поиск, фильтры) интерфейс запрашивает командами при открытии экрана и по событиям `*Changed`, перезапрашивая только изменённые id.

### 10.4 Правила «интерфейс не ждёт»

1. В потоке GPUI нет `block_on`, нет синхронного файлового или сетевого ввода-вывода и нет ожидания `std::sync::Mutex` у ядра. Первое запрещено линтером (§2.5), остальное проверяет ревью.
2. Рендер читает только модели GPUI. Обращения к ядру во время рендера запрещены.
3. Блокирующие API ОС, которые нужны интерфейсу (файловые диалоги `rfd` с фильтрами), вызываются в асинхронном варианте (`AsyncFileDialog`).
4. Любой ответ ядра может прийти, когда окна уже нет. `this.update` тогда возвращает ошибку, и её молча отбрасывают (`.ok()` с комментарием «view closed»).

### 10.5 Трей и события ОС

- События трея и меню `tray-icon` уходят через `set_event_handler` в канал `tokio::sync::mpsc` (ёмкость 64). Отдельная foreground-задача GPUI читает его и вызывает действия: показать окно, отправить `profile_stop`, `profile_lock { all: true }` или `app_quit`.
- Системные уведомления идут через `App::show_system_notification` в GPUI (05 §3.9).
- Сообщения о завершении сеанса Windows принимает не GPUI, а скрытое окно `shutdown::HiddenWindow` на своём потоке (§9.7). Причину задержки выключения ставит и снимает foreground-задача GPUI по событию ядра: `ShutdownBlockReasonCreate` должен вызываться из потока главного окна.

---

## 11. Ошибки

### 11.1 Типы по крейтам

- У каждого библиотечного крейта свой `enum` на `thiserror`: `DomainError`, `PlatformError` (включая `SpawnError`), `IpcError`, `StoreError`, `FingerprintError`, `EngineError`, `NetError` (внутри воркера), `NetClientError`, `ExtensionError`, `AutomationError`, `McpError`, `CoreError`, `CryptoError`, `MemfsError`. `anyhow` используется только в `hp-app` на верхнем уровне: в `main` и подкомандах.
- Варианты несут контекст полями: `CoreError::RouteStart { route_id, source: NetClientError }`. Простого `#[from]` без контекста нет, кроме перевода ошибки ввода-вывода внутри одного модуля.
- Трейт `HasErrorCode` из `hp-domain`: `fn code(&self) -> ErrorCode`. Его реализует каждая ошибка, которая выходит за пределы своего крейта. `CoreError::code()` проходит по цепочке до первой ошибки с осмысленным кодом. `CryptoError` кода не имеет: `hp-crypto` не зависит от `hp-domain`. `hp-core::seal`, `hp-store` и `hp-memfs` заворачивают её с контекстом и назначают код из 09 §13.1 или 08 (например, `WrongKey` при чтении архива → `ARCHIVE_WRONG_KEY`).
- На границе шины `CoreError` превращается в `CommandError { code, message: UserMessage { key, args }, error_id, retryable }`. Полная цепочка `source()` пишется в лог на уровне `error` с тем же `error_id`: 8 символов base32, случайный. Пользователь и MCP получают только код, текст и `error_id`.
- В интерфейсе: `t!("errors.<CODE>.title", args)` и `t!("errors.<CODE>.hint", args)`. В MCP: машинный `code` и английский текст (спецификация 06). Тест проверяет, что у каждого `ErrorCode` есть строки ru и en (§«Тесты»).

### 11.2 Коды для пользователя

Тексты ниже — русская версия. Английскую ведёт спецификация 07. Правила текста из 08-ui-design-rules: что случилось и как исправить, без извинений.

| Код | Когда | Текст | Подсказка |
|---|---|---|---|
| `VALIDATION_ERROR` | проверка параметров. `reason` — машинное слово (`name_taken`, `too_many_tags`, `engine_unknown`…), по нему интерфейс берёт свой текст `refusals.<reason>` | «Неверное значение поля «{field}»: {reason}» | по полю |
| `PROFILE_NOT_FOUND` | — | «Профиль не найден» | «Возможно, он удалён. Обновите список» |
| `PROFILE_NOT_RUNNING` | команда к остановленному профилю | «Профиль «{name}» не запущен» | «Запустите профиль и повторите» |
| `PROFILE_MODE_MISMATCH` | `profile_launch` с явным `launch_mode` к профилю, который уже работает в другом режиме (§4.5) | «Профиль «{name}» уже запущен в другом режиме ({launch_mode})» | «Режим меняется только перезапуском: «Перезапустить» или `profile_restart`» |
| `AUTOMATION_UNAVAILABLE` | действию нужен канал автоматизации (страница, cookies запущенного профиля, внешний CDP-адрес), а его нет. `details.reason`: `NORMAL_MODE` — профиль в обычном режиме (§3.4); `PROTOCOL_UNSUPPORTED` — протокол Juggler сборки не проверен (06 §10); `CHANNEL_LOST` — канал оборвался; `ATTACH_TIMEOUT` — шаг `AttachingAutomation` не уложился (§5.3) | «Профилем «{name}» нельзя управлять: {reason}» | `NORMAL_MODE`: «Перезапустите профиль в управляемом режиме»; остальное: «Перезапустите профиль. Если повторяется, закрепите другую версию движка» |
| `PROFILE_DIR_LOCKED` | каталог профиля занят чужим процессом | «Папку профиля использует другой процесс» | «Закройте браузер, открытый для этого профиля вне HiddenPool» |
| `BUSY` | лимит команд вызывающего | «Слишком много одновременных запросов» | «Повторите через несколько секунд» |
| `QUEUE_FULL` | очередь запусков переполнена | «Очередь запуска заполнена ({count})» | «Дождитесь текущих запусков или отмените часть» |
| `CANCELLED` | — | «Операция отменена» | — |
| `TIMEOUT` | шаг не уложился | «Шаг «{step}» не завершился за {seconds} с» | по шагу: для маршрута «Проверьте маршрут кнопкой «Проверить»», для движка «Откройте журнал профиля» |
| `WORKER_SPAWN_FAILED` | воркер не стартовал | «Не удалось запустить сетевой процесс» | «Антивирус мог заблокировать hiddenpool.exe. Код для журнала: {error_id}» |
| `WORKER_CRASHED` / `WORKER_CRASHED_REPEATEDLY` | — | «Сетевой процесс маршрута «{route}» аварийно завершился» / «…завершается снова и снова» | «Профили на этом маршруте остановлены. Откройте журнал маршрута» |
| `INCOMPATIBLE_WORKER` | версия протокола | «Сетевой процесс от другой версии HiddenPool» | «Профили на нём остановлены. Запустите их снова» |
| `ROUTE_START_FAILED` | `route.start` | «Не удалось подключить маршрут «{route}»: {reason}» | «Проверьте адрес, порт и параметры в разделе «Маршруты»» |
| `ROUTE_AUTH_FAILED` | — | «Сервер маршрута «{route}» отклонил учётные данные» | «Проверьте логин, пароль или ключ» |
| `ROUTE_LOST` | маршрут умер во время работы | «Маршрут «{route}» перестал работать. Браузер остановлен, чтобы не выйти в сеть напрямую» | «Проверьте маршрут и запустите профиль снова» |
| `ROUTE_NOT_FOUND` | маршрута с таким id нет; при запуске зашифрованного профиля — маршрут удалили, пока профиль был заблокирован (строка 30 §5.2, 03 §13) | «Маршрут «{route}» удалён» | «Выберите другой маршрут, чтобы запустить профиль» |
| `PORT_UNAVAILABLE` | порт не занять заново | «Локальный порт {port} занят другой программой. Браузер остановлен, чтобы трафик не ушёл не туда» | «Запустите профиль снова: он получит новый порт. Если это повторяется, проверьте компьютер на посторонние программы» (03 §2.6) |
| `EXIT_UNKNOWN` | проверка выхода не удалась | «Не удалось определить IP выхода через маршрут «{route}»» | «Запуск заблокирован, чтобы отпечаток не разошёлся с выходом. Проверьте маршрут» |
| `GEO_MISMATCH` | гео-гейт при `fail` | «Часовой пояс, язык или геолокация профиля не совпадают с выходом ({country}, {timezone})» | «Запустите с подгонкой гео или как есть» |
| `HOST_CHANGED` | проверка «Компьютер изменился» при `fail` (строка 1в §5.2, 04 §4.3). В `details` расхождения и допустимые варианты | «Отпечаток профиля «{name}» расходится с этим компьютером: {changes}» | «Запустите с одним из вариантов: {choices}» |
| `DIRECT_ROUTE_DENIED` | запуск профиля с маршрутом Direct при `launch.direct_policy = deny` (§4.3, §13) | «Запуск без маршрута запрещён в настройках» | «Выберите маршрут для профиля или разрешите запуск без маршрута в настройках» |
| `ENGINE_NOT_INSTALLED` | — | «Движок {engine} {version} не установлен» | «Установите его в разделе «Движки»» |
| `INSTALL_DAMAGED` | исполняемый файл не найден или повреждён | «Установка {engine} {version} повреждена» | «Переустановите версию в разделе «Движки»» |
| `ENGINE_BLOCKED_BY_OS` | §3.2 | «Windows заблокировала запуск {engine}» | «Smart App Control или антивирус не пускают неподписанный файл. Как разрешить — по ссылке «Подробнее»» (текст ведёт спецификация 02) |
| `ENGINE_REJECTED_CONFIG` | отказ движка при старте | «{engine} отказался запускаться: {reason}» | «Исправьте параметр отпечатка в профиле» |
| `ENGINE_START_TIMEOUT` | нет готовности за тайм-аут шага `WaitingReady` (§5.3, 02 §10.3): нет окна в обычном режиме, нет ответа CDP или строки Juggler в управляемом | «Браузер не запустился за {seconds} с» | «Откройте журнал профиля. Если повторяется, попробуйте предыдущую версию движка» |
| `ENGINE_CRASHED` | ненулевой выход | «Браузер профиля аварийно завершился (код {code})» | то же |
| `STOP_FAILED` | процессы не завершились | «Не удалось завершить процессы браузера (PID {pids})» | «Завершите их в диспетчере задач. Сеть у них отключена» |
| `DISK_FULL` | — | «Недостаточно места на диске {drive}» | «Освободите не меньше {needed}» |
| `STORAGE_ERROR` | ошибка БД | «Не удалось сохранить изменения» | «Код для журнала: {error_id}» |
| `VAULT_LOCKED` | нужен секрет маршрута или подписки, а хранилище секретов в состоянии Locked, KeyMissing или Unavailable (спецификация 08 §3.6) | «Маршрут «{route}» использует секреты, а они сейчас недоступны» | «Разблокируйте секреты в Настройках → Безопасность» |
| `CONFIRMATION_REQUIRED` | CLI без `--yes` | «Действие требует подтверждения» | «Повторите с --yes» |
| `APPROVAL_DENIED`, `NEEDS_APPROVAL`, `MCP_DISABLED` | MCP | спецификация 06 | спецификация 06 |
| `APP_NOT_RUNNING` | CLI, мост | «HiddenPool не запущен» | «Запустите приложение и повторите» |
| `INTERNAL` | всё прочее | «Внутренняя ошибка» | «Сообщите о ней в issues на GitHub и приложите журнал. Код: {error_id}» |

**Шифрование профилей.** Коды ниже входят в каталог; русские тексты и подсказки к ним ведёт 09 §13.1, чтобы не держать их в двух местах. Из общего каталога эта область берёт `VALIDATION_ERROR` (правила пароля, поле `password`), `DISK_FULL`, `CANCELLED`, `STORAGE_ERROR` и `INTERNAL`, из 06 §7.11 — `PROFILE_RUNNING` и `PROFILE_BUSY`.

| Код | Когда |
|---|---|
| `PROFILE_LOCKED` | действие с заблокированным профилем (§4.3, строка 29 §5.2) |
| `PASSWORD_WRONG` | пароль не подошёл |
| `PASSWORD_RETRY_LATER` | пауза после 5 неверных попыток |
| `PASSWORD_OUTDATED` | введён пароль, который действовал до смены пароля |
| `PASSWORD_TICKET_EXPIRED` | билет `pwt_…` старше 30 с или уже использован (§4.2) |
| `KDF_OUT_OF_MEMORY` | Argon2id не получил память; тот же код у пароля секретов и экспорта (08) |
| `KDF_PARAMS_OUT_OF_RANGE` | параметры чужого конверта вне пределов |
| `ENVELOPE_INVALID` | конверт ключа не разбирается или не подходит к архиву |
| `ARCHIVE_NOT_HIDDENPOOL`, `ARCHIVE_TOO_NEW`, `ARCHIVE_WRONG_KEY`, `ARCHIVE_CORRUPTED`, `ARCHIVE_UNSAFE_PATH`, `ARCHIVE_IO`, `ARCHIVE_HEADER_INVALID`, `ARCHIVE_MISSING` | чтение и проверка архива профиля (09 §4.6, §4.7, §7.5) |
| `SEAL_VERIFY_FAILED`, `SEAL_FILE_BUSY`, `SEAL_UNENCODABLE_NAME` | ошибка запечатывания (строка 36 §5.2) |
| `SEAL_LOCK_BUSY` | профиль обрабатывает другой процесс HiddenPool (§5.7) |
| `WORKCOPY_UNKNOWN`, `WORKCOPY_DELETE_PENDING` | рабочая копия без маркера; копия не удалилась (09 §7.4, §7.5) |
| `SETTINGS_MIGRATION_FAILED` | блок настроек не перевёлся в схему этой версии |
| `CLOUD_SYNC_FOLDER` | режим «на диске» в папке облачной синхронизации (09 §7.1, §7.7) |
| `MEMFS_UNAVAILABLE`, `MEMFS_MOUNT_FAILED`, `MEMFS_MEMORY_LOW`, `MEMFS_NO_DRIVE_LETTER`, `MEMFS_CHANGES_LOST` | режим «в памяти» (09 §8). Если он не вошёл в v1, этих кодов нет |

Колонка `state_detail` в `profile_seal` хранит код из этого списка (09 §13.1).

**Коды областей.** Все коды проекта — варианты одного `hp_domain::ErrorCode`; своих перечислений кодов у крейтов нет, `hp-net` и `hp-net-client` тоже назначают коды из него (03 §14). Строки ru и en лежат в общих файлах локализации. Ниже коды, которые вводят спецификации областей: здесь их смысл, тексты и подробности условий ведёт названная спецификация. Новый код сначала попадает в этот каталог, и один код нигде не значит разное.

| Коды | Когда | Тексты |
|---|---|---|
| `PROFILE_RUNNING` | действие требует остановленного профиля | 06 §7.11 |
| `PROFILE_BUSY` | профиль запускается или останавливается (в том числе `Unsealing`, `Sealing`) | 06 §7.11 |
| `PROFILE_IN_TRASH` | профиль в корзине | 06 §7.11 |
| `ROUTE_IN_USE` | маршрут нельзя удалить: его используют известные профили, цепочка или трафик приложения; заблокированные профили удаление не держат | 03 §13, §14 |
| `NET_UPSTREAM_UNREACHABLE`, `NET_AUTH_FAILED`, `NET_BOOTSTRAP_DNS_FAILED`, `NET_TLS_FAILED`, `NET_WG_NO_HANDSHAKE`, `NET_TOR_BOOTSTRAP_FAILED`, `NET_TOR_CLOCK_SKEW`, `NET_PROXY_TYPE_UNKNOWN` (03 §8.9) | причина отказа маршрута: в `route.problem`, в отчёте проверки и в `reason` у `ROUTE_START_FAILED`, `ROUTE_AUTH_FAILED` и `ROUTE_LOST` | 03 §14 |
| `NET_SIDECAR_MISSING`, `NET_SIDECAR_BLOCKED`, `NET_SIDECAR_EXITED`, `NET_SIDECAR_CONFIG_REJECTED` | внешняя программа маршрута не скачана, заблокирована ОС, завершилась или отвергла конфигурацию | 03 §5.8, §14 |
| `NET_EXIT_UNDETERMINED`, `NET_EXIT_ROTATING`, `NET_GEO_DB_MISSING`, `NET_GEO_DB_UPDATE_FAILED` | проверка выхода и гео; запуск профиля получает из них `EXIT_UNKNOWN` | 03 §8, §14 |
| `NET_AWG_VERSION_UNSUPPORTED`, `NET_SUBSCRIPTION_FETCH_FAILED`, `NET_APP_ROUTE_DOWN`, `NET_TOO_MANY_CONNECTIONS` | AmneziaWG 3.x при импорте, ошибка подписки, трафик приложения через маршрут, лимит соединений входа | 03 §14 |
| `ENGINE_IN_USE` | версию движка нельзя удалить: она закреплена за профилями или нужна заблокированным профилям (`sealed_engine_pin`, без имён) | 02 §5.11, 06 §7.10 |
| `ENGINE_NOT_SUPPORTED` | у движка нет запрошенной функции | 06 §7.11 |
| `IDENTITY_WOULD_CHANGE`, `COHERENCE_ERROR` | смена версии AliasMode меняет машину отпечатка; нарушены правила согласованности | 04, 06 §7.11 |
| `UNRECOGNIZED_INPUT`, `UNSUPPORTED_URL`, `STORE_UNREACHABLE`, `CWS_NOT_AVAILABLE`, `UNEXPECTED_REDIRECT`, `TOO_LARGE`, `BAD_PACKAGE`, `SIGNATURE_INVALID`, `NOT_SIGNED_BY_STORE`, `ID_MISMATCH`, `HASH_MISMATCH`, `UNSAFE_ARCHIVE`, `BAD_MANIFEST`, `INCOMPLETE_PACKAGE`, `AMO_UNSUPPORTED_TYPE` | добавление и обновление расширения: ввод, загрузка из магазина, проверка пакета | 05 §11 |
| `ENGINE_INCOMPATIBLE` | расширение не работает на движке профиля и не ставится | 05 §6.4, §11 |
| `COMMA_IN_PATH`, `PREPARE_FAILED`, `PROXY_EXTENSION_IN_PROFILE` | подготовка расширений перед запуском: запятая в пути профиля, ошибка записи staging или XPI, в профиле стоит чужое расширение с правом `proxy` | 05 §11 |
| `FORBIDDEN_SCOPE`, `TOOLSET_NOT_ENABLED`, `RATE_LIMITED`, `LIMIT_EXCEEDED`, `AUDIT_UNAVAILABLE` | права и лимиты токена MCP; журнал MCP не пишется | 06 §4, §7.11 |
| `APPROVAL_EXPIRED`, `REQUEST_CANCELLED`, `CONTEXT_CHANGED`, `PROFILE_WITH_HUMAN`, `CONTROLLED_BY_OTHER_CLIENT` | запросы к человеку и то, кто управляет профилем | 06 §5, §8.1 |
| `GROUP_NOT_FOUND`, `STAGE_NOT_FOUND`, `SUBSCRIPTION_NOT_FOUND`, `EXTENSION_NOT_FOUND`, `ENDPOINT_NOT_FOUND`, `REQUEST_NOT_FOUND`, `TAB_NOT_FOUND`, `PATH_NOT_FOUND`, `SECRET_INVALID` | объекта нет или ссылка на него истекла | 05 §13, 06 §7.11 |
| `TAB_CLOSED`, `STALE_REF`, `REF_NOT_FOUND`, `SELECTOR_NO_MATCH`, `ELEMENT_NOT_VISIBLE`, `ELEMENT_OBSCURED`, `ELEMENT_DISABLED`, `NOT_EDITABLE`, `DIALOG_BLOCKING`, `NAVIGATION_FAILED`, `URL_SCHEME_FORBIDDEN`, `SCRIPT_ERROR` | автоматизация страницы | 06 §7.11, §8 |
| `INVALID_TOKEN`, `TOKEN_REVOKED`, `TOKEN_EXPIRED`, `APP_LOCKED`, `SHIM_VERSION_UNSUPPORTED`, `TOO_MANY_CONNECTIONS`, `PIPE_OWNER_MISMATCH`, `APP_START_TIMEOUT` | рукопожатие и автозапуск stdio-моста `hiddenpool mcp` | 06 §3.4 |

### 11.3 Паники и аварийные отчёты

- `std::panic::set_hook` в `main` (и в воркере, и в `memfs`) пишет в `logs/crash/<UTC-время>-<pid>.txt`: версию, имя потока, сообщение, место и `Backtrace::force_capture()`. Затем вызывается штатный хук. Сообщения паник в `hp-memfs` не содержат имён файлов тома: в них адреса сайтов (09 §5.5).
- Паника в задаче tokio не роняет процесс. Её ловит актор-владелец (§5.2, строка 28).
- Паника на главном потоке GPUI внутри оконных колбэков ОС пересекает `extern "system"` и завершает процесс аварийно. Хук успевает записать отчёт. Браузеры в обычном режиме, воркеры и `memfs` живут дальше, при следующем старте их подхватывают (§8.2).
- **Отчёты Windows без кучи.** Приложение, `memfs` и воркер первым делом вызывают `hp_platform::wer::no_heap_in_reports()` (`WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP)`, флаг действует на вызвавший процесс). В их куче лежат ключи данных профилей, расшифрованные настройки, том «в памяти» и секреты маршрутов; в аварийный отчёт Windows она попасть не должна (09 §8.7 п. 2). Куда пишут аварийные отчёты сами браузеры, задаёт адаптер движка (09 §6.5).
- При старте приложение смотрит, есть ли отчёт новее прошлого старта (время прошлого старта хранится в БД). Если есть, в уведомлении подхвата (§8.2, п. 4) появляется ссылка «Открыть отчёт».
- Хранятся последние 20 отчётов, старые удаляются при старте.

---

## 12. Логи

### 12.1 Файлы и ротация

Корень логов: `%LOCALAPPDATA%\HiddenPool\logs\` (в портативном режиме по спецификации 08).

| Файл | Кто пишет | Ротация |
|---|---|---|
| `app.YYYY-MM-DD.log` | приложение, `tracing-appender` | ежедневно, 7 файлов |
| `workers\<route_id>.YYYY-MM-DD.log` | воркер, `tracing-appender`; сюда же stdout и stderr сайдкаров после очистки | ежедневно, 3 файла на маршрут |
| `workers\<worker_id>.stderr.log` | ОС (stderr воркера до инициализации логирования) | перезаписывается при запуске; файлы старше 7 дней удаляются при старте |
| `profiles\<profile_id>\engine.log` | приложение: stdout и stderr движка после очистки | при запуске `engine.log` переименовывается в `engine.prev.log`; во время работы при 2 МиБ файл обрезается до последних 1 МиБ. У зашифрованного профиля этого файла нет: журнал движка пишется в `work\logs\engine.log` рабочей копии и уходит в архив (09 §4.2, §5.5), иначе он раскрыл бы движок и версию заблокированного профиля |
| `memfs\<profile_id>.YYYY-MM-DD.log` | процесс `memfs`, `tracing-appender` | ежедневно, 3 файла на профиль (09 §5.5) |
| `memfs\<profile_id>.stderr.log` | ОС (stderr `memfs` до инициализации логирования) | как `workers\<worker_id>.stderr.log` |
| `crash\*.txt` | хук паники | 20 последних |

- Формат: текст, UTC-время, уровень, цель, поля `key=value`. Идентификаторы пишутся UUID-ами, имена профилей и маршрутов не пишутся: это пользовательские данные.
- О зашифрованном профиле логи приложения пишут только ID, действие и код результата: без маршрута (в том числе без `route_id`, `listener_id` и порта), движка, версии, расширений и путей внутри профиля (09 §5.5). Лог воркера назван по `route_id`, поэтому в нём нет `profile_id` и `session_id` владельца входа, только `listener_id` (03 §13): иначе он открыто связал бы зашифрованный профиль с маршрутом. Лог `memfs` содержит только фазы, коды, NTSTATUS, размеры и число файлов, имён файлов тома нет никогда.
- Уровень по умолчанию `info`. Ключ `log.level` в `settings.toml`, переменная `HIDDENPOOL_LOG` (синтаксис `EnvFilter`) имеет приоритет. Воркер получает уровень в bootstrap.
- В отладочных сборках лог дополнительно идёт в stderr.

### 12.2 Редакция: секреты и адреса страниц

Главный документ §13: в логах нет секретов и адресов посещённых страниц.

| Что | Как исключено |
|---|---|
| Пароли, ключи WG, токены, ключи подписок, ключ сеанса воркера | Хранятся только в `Secret<T>`. Его `Debug` и `Display` печатают `Secret(***)`, `Serialize` нет, при удалении обнуление через `zeroize`. Тест проверяет `format!("{:?}")` всех структур с секретами |
| Пароль профиля, ключи данных, KEK | Пароль живёт как `SecretString` только до `deposit_password` (§4.2), в шину, аудит и логи не попадает; в аудите вместо билета `"<ticket>"`. Ключи — типы `hp-crypto::secret` без `Clone`, `Serialize` и обычного `Debug` (печатается `DataKey(<redacted>)`, 09 §3.6) |
| Адреса страниц (навигация, автоматизация) | Тип `PageUrl` без `Display`; его `Debug` печатает `PageUrl(<redacted>)`. Собственные запросы приложения (загрузки с GitHub, CWS, AMO) используют тип `AppRequestUrl` и логируются полностью, но без query |
| Адреса назначения трафика браузера в воркере | Не логируются ни на каком уровне. Пишутся только счётчики и классы ошибок соединений |
| Адреса серверов маршрутов | В логе `route_id`, хост не пишется |
| Выход IP | В логе только страна, ASN и признак IPv6, сам адрес не пишется. В интерфейсе и MCP адрес показывается как обычно |
| stdout и stderr движков и сайдкаров | Строки проходят очистку до записи: URL (`[a-z][a-z0-9+.-]*://\S+`) → `<url>`, IPv4 и IPv6 → `<ip>`, UUID → `<uuid>`. У сайдкаров дополнительно доменные имена → `<host>`. Распознавание готовности и причин отказа (§5.3) работает на сырых строках в памяти до очистки. Логи доступа Xray выключены в его конфиге (спецификация 03) |
| Аудит MCP | Не лог `tracing`, а `AuditEntry` в БД. Что в нём хранится, решает спецификация 06; сайт в нём только как `схема://хост` (главный документ §12) |

---

## 13. Настройки: файл и БД

**Правило размещения.** В `settings.toml` лежит то, что нужно до открытия БД, относится к этой машине или должно читаться при повреждённой БД. В БД (таблица настроек, спецификация 08) лежит то, что ссылается на сущности предметной области, переносится вместе с данными и меняется командами шины: движок и маршрут по умолчанию, маршрут для трафика приложения (главный документ §9), включение MCP (`mcp.enabled`) и его порт, политики гео-гейта, политика запуска с маршрутом Direct (`launch.direct_policy`). Решение исполнителя спецификации. По этому же правилу настройка «Запускать HiddenPool по запросу stdio-клиента» лежит в `settings.toml` (`mcp.start_app_for_stdio`): её читает мост `hiddenpool mcp`, когда приложения нет, а `hp-mcp` от `hp-store` не зависит (§2.2). Настройки шифрования профилей делятся так: подбор Argon2id относится к компьютеру и лежит в `settings.toml`, а режим хранения по умолчанию и запас памяти — в БД (`profile_crypto.default_storage_mode`, `profile_crypto.memory_headroom_mib`, 09 §12.9).

`%LOCALAPPDATA%\HiddenPool\settings.toml`, рядом с базой: все данные приложения лежат в `%LOCALAPPDATA%`, перемещаемого корня `%APPDATA%` нет (главный документ §13). В портативном режиме — по спецификации 08.

```toml
format = 1

[ui]
language = "system"        # system | ru | en
theme = "system"           # system | light | dark
# остальные ключи [ui] задаёт спецификация 07

[app]
# close_to_tray не задан до первого закрытия окна (§9.3, спецификация 07 §8.2); true | false
keep_browsers_on_exit = false  # зашифрованные профили при выходе останавливаются всегда (§9.4)

[paths]
profiles_dir = ""          # пусто: %LOCALAPPDATA%\HiddenPool\profiles (главный документ §13)
components_dir = ""        # корень компонентов (08 §1.6); пусто: engines\ и sidecars\ в %LOCALAPPDATA%\HiddenPool; иначе обе папки здесь

[profile_crypto]           # подбор Argon2id для этого компьютера (09 §3.2); раздела нет до первой установки пароля
kdf_m_kib = 262144         # 256 МиБ
kdf_t = 4                  # 3..8
kdf_p = 4
kdf_measured_ms = 980
kdf_cpu = "<строка процессора>"
kdf_measured_at = "2026-12-13T10:00:00Z"

[mcp]
start_app_for_stdio = true # «Запускать HiddenPool по запросу stdio-клиента» (§9.6, 06 §3.4); читает мост без приложения

[limits]
parallel_launches = 4      # 1..16
parallel_route_starts = 8  # 1..32
parallel_checks = 16       # 1..64
parallel_downloads = 2     # 1..4
launch_pause_seconds = 0   # 0..60, «Пауза между запусками» (§4.6)

[log]
level = "info"             # error | warn | info | debug | trace
```

- Файлом владеет приложение. Он читается при старте и пишется атомарно (tmp + rename) при изменении из интерфейса. Ручная правка, пока приложение запущено, не поддерживается: при следующем сохранении её перезапишет (это указано в README).
- Неизвестные ключи читаются без ошибки и не сохраняются. Значение вне диапазона приводится к границе, в лог пишется `warn`, в разделе настроек показывается «Значение {key} исправлено на {value}».
- Файл не разбирается: §9.1, шаг 5.
- Смена `paths.profiles_dir` при запущенных профилях запрещена, перенос описывает спецификация 08. У зашифрованных профилей перед переносом действуют проверки 09 §7.7: нет открытых рабочих копий и живых `memfs`, цель не в папке облачной синхронизации, пока есть профили в режиме «на диске» (`CLOUD_SYNC_FOLDER`). Запуск и уборку на время переноса блокирует сам перенос; `seal.lock` каждого зашифрованного профиля приложение берёт на копирование и проверку и отпускает перед переключением, а на том же томе — перед `rename`: Windows не переименует каталог с открытым файлом (09 §7.7, 08 §1.6).
- Папку движков с внешними программами (корень компонентов) тоже можно перенести на другой диск (главный документ §13): `paths.components_dir`, шаги переноса задаёт спецификация 08 §1.6. Смена при запущенных профилях и воркерах запрещена: их exe открыты из этой папки.
- Изменение лимитов действует сразу: семафоры пересоздаются, уже выданные слоты дорабатывают. Новая пауза между запусками действует со следующего шага `Launching.Spawning`.

Ключи БД этой области (тип `Settings`, таблица `setting`, 08 §2.9):

| Ключ | Значения | По умолчанию | Смысл |
|---|---|---|---|
| `mcp.enabled` | bool | `false` | Общий выключатель MCP (главный документ §5, §12). После установки сервер выключен. Когда пользователь создаёт первый токен клиента, ядро само ставит `true` и запускает сервер; дальше работает выключатель (спецификация 06) |
| `launch.direct_policy` | `allow`, `ask`, `deny` | `ask` | Запуск профиля с маршрутом Direct (в интерфейсе «Запуск профиля с маршрутом «Напрямую»», 07 §8.2). Проверяет `hp-core` для интерфейса, MCP и CLI одинаково (§4.3, шаг 4): `ask` — подтверждение в окне приложения, `deny` — `DIRECT_ROUTE_DENIED` |

У профиля есть флаг `skip_direct_prompt` («Не спрашивать для этого профиля», колонка `profile.skip_direct_prompt`, 08 §2.4). Он действует только при `ask` и снимает подтверждение для этого профиля; при `deny` запуск запрещён и с флагом.

---

## 14. Как это ложится на этапы

| Этап | Что из этой спецификации |
|---|---|
| M0 | Спайки из списка «проверить на спайке M0» (сводка в «Открытых вопросах», п. 4) |
| M1 | Workspace, линтеры, `deny.toml`, тест графа зависимостей, `hp-domain` с реестром команд, шина с `Immediate`-командами, события и снимки, `settings.toml`, логирование и редакция, один экземпляр и `-ctl`, мост GPUI с пакетированием событий, трей, аварийные отчёты и отчёты Windows без кучи (§11.3) |
| M2 | `hp_platform::spawn` с Job и списком хэндлов, `ProfileActor` и машина состояний, файл состояния и подхват браузеров, сироты, остановка, выход. Сетевого слоя ещё нет, поэтому у маршрута Direct шаги `PreparingRoute`, `CheckingExit` и `GeoGate` проходят пустыми, браузер стартует без прокси. В M3 Direct переходит на воркер (решение исполнителя спецификации: один путь запуска для всех маршрутов, учёт трафика и общая проверка выхода), и пустая ветка удаляется вместе с её тестами |
| M3 | Воркер, протокол §7, `RouteActor`, реестр портов, перезапуск на тех же портах, режим без приложения, подхват воркеров, лимиты `RouteStart` и `Check` |
| M4 | Сайдкары во вложенном Job воркера, очистка их вывода |
| M5 | Управляемый режим обоих движков (pipe через `lpReserved2`, §3.2): он нужен уже временному экземпляру самопроверки (§3.4) |
| M7 | Шифрование профилей в этой области (главный документ §17): состояния `Unsealing` и `Sealing`, строки 29–46 §5.2, лимитер `Seal`, `SealService`, `deposit_password` и `ui_only`, процесс `memfs` в супервизоре и файле состояния, подхват `memfs` и порядок восстановления (§8.2, шаг 3б), выход с запечатыванием (§9.4), выключение Windows (§9.7), коды 09 §13.1. Если режим «в памяти» не прошёл спайк M0, всё про `memfs` выпадает (09 §8) |
| M8 | `-mcp` и автозапуск приложения мостом, подтверждения в конвейере, смена режима перезапуском по запросу MCP (в обе стороны, с подтверждением) |
| M9 | Шлюз обновления (§9.5) |

---

## Тесты

Тесты пишутся до кода (главный документ §16). Ниже перечислено, что и как проверяется в этой области.

**Юнит-тесты (`cargo test`, все ОС):**
- Машина состояний профиля. Табличный тест: каждая пара (состояние, событие) из §5.2 даёт ожидаемое состояние и эффекты, остальные пары дают «нет перехода». Фейки `Clock`, `ProcessApi`, `WorkerApi`, `EngineApi`, а для строк 29–46 ещё фейки `SealService` и `MemfsHandle`. Отдельно отмена на каждом шаге §5.3 убирает ровно то, что шаг создал, включая `Unsealing`.
- Шифрование в жизненном цикле: `Launch` заблокированного профиля из MCP и CLI получает `PROFILE_LOCKED` без перехода и до подтверждения; перезапуск зашифрованного профиля (`normal` → `managed`) не вызывает ни `Sealing`, ни `Unsealing`; `Launch` во время `Sealing` до шага 5 09 §7.3 отменяет запечатывание и берёт копию как есть, после шага 5 ждёт конца; уборка исполнителя движка (§5.4 шаг 6) выполняется до `Sealing`; `Kill` не отменяет `Sealing`; смерть `memfs` в каждом состоянии строки 43 даёт `MEMFS_CHANGES_LOST`.
- Предстартовые проверки. `HostGate`: совпадение, явный вариант (идентичность сохранена, запись `host_changed` в истории), вариант, которого у расхождения нет, `fail` (`HOST_CHANGED` без воркера и без рабочей копии), `ask` с ожиданием в `AwaitingGateDecision { Host }` без тайм-аута; у зашифрованного профиля проверка до слота `Seal`. Маршрут Direct: `allow`; `ask` для `Caller::Ui` без `direct_confirmed` (`CONFIRMATION_REQUIRED`), для MCP и CLI с запросом в окне; флаг `skip_direct_prompt` при `ask` и при `deny`; `deny` (`DIRECT_ROUTE_DENIED`). Пауза между запусками: при `launch_pause_seconds = 2` два `Spawning` подряд не ближе 2 с, отмена во время паузы.
- Идемпотентность: повтор `request_id` во время выполнения и после него, `launch` на `Running` и на `Unsealing`, `stop` на `Stopped` и на `Sealing`, `launch` во время `Stopping`.
- Лимитеры: при пакете из 100 запусков одиночный запуск из интерфейса получает слот не позже, чем освободится первый пакетный. `QUEUE_FULL` на 10 001-м. Изменение лимита на лету. `Seal`: третья расшифровка или запечатывание ждёт, пока освободится один из двух слотов; ожидающий `Unsealing` не держит слоты `RouteStart` и `Launch`.
- Шина: команды с `ui_only` (все команды с билетом и шесть команд шифрования из §4.2) не видны и не разбираются для `Caller::Mcp` и `Caller::Cli` (`bus.list`, `Command::from_json`); билет в аудите заменён на `"<ticket>"`; повторное использование билета и билет старше 30 с дают `PASSWORD_TICKET_EXPIRED`. Строка-маркер, введённая как пароль, не встречается ни в логах, ни в аудите, ни в кадрах каналов.
- События: слияние прогресса не чаще 10 в секунду, при этом последнее значение шага доходит. `Lagged` ведёт к `system_snapshot`.
- Реестр портов: `avoid_ports` при `port: 0`; порт не освобождается, пока жив держатель; резерв портов сирот.
- Файл состояния: прямое и обратное преобразование, в том числе список `memfs` и файл без него. Повреждённый файл переименовывается. Запись перед запуском (`phase = launching` без PID, `memfs` без PID) делается синхронно до `spawn`. Ключей данных в файле нет (поиск их байтов в тексте файла).
- Подхват: тест-матрица по таблице §8.2 (браузер × режим × воркер × слушатель × PID записан) на фейке `ProcessApi`. Отдельная матрица шага 2а: фаза `memfs` × браузер жив, мёртв или не запускался × `memfs` жив или мёртв. Порядок шага 3б: восстановление зашифрованного профиля начинается только после поиска сирот, а сирота-браузер на `work\` закрыт раньше, чем копию начнут запечатывать.
- Ошибки: у каждого `ErrorCode` есть строки `errors.<CODE>.title` и `.hint` в ru и en, включая коды 09 §13.1. `error_id` в ответе совпадает с записью в логе.
- Редакция: `Debug` всех типов с `Secret` и ключами `hp-crypto` не содержит секретов. Очистка строк движков и сайдкаров на золотых примерах вывода Chromium, Firefox и Xray. Лог приложения о зашифрованном профиле содержит только ID, действие и код.
- `settings.toml`: значения по умолчанию, приведение к диапазону (в том числе `limits.launch_pause_seconds`), неизвестные ключи, повреждённый файл, раздел `[profile_crypto]` и `paths.components_dir`. Настройки БД: `mcp.enabled` после установки `false` и становится `true` при создании первого токена клиента.

**`hp-ipc`:**
- Кадрирование: кадр, порезанный на части; несколько кадров в одном чтении; нулевая длина; 1 МиБ + 1; невалидный UTF-8.
- Корреляция ответов, тайм-аут с поздним ответом, предел в 64 запроса.
- Рукопожатие: другая мажорная версия, большая минорная версия, неверный ключ, метод до `hello`, `hello` позже 5 с.
- Золотые JSON-файлы всех методов и уведомлений §7.5 и протокола `hp.memfs` (09 §8.7). Неизвестные поля игнорируются в обе стороны. Ни один тип параметров `hp.memfs` не содержит ключей.

**`hp-platform` (интеграционные, Windows CI):**
- Список наследуемых хэндлов. 50 параллельных `spawn` тестовой программы `handle_probe` (в `hp-platform/tests/bin/`), у каждой свой pipe. Каждая получает через argv значения хэндлов соседей и проверяет `GetHandleInformation`: чужие хэндлы недействительны.
- `lpReserved2`: тестовая программа берёт `_get_osfhandle(3)` и `_get_osfhandle(4)` и отвечает эхом. Золотой тест раскладки блока побайтно.
- Квотирование командной строки: золотые случаи плюс разбор в ребёнке.
- Очистка окружения: `PW_PIPE_*`, `CAMOU_*` и прокси-переменные до ребёнка не доходят.
- Job: `terminate_job` убивает внуков. Без `KILL_ON_JOB_CLOSE` ребёнок переживает убийство промежуточного «приложения». С `KILL_ON_JOB_CLOSE` — не переживает. Вложенный Job, в который процесс поместил себя, убивает его детей при смерти процесса.
- Named pipe: DACL содержит только SID пользователя (`GetSecurityInfo`); второй сервер с `first_pipe_instance` получает ошибку.
- `ProcessIdentity::probe` различает `Reused`: создать, убить, подменить время создания в записи.
- `process_tree` не захватывает процесс с повторно использованным PID родителя.
- `wer::no_heap_in_reports`: после вызова `WerGetFlags` у процесса возвращает `WER_FAULT_REPORTING_FLAG_NOHEAP`; тест проходит для приложения, `memfs` и воркера.
- `shutdown::HiddenWindow`: `SendMessageTimeoutW` с `WM_QUERYENDSESSION` и `WM_ENDSESSION` на окно доходит до канала ядра; обработчик `WM_ENDSESSION` ждёт сигнала ядра и не мешает циклу сообщений главного окна. `shutdown::block_reason` из потока главного окна видна через `ShutdownBlockReasonQuery`.
- Каждая функция с `unsafe` покрыта хотя бы одним тестом (главный документ §16).

**Воркер и приложение (`hp-app/tests`, Windows CI, реальный бинарник через `CARGO_BIN_EXE_hiddenpool`):**
- Запуск воркера с маршрутом Direct к локальному фейковому эхо-серверу: `listener.open`, соединение SOCKS5, `stats.tick`.
- Kill-switch: убить воркер, после чего соединение на порт отклоняется. Перезапуск занимает тот же порт. Если порт заранее занят посторонним сокетом, профиль получает `PORT_UNAVAILABLE`.
- Зависание: тестовая фича `test-hooks` (только в тестах) замораживает ответы на `health`. Через 15 с приложение перезапускает воркер.
- Бюджет перезапусков: 3 падения за 60 с переводят маршрут в `Failed`.
- Режим без приложения: убить тестовое «приложение». Воркер обслуживает слушатель с живым держателем. Держатель вышел — слушатель закрыт. Последний закрыт — воркер выходит через 30 с с кодом 0. Новое «приложение» подключается через `hello` и `state.dump`.
- Секреты: bootstrap с паролем upstream. Пароль не встречается ни в логах, ни в кадрах pipe (перехват на тестовом клиенте).
- Сайдкар-заглушка (тестовая программа) во вложенном Job умирает вместе с воркером.

**Сквозные сценарии (Windows CI, без GUI, ядро с фейковым движком):**
- Фейковый движок — тестовая программа, которая держит «окно», раз в секунду ходит через свой SOCKS-порт и пишет строку готовности. Сценарий: запуск профиля, убийство тестового процесса ядра (фейковый браузер и воркер живут), новое ядро, подхват, `Running { reattached }`, остановка. В конце не остаётся ни одного процесса.
- Удалённый файл состояния: при старте найдены и закрыты сироты, их порты зарезервированы до смерти.
- Падение между `spawn` и записью PID (тестовый хук) находится через `phase = launching`.
- Выход с `keep_browsers_on_exit = true` и затем подхват; выход с `false` и остановка всех за отведённое время.
- Шлюз обновления: при запущенных профилях установка не начинается, после остановки всех приходит событие «можно обновить». Очередь запечатывания и живой `memfs` тоже держат установку.
- Зашифрованный профиль «на диске» с фейковым движком: запуск через `Unsealing`, убийство ядра, новое ядро подхватывает браузер, остановка запечатывает копию в новое поколение, `work\` удалён. Вариант, где фейковый браузер выходит, пока ядра нет: следующий старт запечатывает копию по сеансовой записи («Шифрование после сбоя»). Без сеансовой записи — «Ждёт пароля», копия не тронута.
- Выход с `keep_browsers_on_exit = true` при запущенном зашифрованном профиле: он остановлен и запечатан, незашифрованный профиль в обычном режиме работает дальше. «Выйти, не дожидаясь» оставляет копию и сеансовую запись, следующий старт её запечатывает. Диалог выхода при `true` перечисляет зашифрованные и управляемые профили; если таких нет, диалога нет.
- Выключение Windows: `WM_ENDSESSION` на скрытое окно при запущенном зашифрованном профиле; обработчик возвращается только после запечатывания.
- `memfs` (Windows CI с установленным WinFsp; выпадает, если режим «в памяти» не вошёл в v1): убить ядро — `memfs` и фейковый браузер живут; браузер вышел — `memfs` запечатал сам, новое ядро записало поколение без ключа. Убить `memfs` — `MEMFS_CHANGES_LOST`, браузер остановлен, архив прежний. `memfs` без записи в файле состояния не убивается поиском сирот.

**Мост GPUI (`#[gpui::test]`, фейковый `CoreClient`):**
- 500 событий статуса за 100 мс дают один `notify` модели на окно пакетирования.
- `Lagged` заменяет состояние снимком.
- Ответ после закрытия окна не паникует.
- Действие трея «Остановить» отправляет `profile_stop` с `Caller::Ui`, «Заблокировать все» — `profile_lock { all: true }`.
- Поле пароля после `deposit_password` пустое, в модели только билет.

**Реальные движки (Windows CI, смоук; набор задаёт спецификация 02, архитектура добавляет):**
- AliasMode и Camoucat в обычном режиме переживают убийство приложения и подхватываются.
- В управляемом режиме оба закрываются сами не позже чем через 10 с после убийства приложения.
- Pipe через `lpReserved2` работает у обоих движков.
- Зашифрованный профиль обоих движков: перезапуск из обычного режима в управляемый не меняет маркер рабочей копии и номер поколения архива.

**Статические проверки:** `fmt`, `clippy -D warnings`, `deny` (в том числе запрет `winfsp` и `winfsp-sys`), тест графа зависимостей (§2.3) с рёбрами `hp-crypto` и `hp-memfs` и местами крейтов шифрования и `winfsp_wrs`.

---

## Открытые вопросы

1. **Масштаб.** Целевого числа одновременно запущенных профилей нет (00-gaps G26). От него зависят значения лимитов по умолчанию (§4.6), число потоков tokio и окно пакетирования событий. Предлагается решить по замерам M2–M3 и записать цифру в главный документ.
2. **Чужой Job без права выхода** (запуск из IDE или некоторых терминалов). Сейчас в этом случае только предупреждение. Если пользователи будут запускать приложение из таких сред постоянно, понадобится запуск через промежуточный процесс вне Job. Решать по отзывам после первого релиза (M9).
3. **Сеансы, подхваченные без Job.** Остановка по дереву процессов (§3.3) надёжна для Chromium, у которого дети умирают вместе с браузером. Для Camoucat она надёжна, если зависшие content-процессы видны в дереве. Проверяется на спайке M0. Если окажется ненадёжно, нужен механизм, который восстанавливает хэндл Job после перезапуска приложения.
4. **Сводка того, что проверить на спайке M0 в этой области:**
   - CRT fd 3/4 через `lpReserved2` вместе с `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` у Camoucat (наследование launcher-процессом, `-wait-for-browser`) и у AliasMode из процесса с подсистемой GUI. При неудаче AliasMode переходит на `--remote-debugging-io-pipes`;
   - песочницы Chromium и Firefox во вложенном Job без `BREAKAWAY_OK`; `PROC_THREAD_ATTRIBUTE_JOB_LIST` вместе с `HANDLE_LIST` и с `CREATE_BREAKAWAY_FROM_JOB`; вложенный Job воркера, в который он поместил себя;
   - обычный режим обоих движков переживает убийство приложения, управляемый закрывается сам;
   - повторный бинд порта слушателя сразу после убийства воркера при `SO_EXCLUSIVEADDRUSE`;
   - код ошибки `CreateProcessW` и код выхода при блокировке Smart App Control;
   - `hiddenpool.com` как stdio-сервер для MCP-клиентов;
   - `tray-icon` на главном потоке GPUI и перезапуск Explorer;
   - чтение командной строки процессов через `sysinfo` для поиска сирот;
   - `create_with_security_attributes_raw` в tokio с нашим DACL;
   - мост tokio и GPUI под нагрузкой (05 §11, критерий 7) с окном 80 мс;
   - скрытое окно для `WM_QUERYENDSESSION` и `WM_ENDSESSION` рядом с циклом GPUI, причина главного окна на экране выключения Windows 11, поведение при окне в трее (§9.7);
   - `memfs` в своём Job без `KILL_ON_JOB_CLOSE` переживает убийство приложения, а пустой том самопроверки в Job «tools» — нет. Остальное по режиму «в памяти» и шифрованию — в списке 09 §15; если пункты 1–2 оттуда не пройдут, режим «в памяти» уходит на этап 2 (главный документ §18).

---

## Вопросы к главному документу

Вопросов к главному документу у этой спецификации сейчас нет. Прежние вопросы закрыты:

1. **AliasMode с CDP по pipe не переживает падение приложения** — решено в главном документе §5 и §6.1: у обоих движков два режима, обычный и управляемый; режим — настройка профиля; переход между режимами — перезапуск, по запросу MCP с подтверждением. Спецификация так и устроена (§3.4, §4.2).
2. **Где живут типы шины команд** — решено в главном документе §6.2: типы команд и событий и трейт `CommandBus` лежат в `hp-domain`, `tokio` там только с фичей `sync` (§2.2).
