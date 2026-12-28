# HiddenPool: движки (контракт адаптера, AliasMode, Camoucat, менеджер пакетов)

## Зачем этот документ

Это спецификация области «Движки» к главному документу [../2026-12-13-hiddenpool-design.md](../2026-12-13-hiddenpool-design.md). По ней реализуется крейт `hp-engines`: контракт адаптера и матрица возможностей, менеджер пакетов движков, адаптеры AliasMode и Camoucat, режимы браузера, окно и жизненный цикл процесса. Если документ противоречит главному, верен главный. Вопросы, которые эта спецификация задавала главному документу, он закрыл; итог по каждому — в §14.

Статус: черновик спецификации области. Дата: 2026-12-13.

Чего здесь нет. Генерация отпечатка и гео-гейт описаны в `04-fingerprints.md`, воркеры и маршруты в `03-network.md`, библиотека расширений в `05-extensions.md`, клиенты CDP и Juggler и инструменты MCP в `06-mcp-automation.md`, экраны в `07-ui.md`, пути и файл состояния в `01-architecture.md` и `08-storage-packaging.md`, шифрование профилей в `09-profile-encryption.md` (единственный владелец его подробностей). Здесь сказано только, что движок от них получает и что им отдаёт; для зашифрованного профиля — что адаптер и менеджер пакетов делают иначе, со ссылками на разделы 09.

Источники фактов: отчёты 02, 03, 04, 06, 07 и сводка противоречий 00 (C1–C6, C14, C17, G2, G3, G5). Поправки из разделов «Проверка фактов» учтены.

Пометки в тексте:
- **Решение исполнителя спецификации** — выбор, которого нет ни в главном документе, ни в исследованиях. Рядом причина в одну строку.
- **M0** — проверить на спайке M0 до реализации. Сводный список с критериями приёмки в §13.

---

## 1. Термины и границы

| Термин | Значение |
|---|---|
| Движок | Внешний браузер с подменой отпечатка. В v1 два: AliasMode Chromium (`aliasmode`) и Camoucat (`camoucat`) |
| Версия | Строка версии из нашего индекса: `159.0.8154.34-aliasmode.1`, `159.0-beta.43` |
| Установка | Распакованная и проверенная версия на диске с нашей квитанцией `install.json` |
| Адаптер | Реализация трейта `EngineAdapter` для одного движка. Чистая логика: строит план запуска из запроса, разбирает вывод и коды выхода. Сам процессы не запускает и файлы не пишет |
| План запуска | `LaunchPlan`: исполняемый файл, аргументы, окружение, файлы для записи до старта, канал автоматизации, условие готовности, маркеры отказа, способ остановки |
| Исполнитель | `EngineRunner`: общий код, который выполняет план через `hp-platform`, следит за процессом и останавливает его |
| Обычный режим | Режим запуска `launch_mode = normal`: браузер без канала автоматизации. Ближе всего к стоковому браузеру |
| Управляемый режим | Режим запуска `launch_mode = managed`: браузер с каналом автоматизации по pipe, CDP у AliasMode, Juggler у Camoucat. Нужен MCP-управлению страницей, самопроверке и операциям с cookies запущенного профиля |
| Тип профиля | `kind`: `persistent` (постоянный) или `disposable` (одноразовый, §10.9). С режимом запуска не связан |

Что движок получает от соседей:

| От кого | Что | Тип в контракте |
|---|---|---|
| `hp-fingerprint` через `hp-core` | Идентичность профиля: независимая часть и движковая часть (сид и параметры флагов AliasMode, поля для `CAMOU_CONFIG`) | `&Identity` |
| Гео-гейт (04) | IANA-зона, список языков, координаты, IP выхода v4 и v6 | `LaunchGeo` |
| `hp-net-client` (03) | Порт SOCKS5 воркера на `127.0.0.1`, флаги «маршрут несёт UDP» и «у выхода есть IPv6» | `NetworkBinding` |
| `hp-extensions` (05) | Подготовленные распакованные каталоги (AliasMode) или XPI (Camoucat) | `&[PreparedExtension]` |
| `hp-platform` | Ядра, память, мониторы и их рабочие области, версия ОС | `&HostInfo` |
| `hp-core` (сервис шифрования, 09) | Пути профиля: корень, папка данных браузера, папка загрузок `downloads\` (у любого профиля, §6.4, §7.6) и режим хранения. У зашифрованного корень — рабочая копия `work\` на диске или на томе WinFsp, плюс папка `tmp\` (09 §4.2) | `&ProfilePaths` |

Что движок отдаёт: план и результат процесса в `hp-core`; концы канала автоматизации в `hp-automation` (через `hp-core`); события жизненного цикла в шину событий ядра.

Варианта «без прокси» в контракте нет: адаптер всегда получает порт локального SOCKS5. Профиль без прокси использует маршрут `Direct`, который тоже идёт через воркер (03). **Решение исполнителя спецификации:** так kill-switch держится на построении, у браузера нет пути в сеть мимо порта воркера.

---

## 2. Устройство крейта `hp-engines`

```
hp-engines/src/
  lib.rs              EngineRegistry, публичные типы
  error.rs            EngineError (thiserror), UserFacing
  adapter.rs          трейт EngineAdapter, LaunchRequest, LaunchPlan, FileOp
  capability.rs       Capabilities, FieldSupport, причины недоступности, KnownIssue
  runner/             EngineRunner
    spawn.rs          вызов hp-platform: процесс, job, каналы
    readiness.rs      ожидание окна, строки stdout или ответа автоматизации
    log_pump.rs       чтение stdout/stderr, маркеры, кольцевой буфер, журнал запуска
    exit.rs           ожидание выхода, ExitInfo
    stop.rs           мягкая остановка, таймаут, принудительная
    adopt.rs          подхват живых процессов после перезапуска приложения
  files.rs            исполнение FileOp: атомарная запись, правка JSON, prefs.js, xulstore.json
  window.rs           политика окна, проверка «окно против экрана»
  timeouts.rs         все таймауты в одном месте
  packages/           менеджер пакетов (движки и внешние программы)
    index.rs  signature.rs  channel.rs  download.rs  verify.rs  unpack.rs
    store.rs  install.rs  remove.rs  blockers.rs  gc.rs  relocate.rs (перенос папки движков, §5.14)
  chromium_prefs.rs   правка Preferences и Local State семейства Chromium (пригодится Fury)
  camou_env.rs        нарезка CAMOU_CONFIG_N и CAMOU_PREFS_N (пригодится Camouwolf)
  aliasmode/          mod.rs  flags.rs  prefs.rs  explain.rs  failure.rs  validate.rs  excludes.rs
  camoucat/           mod.rs  emit.rs  schema.rs  userjs.rs  prefsjs.rs  failure.rs  validate.rs  excludes.rs
```

Правила (раздел 16 главного документа):
- Адаптеры не делают ввода-вывода. Исключение одно: `inspect_install` читает файлы установки один раз при установке. Процессы, файлы профиля и сеть живут в `runner/`, `files.rs` и `packages/`. Поэтому планы запуска проверяются золотыми тестами без браузера.
- Общий код семейств вынесен из адаптеров: `chromium_prefs.rs` и `camou_env.rs`. Будущие адаптеры его используют, а не копируют.
- Глобального состояния нет. `EngineRegistry`, HTTP-клиент, пути и часы передаются явно; часы приходят трейтом `Clock`, чтобы тесты таймаутов не ждали.
- Нет `unwrap`, `expect`, `panic!` и `unsafe`. Всё платформенное (`CreateProcessW`, Job Objects, окна, свободное место, состояние Smart App Control, Restart Manager) вызывается из `hp-platform`.
- Тип ошибки `EngineError` (thiserror). Каждый вариант, который видит пользователь, отдаёт `UserFacing { title, body, hint, actions, details }` с ключами i18n. Русские тексты в §11.
- Логи приложения через `tracing`. Туда не попадают адреса страниц; IP выхода сокращается до страны, сид до первых 4 символов. Вывод самого браузера (может содержать адреса) пишется отдельно, в журнал профиля (§10.4).

Зависимости. Версии, проверенные исследованием, указаны точно; остальные фиксируются в `Cargo.lock` на M1.

| Крейт | Версия | Зачем |
|---|---|---|
| `tokio` | 1 | асинхронность, таймеры |
| `reqwest` | 0.13.5, фича `rustls`, без `default-tls` | индекс и архивы |
| `sha2` | 0.11.3 | SHA-256 |
| `minisign-verify` | 0.3.2 | подпись индекса |
| `zip` | 9.9.0 | распаковка `.zip` |
| `zstd` + `tar` | 0.14.5 + 0.4.46 | `.tar.zst`, этап 2 (Linux) |
| `serde`, `serde_json` | 1 | индекс, Preferences, `CAMOU_CONFIG` |
| `thiserror` | 2 | ошибки |
| `tracing` | 0.1 | логи |
| `icu_locale_core` | 2.4.0 | проверка тегов BCP 47 |
| `semver` | 1 | `min_app_version` в индексе |

Список IANA-зон для проверки берётся из `hp-fingerprint`. **Решение исполнителя спецификации:** одна база зон на приложение, чтобы проверка и генерация не расходились.

---

## 3. Контракт адаптера

**Что есть в M2 (решения исполнителя, проверено на настоящих браузерах 22.12.2026).**

- Вместо трейта с планом — `hp_engines::Launch`: пишет файлы профиля и отдаёт `SpawnSpec` (программа, аргументы, окружение). Исполнителя `FileOp` нет: одним понятием меньше. Канал автоматизации добавит M5.
- `--fingerprint-explain` у AliasMode отвечает за секунду таблицей «surface, layer, evidence, value», код 0. Отказ — код 1 и `apostate: <причина>` в stderr; его же даёт и обычный запуск, поэтому в M2 отдельного предпросмотра нет.
- `fonts` для Camoucat передаётся всегда: без списка сборка показывает сайтам свои вложенные шрифты macOS и Linux. Семейства она знает по старым именам (`WIN32_FAMILY_NAMES`): «Segoe UI Light» отдельно от «Segoe UI».
- `locale:all` — список через запятую с пробелом. Запрет геолокации: у AliasMode `profile.default_content_setting_values.geolocation = 2`, у Camoucat `permissions.default.geo = 2` через `CAMOU_PREFS`. Оба работают: страница видит `denied`.
- AliasMode может заявить свой `devicePixelRatio` (1,25 при масштабе монитора 100 %).
- Первое окно: AliasMode около 1 с, Camoucat около 5 с при первом запуске. `WM_CLOSE` закрывает оба за 1–2 с с кодом 0.
- Проверка на настоящих браузерах за прокси: `cargo test -p hp-core --all-features --test real_browsers -- --ignored --test-threads 1` с `HIDDENPOOL_BROWSERS` (папка, где лежит `engines`). Оба ходят только через прокси, переживают падение сетевого процесса и показывают сайту место и IP прокси, в том числе через WebRTC.
- Стартовые страницы Camoucat передаются с `-url`: адрес без флага после `-wait-for-browser` он пропускает.
- Ошибка AliasMode 159.0.8154.34: если сетевой процесс умирает во время разговора WebRTC, браузер занимает ядро процессора и больше не открывает сайты, пока профиль не закрыть. Утечки нет. Обычный конец разговора ему не вредит.

### 3.1 Типы

Ниже эскиз типов, не готовый код. Имена полей обязательны, внутреннее устройство на усмотрение исполнителя.

```rust
/// Идентификатор движка: [a-z0-9-]{1,32}. Новый движок не меняет тип.
pub struct EngineId(String);
pub enum BrowserFamily { Chromium, Firefox }

pub struct EngineInstall {
    pub engine: EngineId,
    pub version: EngineVersion,           // строка из индекса
    pub browser_version: String,          // "159.0.8154.34", "159.0"
    pub root: PathBuf,                    // каталог версии
    pub executable: PathBuf,
    pub facts: InstallFacts,              // что адаптер узнал при установке
    pub known_issues: Vec<KnownIssue>,    // из индекса, §5.3
    pub channel: Channel,                 // Stable | Testing
    pub status: VersionStatus,            // Active | Deprecated(reason) | Revoked(reason)
}

pub enum InstallFacts {
    AliasMode { catalogue_version: u32 },
    Camoucat  { interface: u32, schema: CamouSchema, juggler_protocol: Option<Sha256> },
}

pub struct LaunchRequest<'a> {
    pub profile_id: ProfileId,
    pub launch_id: LaunchId,              // UUID v7 на каждый запуск
    pub install: &'a EngineInstall,
    pub paths: &'a ProfilePaths,          // ниже; адаптер путей профиля сам не строит
    pub identity: &'a Identity,
    pub geo: &'a LaunchGeo,
    pub network: NetworkBinding,
    pub extensions: &'a [PreparedExtension],
    pub launch_mode: LaunchMode,          // Normal | Managed { headless: bool } (гл. док §6.1); headless только из MCP profile_launch.headless (06 §7.3)
    pub window: WindowPlan,               // §9
    pub startup: StartupPlan,             // NewTab | RestoreLast | Urls(Vec<Url>)
    pub hidden_ports: &'a [u16],          // порты приложения, которые страница не должна видеть
    pub label: &'a str,                   // имя профиля для метки окна
    pub host: &'a HostInfo,
    pub downgrade_confirmed: bool,        // пользователь подтвердил запуск на более старой версии
}

pub struct NetworkBinding { pub socks5_port: u16, pub udp: bool, pub ipv6: bool }

/// Даёт hp-core (09 §4.2, §14.4). У зашифрованного профиля root — work\: папка на диске
/// или точка монтирования тома WinFsp; вне root адаптер у такого профиля ничего не пишет.
pub struct ProfilePaths {
    pub root: PathBuf,                    // profiles\<dir_name>\, …\work\ или запасная точка тома <local root>\mnt\<profile_id>\ (09 §8.3)
    pub user_data_dir: PathBuf,           // root\browser; у одноразового root\browser-<launch_id> (§10.9)
    pub ext_staging: PathBuf,             // root\ext (05-extensions §9.2)
    pub logs: PathBuf,                    // журнал движка (§10.4): logs\profiles\<id>\ или root\logs\
    pub tmp: Option<PathBuf>,             // root\tmp, только у зашифрованного: TMP и TEMP браузера
    pub downloads: PathBuf,               // root\downloads у любого профиля: загрузки по умолчанию (§6.4, §7.6), их читает download_list (06 §8.5)
    pub storage: ProfileStorage,          // Plain | SealedDisk | SealedMemory
}

/// Зона, языки и координаты — значения идентичности после гео-гейта (04): молча они не меняются.
/// Из текущего выхода берутся только IP для WebRTC и признак «только IPv4» (NetworkBinding.ipv6), гл. док §10.
pub struct LaunchGeo {
    pub timezone: String,                 // IANA
    pub languages: Vec<String>,           // BCP 47, первый основной
    pub latitude: f64, pub longitude: f64, pub accuracy_m: u32,
    pub exit_ipv4: Option<Ipv4Addr>, pub exit_ipv6: Option<Ipv6Addr>,
}

pub struct LaunchPlan {
    pub program: PathBuf,
    pub args: Vec<Arg>,                   // Arg::Text(OsString) | Arg::HandleRef{prefix, index} (резерв для Fury)
    pub cwd: PathBuf,
    pub env: EnvPlan,                     // remove_prefixes, remove_exact, set
    pub files: Vec<FileOp>,               // выполняются по порядку до старта
    pub automation: Option<AutomationTransport>, // CdpPipe | JugglerPipe
    pub readiness: Readiness,
    pub markers: Vec<OutputMarker>,
    pub stop: StopPlan,
    pub post_launch: Vec<PostLaunchStep>, // в v1 пусто; резерв для Camouwolf (гео через CDP)
    pub inherited: Vec<InheritedResource>,// в v1 пусто; резерв для Fury (HANDLE с JSON)
}

pub enum FileOp {
    EnsureDir(PathBuf),
    WriteAtomic { path: PathBuf, bytes: Vec<u8> },
    PatchJson { path: PathBuf, set: Vec<(JsonPath, Value)>, remove: Vec<JsonPath>, on_corrupt: CorruptPolicy },
    EditPrefsJs { path: PathBuf, remove_keys: Vec<String> },
    EditXulStore { path: PathBuf, drop_main_window_geometry: bool },
    RemoveIfExists(PathBuf),
}

pub enum Readiness {
    TopLevelWindow { timeout: Duration },              // обычный режим
    StdoutLine { needle: &'static str, timeout: Duration }, // Juggler
    AutomationPing { timeout: Duration },              // CDP: ответ на Browser.getVersion
}

pub struct OutputMarker {
    pub stream: Stream,                   // Stdout | Stderr
    pub pattern: MarkerPattern,           // префикс строки или точная строка
    pub meaning: MarkerMeaning,           // ConfigRejected | IdentityMissing | PrefsRejected | Ready
    pub only_before_ready: bool,
}

pub struct StopPlan { pub graceful: GracefulStop, pub timeout: Duration }
pub enum GracefulStop { CloseWindows, AutomationClose }
```

`Issue` — результат проверки перед запуском: `{ field: Option<FieldId>, severity: Error | Warning, code: IssueCode, message: UserFacing }`. `Error` запрещает запуск, `Warning` показывается, запуск разрешён.

`ExitClass` — итог разбора выхода: `Normal`, `StoppedByUs`, `ConfigRejected { reason }`, `IdentityMissing`, `PrefsRejected { pref }`, `StartupTimeout`, `StartupFailed { code }`, `Crashed { code }`, `BlockedByPolicy(PolicyBlock)`, где `PolicyBlock` = `SmartAppControl | CodeIntegrity | Antivirus`.

### 3.2 Трейт

```rust
pub trait EngineAdapter: Send + Sync {
    fn id(&self) -> EngineId;
    fn family(&self) -> BrowserFamily;
    fn capabilities(&self, install: &EngineInstall, host: &HostInfo) -> Capabilities;
    fn inspect_install(&self, dir: &Path, entry: &IndexPlatform) -> Result<InstallFacts, EngineError>;
    fn validate(&self, req: &LaunchRequest<'_>) -> Vec<Issue>;
    fn launch_plan(&self, req: &LaunchRequest<'_>) -> Result<LaunchPlan, EngineError>;
    fn trial_plan(&self, install: &EngineInstall, scratch: &Path, closed_port: u16) -> LaunchPlan;
    fn preview(&self, req: &PreviewRequest<'_>) -> PreviewSource;
    fn parse_preview(&self, out: &ProcessOutput) -> Result<EnginePreview, EngineError>;
    fn diff_preview(&self, old: &EnginePreview, new: &EnginePreview) -> PreviewDiff;
    fn classify_exit(&self, exit: &ExitInfo, tail: &LogTail, phase: LaunchPhase) -> ExitClass;
    fn seal_excludes(&self, install: &EngineInstall) -> ExcludeSet;
}
```

| Метод | Что делает | Ошибки |
|---|---|---|
| `capabilities` | Возможности конкретной версии на конкретном хосте: базовая матрица (§4) с поправками от `known_issues` | — |
| `inspect_install` | Вызывается при установке после проверки хэшей. AliasMode: ничего сверх проверки исполняемого файла. Camoucat: читает и разбирает `properties.json`, проверяет `camoufox.cfg` и совместимость схемы с нашим выпуском конфига (§7.7) | `IncompatibleBuild` |
| `validate` | Чистая проверка запроса: пределы хоста, формат значений, окно против экрана, известные проблемы версии | — (возвращает список `Issue`) |
| `launch_plan` | Строит полный план. Детерминирован: одинаковый запрос даёт одинаковый план (кроме путей и `launch_id`) | `EngineError` при невозможности собрать план |
| `trial_plan` | Пробный запуск сразу после установки: показывает, не блокирует ли Windows движок (§5.12). Временный профиль, прокси на заведомо закрытый порт | — |
| `preview` | AliasMode: `PreviewSource::RunProcess(plan)` с `--fingerprint-explain`. Camoucat: `PreviewSource::FromIdentity`, предпросмотр рисуется из нашей идентичности | — |
| `parse_preview`, `diff_preview` | Разбор вывода предпросмотра и сравнение двух предпросмотров (для обновления версии) | `PreviewUnparsable` |
| `classify_exit` | По коду выхода, хвосту вывода и фазе (`Starting`, `Running`, `Stopping`) решает, что случилось | — |
| `seal_excludes` | Что не попадает в архив зашифрованного профиля (09 §6) и в экспорт данных браузера (08 §4.5 ссылается на этот же метод; функция одна). Пути относительно `browser\`, компоненты сравниваются без учёта регистра, `*` заменяет один компонент (`Default\Storage\ext\*\*\GPUCache`). Списки задают 09 §6.1 (AliasMode) и §6.2 (Camoucat), они сверены с исходниками Chromium и Firefox 159; версия установки передаётся, чтобы новая сборка могла добавить путь. Данные сайтов из 09 §6.3 в набор не входят никогда. Чистые данные в `aliasmode/excludes.rs` и `camoucat/excludes.rs`, золотой тест против 09 | — |

### 3.3 Реестр

`EngineRegistry` создаётся в `hp-core` при старте списком `Arc<dyn EngineAdapter>`. Поиск по `EngineId`. Если профиль или индекс ссылается на неизвестный движок, пользователь видит «Движок {id} не поддерживается этой версией HiddenPool» (такое бывает после импорта профиля из более новой версии). Записи индекса с неизвестным `id` игнорируются: так старые версии приложения переносят новый индекс.

### 3.4 Исполнитель планов

`EngineRunner::launch(plan)` по шагам:
1. Предпроверки: профиль не запущен по нашему состоянию; папка профиля не занята чужим процессом (§10.2); исполняемый файл совпадает с `executable_sha256` (быстрая проверка перед каждым запуском, файлы весят единицы МБ).
2. Выполнить `FileOp` по порядку. Любая ошибка останавливает запуск, файлы, записанные раньше, не откатываются: все операции идемпотентны и повторяются при следующем запуске.
3. Окружение: взять окружение приложения, убрать `remove_prefixes` и `remove_exact`, добавить `set`.
4. Создать каналы: stdout и stderr всегда, канал автоматизации если `automation` задан.
5. Запустить через `hp-platform::spawn` (§10.1).
6. Запустить чтение вывода (§10.4) и ожидание готовности (§10.3). Концы канала автоматизации сразу после запуска уходят в `hp-core`: при `Readiness::AutomationPing` готовность подтверждает `hp-automation` через `hp-core`, при `StdoutLine` исполнитель видит строку сам.
7. После готовности — событие `EngineEvent::Ready`, профиль в состоянии `Running`.

### 3.5 Место для Camouwolf и Fury

Трейт не меняется, меняются только данные плана и возможностей.

| Движок | Что нужно | Чем покрыто |
|---|---|---|
| Camouwolf (BSD-3, Chromium, интерфейс `CAMOU_CONFIG`) | Нарезка `CAMOU_CONFIG_N` как у Camoucat; гео ключом не задаётся, нужен CDP `Emulation.setGeolocationOverride` после старта | `camou_env.rs`; `Capabilities.geolocation = Cdp` (требует управляемого режима); `post_launch: [CdpSetGeolocation]` |
| Fury core (BSD-3 патчи, Windows x64 и macOS arm64) | JSON-конфиг через наследуемый HANDLE (`--fury-fp-file-handle=<HANDLE>`), расширения с `--disable-extensions-except` | `inherited: [InheritedResource::FileHandle]` и `Arg::HandleRef` (значение HANDLE известно только при запуске); `chromium_prefs.rs` |

---

## 4. Матрица возможностей

### 4.1 Тип

```rust
pub struct Capabilities {
    pub family: BrowserFamily,
    pub identity_source: IdentitySource,      // EngineFromSeed | ShellConfig
    pub fields: BTreeMap<FieldId, FieldSupport>, // Yes | Advanced | ReadOnly(reason) | No(reason)
    pub personas: BTreeMap<OsFamily, PersonaSupport>, // для ОС хоста: Allowed | Warn(reason) | Blocked(reason) | Hidden(reason)
    pub noise: NoiseControl,                  // PresenceFlag | Pref
    pub proxy: ProxySupport,                  // socks5_noauth, udp_relay, quic_over_socks, remote_dns
    pub extensions: ExtensionFormat,          // UnpackedDir | XpiInProfile
    pub automation: AutomationProtocol,       // Cdp | Juggler
    pub modes: ModeSupport,                   // normal, managed, switch_requires_restart, managed_survives_app_crash
    pub headless: bool,
    pub geolocation: GeoOverride,             // Flag | ConfigKey | Cdp
    pub window_label: bool,
    pub screencast: Support,
    pub session_restore: SessionRestore,      // AllModes | NormalOnly
    pub hide_loopback_ports: bool,
    pub external_endpoint: ExternalEndpoint,  // CdpViaProxy | None
    pub preview: PreviewKind,                 // EngineExplain | OwnIdentity
    pub drm: Support,
}
```

Причина недоступности — ключ i18n. Интерфейс и MCP показывают только поддерживаемое; если поле ожидаемо, но недоступно (например, память устройства у Firefox), оно видно серым с причиной. Поля, которые для движка не имеют смысла, не показываются.

`PersonaSupport::Hidden` — персона не показывается нигде: ни в выборе ОС, ни в списках MCP. Запрос такой персоны через MCP, экспертный JSON или импорт получает ошибку с причиной (§6.8). Так главный документ (§10) скрывает в v1 чужую ОС у AliasMode на Windows. Значение приходит из `known_issues` версии (§5.3): когда движок исправит проблему, запись новой версии выйдет без этого id, и персона вернётся без выпуска приложения (в расширенном уровне, с пометкой «чужая ОС», 04-fingerprints).

### 4.2 Возможность × движок

«M0» в клетке значит, что значение проверяется на спайке; до проверки действует указанное.

| Возможность | AliasMode 159 | Camoucat 159.0-beta.43 | Источник |
|---|---|---|---|
| Кто собирает машину | Движок из сида и своего каталога; мы храним сид и параметры флагов | Наш сэмплер, результат в `CAMOU_CONFIG` | 02 §3.1; гл. док §8 |
| Предпросмотр отпечатка | `--fingerprint-explain` (M0: формат вывода) | Из нашей идентичности | 02 §6.1; 00 G3 |
| Персона ОС на Windows-хосте | Только Windows. macOS и Linux в v1 скрыты (`Hidden`): macOS-персона в 159 не запускается (не влезает в командную строку), Linux-персону FPJS отмечает как аномалию | Windows; macOS и Linux в расширенном уровне с предупреждением (шум canvas, рендер текста хостовый) | гл. док §10; 02 §3.1; 07 §6 |
| Шум canvas | Флаг присутствия `--fingerprint-noise` | Преф `privacy.baselineFingerprintingProtection.overrides` | 02 §6.1; 03 §3.4 |
| Вход сети | `--proxy-server=socks5://127.0.0.1:<port>`, без пароля | Префы `network.proxy.*` в `user.js`, без пароля | гл. док §9; 02 §11.4; 03 §3.9 |
| UDP через SOCKS5 (WebRTC) | Да (патчи движка) | Да (патч `webrtc-socks5-udp`) | гл. док §9; 02 §9.3; 03 §3.9 |
| QUIC/HTTP3 через SOCKS5 | Да (патчи движка) | Нет ни в одной сборке; HTTP/3 всегда выключен | гл. док §9; 02 §9.3; 03 §3.9 |
| DNS на стороне маршрута | Да (`socks5://` резолвит удалённо) | Да (`socks5_remote_dns`) | 04 §4 |
| Запрет отката «напрямую» | Один прокси без `direct://` | `network.proxy.failover_direct=false` (M0) | 04 §7; 03 §3.9 |
| Геолокация | Флаг `--fingerprint-geolocation` | Ключи `geolocation:*` | 02 §6.1; 03 §3.2 |
| Часовой пояс, языки | Флаги `--fingerprint-timezone`, `--fingerprint-locale` | Ключи `timezone`, `locale:*` | там же |
| IP в WebRTC | `--fingerprint-webrtc-ip`, `--fingerprint-webrtc-udp` | Ключи `webrtc:ipv4`, `webrtc:ipv6` | там же |
| Только IPv4 | Не нужно: весь трафик через SOCKS5 по именам | Ключ `network:ipv4Only` | 07 §9.1 |
| Формат расширений | Распакованный каталог, `--load-extension`, `key` в manifest (открытый ключ разработчика из CRX, гл. док §11), ESB выключен | `<profile>/extensions/<gecko_id>.xpi` | 06 A1, A2 |
| Известные ограничения расширений | Расширение не получает `runtime.onStartup` | Неподписанные помечены в about:addons (странице не видно) | 02 §8; 06 A2 |
| Протокол автоматизации | CDP по pipe | Juggler по pipe (`-juggler-pipe`) | гл. док §12 |
| Режимы | Обычный и управляемый; переход только перезапуском | Обычный и управляемый; переход только перезапуском | §8 |
| Что управляемый режим меняет для страниц | Известного нет (CDP без `Runtime.enable`, M0) | Выключены fission-изоляция и bfcache, `focusmanager.testmode`, нет восстановления вкладок | 03 §5.3 |
| Переживает падение приложения | Обычный: да. Управляемый: нет, обрыв pipe закрывает браузер (M0 п. 4) | Обычный: да. Управляемый: нет | гл. док §6.1; 01 §3.4; 03 §5.2 |
| Headless (только параметр MCP `profile_launch.headless`, в интерфейсе не выбирается; 06-mcp-automation §7.3) | `--headless=new` | `-headless` | 02 §8; 03 §6.5 |
| Внешний доступ для Playwright и Puppeteer | CDP через наш прокси с токеном поверх того же pipe (только управляемый режим) | Нет в v1; только MCP | гл. док §12; 06 C3 |
| Метка окна | `--aliasmode-window-label` | Нет | 02 §6.1; 00 §3 |
| Screencast | В протоколе есть (`Page.startScreencast`), в v1 не используется | В Juggler не проверено; в v1 не используется | 00 G19 |
| Восстановление вкладок | В обоих режимах (`--restore-last-session`) | Только обычный режим | 03 §5.3 |
| Скрытие портов приложения от страниц | `--aliasmode-closed-loopback-ports` | Нет флага; запросы к loopback уходят в мост, а мост их отклоняет | гл. док §9; 02 §6.1; 04 §7 |
| Зашифрованный профиль (09) | `--user-data-dir` в `work\browser` на диске или на томе WinFsp; в режиме «в памяти» `--disk-cache-size` | `-profile` в `work\browser`; в режиме «в памяти» предел кэша префами; переменные `MOZ_CRASHREPORTER_*` | 09 §6.5, §7, §8.5 |
| DRM (Widevine) | На Windows не проверено; Spotify отвечает 403 | Не проверено | 02 §3.1 |
| Отказ на плохой конфиг | `apostate: <причина>` в stderr, код 1 | `ERROR: Invalid JSON passed to CAMOU_CONFIG!` (браузер продолжает без отпечатка); `CAMOU_PREFS could not be applied` (браузер закрывается) | 02 §6.1; 03 §3.1, §3.3 |
| Видимость конфига локальным процессам | Сид в argv; собранный профиль в argv дочерних процессов | JSON в окружении процесса | 02 §9.3 |
| Версия браузера в UA | Равна версии движка | Равна версии Firefox сборки (подставляем при выпуске) | 07 R1 |
| Платформы v1 | Windows x64 | Windows x64 | гл. док §2 |
| Размер | Архив ~215 МБ | Архив ~1,33 ГБ, распакованный ~2,6 ГБ | 02 §3.1; 03 §2.2 |
| Подпись бинарников | Нет | Нет | 02 §4; 03 §2.3 |
| Лицензия | GPL-3.0 | MPL-2.0; шрифтовой бандл «только для исследований» | 02 §9.1; 03 §2.4 |

### 4.3 Поле отпечатка × движок

`Yes` — в базовом уровне; `Adv` — в расширенном; `RO` — значение задаёт движок, мы его только показываем из предпросмотра; `No` — недоступно, рядом причина для интерфейса.

| Поле | AliasMode | Camoucat |
|---|---|---|
| ОС персоны | Yes: `--fingerprint-platform` | Yes: строки UA, `navigator.platform`, `navigator.oscpu` |
| User-Agent и UA-CH | RO (из персоны). Голый `--user-agent` запрещён (07 R5) | Вычисляется из идентичности, UA-CH у Firefox нет: No («В Firefox нет Client Hints») |
| Экран | По умолчанию размер монитора флагами `--fingerprint-screen-width/height` (гл. док §10, §9.3); выбор из списка — Adv | По умолчанию монитор (ключи не задаются, 04-fingerprints); выбор из списка — Adv: `screen.*` |
| Окно | Yes: `--window-size`, `--window-position` (§9) | Yes: `window.outer*`, `window.screenX/Y` (§9) |
| DPR | RO (монитор хоста) | Adv: `window.devicePixelRatio` и преф `layout.css.devPixelsPerPx` |
| Ядра | Adv: `--fingerprint-hardware-concurrency`, не больше хоста | Adv: `navigator.hardwareConcurrency` |
| Память устройства | Adv: `--fingerprint-device-memory`, не больше хоста | No («В Firefox нет navigator.deviceMemory») |
| Точки касания | RO | Adv: `navigator.maxTouchPoints` |
| GPU (vendor, renderer) | Yes: `--fingerprint-gpu-host` у персоны ОС хоста, по умолчанию (гл. док §10); Adv: `--fingerprint-anchor`; Эксперт: `--fingerprint-gpu-vendor/renderer` | Adv: `webGl:vendor`, `webGl:renderer` (одной записью с параметрами) |
| Параметры WebGL, расширения, точность | RO (из семейства GPU) | Adv: `webGl:*`, `webGl2:*` |
| WebGPU | RO | Преф `dom.webgpu.enabled`: только для GPU хоста |
| Политика canvas | Adv: шум или реальный | Adv: шум или реальный |
| Audio | RO | Adv: `AudioContext:*` |
| CPU-вендор | RO | Adv: `cpu:arch`, `cpu:manufacturer` и преф `general.cpu_identity` |
| Шрифты | RO (G3: `--apostate-profile` не изучен, в v1 не используется) | Adv: `fonts` |
| Голоса | RO | Adv: `voices` |
| Медиаустройства | RO | Adv: `mediaDevices:*` |
| Языки | Yes: `--fingerprint-locale` | Yes: `locale:*`, `headers.Accept-Language` |
| Часовой пояс | Yes: `--fingerprint-timezone` | Yes: `timezone` |
| Геолокация | Yes: `--fingerprint-geolocation` | Yes: `geolocation:*` |
| WebRTC | Yes: IP и UDP флагами | Yes: `webrtc:*` и префы `media.peerconnection.*` |
| DNT, GPC | No («AliasMode не подменяет») | Adv: префы `privacy.donottrackheader.enabled`, `privacy.globalprivacycontrol.enabled` |
| Батарея | RO | No (ключи `battery:*` удалены в сборке) |
| Клавиатура Windows на чужом хосте | RO | Adv: `input:windowsKeyboard` |

Правила выбора значений (что ставить по умолчанию, когда включать шум, какие наборы допустимы) описаны в 04-fingerprints. Адаптер отвечает только за перенос значений в формат движка и за проверку, что движок их примет.

---

## 5. Менеджер пакетов

**Что есть в M2 (решения исполнителя).**

**Что есть в M5 (решения исполнителя, проверено на настоящих браузерах 22.12.2026).** AliasMode всегда получает `--host-resolver-rules=MAP * 192.0.2.1 , EXCLUDE 127.0.0.1`: иначе имена STUN-серверов он ищет через DNS компьютера, мимо прокси. Из-за этого флага Chromium пишет в каждом окне «unsupported command-line flag», поэтому рядом идёт `--test-type`: полосы нет, а страница разницы не видит (сверено 23.12.2026: все значения и заголовки одинаковы). Сетевой процесс узнаёт этот адрес, задаёт вопрос своим STUN-серверам и отвечает от имени 192.0.2.1; TURN по TCP идёт через прокси по имени, TURN по UDP по имени не работает. Политика WebRTC — `default`: только с ней звонок выглядит как в обычном Chrome (`.local` и адрес выхода). Адрес выхода браузеру называется (`--fingerprint-webrtc-ip`), только когда прокси не менял адрес хотя бы час: названный при запуске адрес устаревает, а в SDP виден настоящий. Названный адрес стоит во всех кандидатах, в том числе там, где странице разрешён микрофон и имён `.local` нет. Адрес не проверен временем: датаграммы проходят — браузер узнаёт его сам, не проходят — вход их теряет, и страница видит только `.local`. Датаграммы запретил человек или профиль идёт через Tor, а адреса нет: политика `disable_non_proxied_udp`, звонку остаётся только TURN по TCP. Списки `webrtc.ip_handling_url` и `webrtc.local_ips_allowed_urls` при каждом запуске пусты. Camoucat передаёт имена прокси сам. С M8 вместо `Launch::is_driven` есть `Hands`: `Person` (работает человек, канала нет), `Both` (браузер ведут агент и человек), `Ours` (браузер нужен только программе). Последние два добавляют `--remote-debugging-pipe` или `-juggler-pipe`.


- Список версий только встроенный (`index/engine-index.json`): он приходит с программой, а её подпись проверена. Скачиваемого подписанного индекса, `sequence`, каналов, статусов версий и `known_issues` нет.
- Правда об установке — квитанция `install.json` на диске, таблицы `component_install` нет: папка, которую перенесли или удалили, не может разойтись с базой. Правда о недокачанном — сам файл `.part`; `.part.json` с ETag не нужен, потому что решает SHA-256 всего архива.
- `executable_sha256` может отсутствовать (Camoucat): за программу отвечает хэш архива, а квитанция хранит хэши всех файлов.
- Пауза и закрытие программы оставляют скачанное, отмена удаляет. После перезапуска версия стоит «на паузе» и продолжается по кнопке.
- Работа с версиями идёт не через реестр операций: `engine_install` отвечает сразу, состояние отдаёт `engine_list`, а событие `EnginesChanged` говорит, когда его перечитать (не чаще четырёх раз в секунду). `hiddenpool cli engine_install --wait` сам смотрит в `engine_list` раз в секунду и отвечает, когда версия установлена или не вышло.
- Пробного запуска, состояния Smart App Control и запасной сборки beta.42 нет. Перевод профилей на новую версию описан в §5.10.

Один менеджер на все внешние программы: движки (`kind: "engine"`), программы сети (`kind: "sidecar"`: Xray-core, hysteria, lyrebird; их версии и источники описывает 03-network §12) и гео-базы (`kind: "data"`: DB-IP Lite, 03-network §8.5). Модуль `hp-engines::packages`. Файл индекса, его место, обновление и ключи подписи задаёт 08-storage-packaging §8–9; этот раздел описывает поля записей и то, как менеджер ими пользуется. Обе спецификации описывают один и тот же файл `engine-index.json`.

### 5.1 Индекс версий

Формат наш, JSON в UTF-8, не больше 1 МиБ, файл `engine-index.json`. Верхний уровень:

| Поле | Тип | Смысл |
|---|---|---|
| `schema` | число, сейчас `1` | Версия формата. Другое значение: индекс не используется, в разделе «Движки» строка «Для новых версий движков нужна новая версия HiddenPool» |
| `sequence` | u64 | Монотонный номер выпуска индекса. Принимается только индекс с `sequence` не меньше текущего (защита от отката на старый индекс; правило — 08-storage-packaging §8.4) |
| `issued_at` | RFC 3339 | Время подписи |
| `components` | массив | Записи версий |

Запись версии:

| Поле | Тип | Смысл |
|---|---|---|
| `id` | строка | `aliasmode`, `camoucat`, `xray`, `hysteria`, `lyrebird`, `dbip-city-lite`, `dbip-asn-lite` |
| `kind` | `engine`, `sidecar` или `data` | |
| `name` | строка | Название для интерфейса: «AliasMode Chromium», «Camoucat», «Xray-core» |
| `version` | строка | Наша строка версии. Уникальна в паре с `id` |
| `browser_version` | строка | Только движки: версия Chromium или Firefox |
| `channel` | `stable` или `testing` | §5.3 |
| `recommended` | bool | Версия по умолчанию для новых профилей в своём канале. Ровно одна на пару `id` и канал |
| `rollback_only` | bool, по умолчанию `false` | «Только для отката» (гл. док §8): прежний релиз AliasMode без манифеста (§6.1). Никогда не `recommended`, новым профилям и в «Обновить движок» не предлагается (§5.10) |
| `status` | `active`, `deprecated`, `revoked` | §5.10 |
| `status_reason` | `{ "ru": "…", "en": "…" }` или `null` | Текст для пользователя (подписан вместе с индексом) |
| `license` | SPDX | `GPL-3.0-only`, `MPL-2.0`… |
| `homepage` | URL | Страница проекта для «О программе» |
| `notes` | `{ "ru": "…", "en": "…" }` или нет | Пояснение для пользователя (например, о шрифтах Camoucat) |
| `attribution` | `{ "text", "url" }` или нет | Только `data`: что показывать рядом с данными (DB-IP) |
| `provenance` | `upstream` (по умолчанию) или `hiddenpool-build` | Только `sidecar`: файл апстрима или наша воспроизводимая сборка из тега апстрима (lyrebird, гл. док §9; сборка и проверка — 08 §8.1, §8.5) |
| `min_app_version` | semver | Ниже этой версии приложения запись скрыта |
| `released_at` | дата | Дата релиза апстрима |
| `upstream` | `{ "repo", "tag" }` | Откуда релиз |
| `known_issues` | массив id | §5.3 |
| `engine_meta` | объект | AliasMode: `catalogue_version`, `package_version`. Camoucat: `interface`, `source_commit`, `upstream_manifest_sha256`, `juggler_protocol_sha256` |
| `platforms` | объект | Ключ: `windows-x64`, `macos-arm64`, `macos-x64`, `linux-x64`, `any` (для `data`). В v1 обязателен только `windows-x64` |

Запись платформы:

| Поле | Смысл |
|---|---|
| `url` | HTTPS-ссылка на ассет апстрима |
| `size` | Размер архива в байтах |
| `sha256` | SHA-256 архива |
| `archive` | `zip`, `tar.gz`, `tar.zst`, `tar.xz`, `gz`, `raw` |
| `archive_root` | Каталог внутри архива, где лежит сборка; пустая строка, если файлы в корне |
| `extract` | `null` — всё; список путей — только они (Xray, Tor Expert Bundle) |
| `executable` | Путь к исполняемому файлу относительно `archive_root`; у `data` — `null` |
| `executable_sha256` | SHA-256 исполняемого файла |
| `output`, `output_sha256` | Для `gz` и `raw`: имя и хэш итогового файла |
| `license_files` | Файлы лицензий внутри установки для «О программе» |
| `unpacked_size` | Сумма распакованных размеров |
| `entries` | Число записей в архиве |
| `source_url` | Ссылка на точные исходники этой сборки (требование GPL и MPL) |
| `source_revision` | Коммит исходников |
| `patch_series_sha256` | Только AliasMode, из манифеста релиза. Хранится по платформам: у macOS другая ревизия |

Пример. На месте значений, которых нет в исследованиях, стоят заглушки `<…>`: их заполняет сборщик индекса (§5.2).

```json
{
  "schema": 1,
  "sequence": 1,
  "issued_at": "2026-12-13T12:00:00Z",
  "components": [
    {
      "id": "aliasmode", "kind": "engine", "name": "AliasMode Chromium",
      "version": "159.0.8154.34-aliasmode.1", "browser_version": "159.0.8154.34",
      "channel": "stable", "recommended": true, "status": "active", "status_reason": null,
      "license": "GPL-3.0-only", "min_app_version": "0.1.0", "released_at": "2026-11-29",
      "upstream": { "repo": "aliasmode/aliasmode-chromium", "tag": "v159.0.8154.34-aliasmode.1" },
      "known_issues": ["macos_persona_on_windows_host", "linux_persona_fpjs_anomaly",
                       "ext_no_runtime_on_startup", "widevine_unverified", "unsigned_windows_binaries"],
      "engine_meta": { "catalogue_version": 2, "package_version": "0.5.1" },
      "platforms": {
        "windows-x64": {
          "url": "https://github.com/aliasmode/aliasmode-chromium/releases/download/v159.0.8154.34-aliasmode.1/aliasmode-chromium-159.0.8154.34-windows-x64.zip",
          "size": 214909917,
          "sha256": "eb6eb8dc1f11d728f7e4546fefd3433e23e367878c203ab4f2099a41d113b9c3",
          "archive": "zip",
          "archive_root": "aliasmode-chromium-159.0.8154.34-windows-x64",
          "executable": "chrome.exe",
          "executable_sha256": "e0a1b141108654a41fc4d03d1f6f95c92f16af954e5d8f16bec73a9aba24afcb",
          "unpacked_size": "<…>", "entries": "<…>",
          "source_url": "https://github.com/aliasmode/aliasmode-chromium/tree/7cb4fd0e4efc4fe218acc5fb3abb0959e9fd0990",
          "source_revision": "7cb4fd0e4efc4fe218acc5fb3abb0959e9fd0990",
          "patch_series_sha256": "<…>"
        }
      }
    },
    {
      "id": "camoucat", "kind": "engine", "name": "Camoucat",
      "version": "159.0-beta.43", "browser_version": "159.0",
      "channel": "stable", "recommended": true, "status": "active", "status_reason": null,
      "license": "MPL-2.0", "min_app_version": "0.1.0", "released_at": "2026-11-22",
      "upstream": { "repo": "daijro/camoufox", "tag": "v159.0-beta.43" },
      "known_issues": ["unsigned_windows_binaries", "gpu_probe_timeout", "tz_leak_lastmodified"],
      "engine_meta": {
        "interface": 1,
        "source_commit": "f24d59ce091bb6a8abdb69a9a1943cba501020e9",
        "upstream_manifest_sha256": "fff0bf2227fd82620807b2bd0d2db43c379762a85a91b688f62afd3e5f1e190c",
        "juggler_protocol_sha256": "<…>"
      },
      "platforms": {
        "windows-x64": {
          "url": "https://github.com/daijro/camoufox/releases/download/v159.0-beta.43/camoufox-159.0-beta.43-win.x86_64.zip",
          "size": 1327924520,
          "sha256": "e9bba4a1057dec1ecb84c40d860529b67ecd18a70a3ad47ad4055522f3b092b4",
          "archive": "zip", "archive_root": "<…>", "executable": "camoufox.exe",
          "executable_sha256": "<…>", "unpacked_size": "<≈ 2 599 000 000>", "entries": 2378,
          "source_url": "https://github.com/daijro/camoufox/tree/f24d59ce091bb6a8abdb69a9a1943cba501020e9",
          "source_revision": "f24d59ce091bb6a8abdb69a9a1943cba501020e9"
        }
      }
    }
  ]
}
```

Запасная версия Camoucat (гл. док §4, §8): сборка не старше beta.42. Сейчас это `159.0-beta.42` (Firefox 159.0, релиз 2026-11-15, ассеты `camoufox-*`), `browser_version` `159.0`, `recommended: false`, только платформа `windows-x64`: зависание при старте на macOS (#1116) v1 не касается, а записи macOS для этой версии в индексе не будет. На GitHub у релиза флаг prerelease, поэтому канал `stable` сборщик индекса ставит ему явно и только после смоук-тестов и стенда детекта (§5.3). `size` и `sha256` архива `camoufox-159.0-beta.42-win.x86_64.zip` сборщик берёт из поля `digest` ассета (§5.2). Если beta.42 стенд не пройдёт, запасной становится следующая после beta.43 сборка, которая его пройдёт.

### 5.2 Подпись, ключи, хостинг

Подпись, ключи, место публикации и порядок обновления задаёт 08-storage-packaging §8.3–8.5 и §9; здесь кратко то, на что опирается менеджер пакетов.
- Подпись: minisign (Ed25519). Рядом с индексом лежат подписи `engine-index.json.<keyid>.minisig` (во время смены ключа их две). Проверка `minisign-verify` 0.3.2 по встроенным в бинарник открытым ключам индекса (`INDEX_KEYS`, до двух, 08 §9).
- Ключей индекса до двух: действующий и новый на время смены. **Решение исполнителя спецификации:** так ключ меняется без выпуска, который не сможет проверить новый индекс. Ключ, по которому подписан файл, выбирается по key id из подписи. Порядок смены — 08 §9.3.
- Доверенный комментарий подписи имеет вид `hiddenpool-index sequence=<n>`. Приложение сверяет `sequence` из комментария с полем JSON: подпись нельзя переложить на другой индекс.
- Срока годности у индекса нет. **Решение исполнителя спецификации:** приложение без сети не должно терять возможность запускать установленные версии.
- Хостинг: GitHub Pages проекта, снимок в каждом релизе приложения, зеркала пользователя и загрузка из файла (08 §8.3). Владелец и имя репозитория на GitHub — одна константа сборки, не настройка; её задаёт владелец до первого публичного релиза (гл. док §15).
- Встроенный индекс: копия `index/engine-index.json` на коммите сборки вшивается в бинарник (`include_bytes!`, 08 §8.3). Действующий индекс — тот из встроенного и последнего сохранённого, у которого больше `sequence`. Без сети приложение знает все версии, известные на момент сборки.
- **В M9 решено иначе:** индекс приходит вместе с программой и отдельно не скачивается, поэтому следующего пункта и настроек `index.*` нет.
- Загрузка индекса: через 30 с после старта, раз в 24 часа и при открытии раздела «Движки», если с прошлой проверки прошло больше часа; по кнопке «Проверить сейчас» (08 §8.4). Таймаут 20 с. Трафик идёт напрямую или через маршрут приложения (гл. док §9). Автопроверку можно выключить в настройках (`index.auto_refresh`).
- Ошибки: подпись не сошлась, `sequence` меньше текущего, JSON не разобрался — скачанный индекс отбрасывается, работает прежний, в разделе «Движки» строка с причиной и временем последнего удачного обновления.
- Сборщик черновика записи — подкоманда `cargo xtask engine-index` в репозитории (не в продукте). Он берёт метаданные релизов апстрима через GitHub API, применяет правила тегов (§6.1, §7.1), скачивает ассеты, сверяет SHA-256 с `manifest.json` AliasMode (у записей `rollback_only` — с `SHA256SUMS.txt` релиза, §6.1) или с `digest` ассета Camoucat, распаковывает и считает `executable_sha256`, `unpacked_size`, `entries`, `juggler_protocol_sha256` и предлагает изменение `index/engine-index.json` через pull request. Проверку (`cargo xtask index-validate`), увеличение `sequence`, подпись и публикацию делает CI по 08 §8.5.

### 5.3 Каналы и правила включения версий

- `stable` — версии, прошедшие смоук-тесты на Windows и стенд детекта (гл. док §18). По умолчанию у всех пользователей.
- `testing` — версии после смоук-тестов, до стенда детекта. Пользователь включает канал переключателем «Показывать тестовые версии» в «Настройки → Обновления» (07-ui §8.2). Версии `testing` видны только в этом канале; профиль, закреплённый за версией `testing`, отмечен в интерфейсе.
- Чего в индексе не бывает: тегов `gates-candidate-*`; записей AliasMode без `manifest.json`, кроме прежних релизов с `rollback_only: true` после стенда детекта (§6.1, гл. док §8); сборок Camoucat старше `beta.42` (гл. док §4: в beta.41 окно, запущенное без Playwright, не теряет фокус, #1037); записи macOS у `v159.0-beta.42` (зависает на старте, #1116; macOS — этап 2).
- Флаг prerelease на GitHub для AliasMode игнорируется (у этого репозитория все релизы pre-release). Для Camoucat флаг prerelease задаёт канал по умолчанию: без флага `stable`, с флагом `testing`. Так `v159.0-beta.45` (ассеты `camoucat-*`) попадает в `testing`. Исключение — запасная сборка (§5.1): ей сборщик ставит `stable` явно, после стенда детекта.
- `cargo xtask index-validate` (08 §8.5) отклоняет индекс, если у записи `rollback_only: true` стоит `recommended: true`, если у записи AliasMode без `rollback_only` нет `patch_series_sha256` и если версия Camoucat старше `beta.42`.

Известные проблемы версий (`known_issues`) — справочник id, который знает приложение. Неизвестный id игнорируется с записью в лог.

| id | Движок | Как влияет |
|---|---|---|
| `macos_persona_on_windows_host` | AliasMode | Персона macOS на Windows-хосте `Hidden` (гл. док §10) |
| `linux_persona_fpjs_anomaly` | AliasMode | Персона Linux на хосте другой ОС `Hidden` (гл. док §10): Fingerprint Pro помечает Linux-персоны AliasMode как аномалию |
| `ext_no_runtime_on_startup` | AliasMode | Пометка у затронутых расширений в библиотеке и в группах расширений (гл. док §18; какие расширения затронуты, решает 05-extensions §6.5; текст §6.10) |
| `widevine_unverified` | AliasMode | `drm = Unknown`, подсказка у профиля |
| `unsigned_windows_binaries` | оба | Предупреждение перед загрузкой при включённом Smart App Control (§5.12) |
| `gpu_probe_timeout` | Camoucat | Таймаут пробы GPU 60 с вместо 30 с |
| `tz_leak_lastmodified` | Camoucat | Пометка в разделе «Отпечаток»: `document.lastModified` и XSLT показывают зону хоста (#1130) |

### 5.4 Раскладка на диске

Папка движков — каталог, в котором лежат `engines\` (движки) и `sidecars\` (внешние программы сети). По умолчанию это local root, то есть `%LOCALAPPDATA%\HiddenPool\` (гл. док §13; в портативном режиме — папка данных рядом с exe; раскладку local root задаёт 08-storage-packaging §1.1). Её можно перенести на другой диск (гл. док §13, §5.14): тогда `engines\` и `sidecars\` лежат в выбранной папке, а `index\` и `downloads\` остаются в local root. Путь даёт `hp-platform::paths`, остальной код его не строит.

```
<local root>\index\       engine-index.json, его подписи, state.json (sequence, время проверки, канал)
<local root>\downloads\   <id>-<version>-<platform>.<archive>.part и .part.json
<папка движков>\sidecars\<id>\<version>\ …   программы сети (03-network §12)
<папка движков>\engines\
  aliasmode\
    159.0.8154.34-aliasmode.1\
      install.json
      aliasmode-chromium-159.0.8154.34-windows-x64\chrome.exe …
    .staging-<version>-<random>\   (только во время установки)
    .trash-<version>-<random>\     (только во время удаления)
  camoucat\
    159.0-beta.43\install.json, <archive_root>\camoufox.exe, properties.json, camoufox.cfg …
```

Исполняемый файл: `<каталог версии>\<archive_root>\<executable>`. Архив после успешной установки удаляется.

`install.json` (наша квитанция):

```json
{
  "schema": 1, "id": "camoucat", "version": "159.0-beta.43", "platform": "windows-x64",
  "archive_sha256": "…", "archive_root": "…", "executable": "camoufox.exe", "executable_sha256": "…",
  "index_sequence": 1, "installed_at": "2026-12-13T12:30:00Z", "app_version": "0.1.0",
  "facts": { "interface": 1 },
  "files": [ { "p": "xul.dll", "s": 191234567, "h": "…" } ]
}
```

`files` — каждый распакованный файл с размером и SHA-256, посчитанными при распаковке. По этому списку работает «Проверить файлы» (§5.11). Список установленных версий в базе — таблица `component_install` (сущность EngineInstall главного документа §7; физическая схема 08 §2.5): `rel_path` считается от корня компонентов, поэтому перенос папки (§5.14) строк не меняет; статус `installing`, `installed`, `broken` или `removing` идёт за состояниями §5.5 и §5.11. **Решение исполнителя спецификации:** отдельный подписанный список файлов не нужен; локальный список ловит то, что ломается на практике: удаление антивирусом и порчу диска.

### 5.5 Установка: состояния

```
NotInstalled ─► Queued ─► CheckingSpace ─► Downloading ⇄ Paused
                                              │  ⇅ RetryWait(attempt)
                                              ▼
                       Verifying ─► CheckingSpace ─► Unpacking ─► VerifyingFiles ─► Inspecting ─► TrialRun ─► Installed
Любое состояние ─► Failed(reason)          Downloading ─► Cancelled
TrialRun ─► Installed(blocked: PolicyBlock)
```

- Одновременно не больше 2 загрузок; одна версия ставится в один поток. **Решение исполнителя спецификации:** архивы Camoucat по 1,3 ГБ, больше двух параллельно только делят канал.
- Если пользователь запускает профиль с неустановленной версией, установка ставится в очередь, а строка профиля показывает прогресс. Запуск продолжится сам после установки, если пользователь не отменил. Так ждёт только человек в окне: агент и командная строка сразу получают `not_installed`. Как только версия установлена, исправлена или проверена, ядро забывает отказы `not_installed` и `damaged` у её профилей: они снова просто закрыты.
- `Failed` хранит причину и решает, что с частью файла: ошибки сети оставляют `.part`, несовпадение хэша удаляет его.

### 5.6 Загрузка с докачкой

- Клиент `reqwest` 0.13 с rustls, только HTTPS, до 10 переадресаций (GitHub переадресует на свой CDN). Клиент приходит из `hp-core`, уже настроенный на прямой выход или маршрут приложения.
- Рядом с `.part` лежит `.part.json`: `url`, `size`, `sha256`, `etag`, `last_modified`, `downloaded`.
- Продолжение: `GET` с `Range: bytes=<n>-` и `If-Range: <etag>`, если ETag известен. CDN GitHub отвечает 206 на открытый и явный диапазон, на суффиксный (`bytes=-N`) отвечает 501, поэтому суффиксный не используем (03 §2.2).
  - `206` и `Content-Range: bytes n-(size-1)/size` с `size` из индекса: дописываем.
  - `200`: сервер не принял диапазон, обнуляем файл и качаем сначала.
  - `416`: если длина файла равна `size`, переходим к проверке; иначе обнуляем и качаем сначала.
  - Общий размер в `Content-Range` или длина ответа `200` не равны `size` из индекса: ошибка «размер файла на сервере не совпал», `.part` удаляется.
- Запись буферами по 1 МиБ, `fsync` при паузе и в конце. Прогресс в интерфейс раз в 250 мс: скачано, всего, скорость, оставшееся время.
- Нет данных 60 с: запрос обрывается и повторяется. Повторы через 1, 2, 4, 8, 16, 32 с; после шестой неудачи `Failed(Network)`, `.part` остаётся, кнопка «Повторить» продолжает с того же места.
- Пауза обрывает запрос и сохраняет `.part`. Отмена удаляет `.part`.
- Mark-of-the-Web (`Zone.Identifier`) на скачанные файлы не ставится. SmartScreen поэтому не срабатывает, но Smart App Control от этого не зависит (§5.12).

### 5.7 Проверка SHA-256

- Архив: после загрузки хэш считается по всему файлу в блокирующей задаче (1,3 ГБ — секунды на SSD). **Решение исполнителя спецификации:** хэш не считается на лету, потому что докачка всё равно потребовала бы перечитать начало файла. Несовпадение: файл удаляется, `Failed(HashMismatch)`.
- Исполняемый файл: после распаковки и перед каждым запуском (§3.4).
- Все файлы: при распаковке хэши пишутся в `install.json`; «Проверить файлы» сравнивает их с диском.

### 5.8 Распаковка и защита от zip-slip

Распаковка идёт в `engines\<id>\.staging-<version>-<random>\` на том же томе, что и итоговый каталог: тогда финальное переименование атомарно.

Каждая запись архива проверяется до записи на диск. Запись отклоняется, а установка прерывается с `Failed(UnsafeArchive)`, если:
- `zip::ZipFile::enclosed_name()` вернул `None`;
- путь абсолютный, содержит префикс диска (`C:`), UNC (`\\server`), корень или компонент `..`;
- в имени есть `:` (альтернативные потоки NTFS);
- компонент — зарезервированное имя Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, с любым расширением) или кончается пробелом или точкой;
- запись — символическая ссылка (на Windows не допускаются вовсе; на macOS ссылки из архива ставятся, только если не ведут за пределы папки распаковки; апстрим советует `ditto -x -k`);
- итоговый путь после нормализации не начинается с каталога распаковки.

Защита от zip-бомбы:
- число записей в архиве должно равняться `entries` из индекса;
- сумма распакованных байт не больше `unpacked_size`, размер каждого файла не больше заявленного в его заголовке; превышение обрывает распаковку;
- файлы создаются с `create_new`: каталог распаковки новый, совпадение имён означает дубликат в архиве и считается ошибкой.

Пути длиннее 260 символов пишутся в расширенной форме (`\\?\`). Если итоговый путь длиннее 240 символов, интерфейс предупреждает, что движок может не найти файл, и советует портативный режим в короткой папке.

После распаковки: исполняемый файл на месте и совпадает с `executable_sha256`; `adapter.inspect_install`; запись `install.json`; переименование `.staging-…` в каталог версии. Если переименование падает с отказом доступа или нарушением совместного доступа (антивирус ещё проверяет файлы), 10 повторов с шагом 1 с.

### 5.9 Свободное место

Нужно: `size − уже скачано` на томе `downloads\` и `unpacked_size + 1 ГиБ запаса` на томе папки движков; если это один том (так по умолчанию), требования складываются. После переноса папки движков (§5.14) тома обычно разные. Проверка перед загрузкой и повторно перед распаковкой (тогда нужно только `unpacked_size + 1 ГиБ` на томе папки движков). Свободное место даёт `hp-platform` (`GetDiskFreeSpaceExW`). Для Camoucat это около 5 ГБ, для AliasMode около 1,8 ГБ (точно после того, как сборщик посчитает `unpacked_size`).

### 5.10 Закрепление версии, обновление, откат

**Что есть с 27.12.2026 (решения исполнителя).** Список версий приходит с программой, и новая программа может не знать версию, к которой привязан профиль. Пока эта версия стоит на диске и её программа цела, профиль остаётся на ней. Если её нельзя ни открыть, ни скачать, профиль переходит на рекомендованную версию того же движка, и это запоминается (`EnginesService::leave_withdrawn`). Так происходит после запуска программы, после импорта и когда введён пароль профиля: до него привязка скрыта. Если папка загруженных компонентов недоступна (диск отключён), ничего не меняется. На более старый браузер профиль не переходит никогда: если его версия новее всех известных программе, привязка остаётся, а запуск отвечает, что нужно обновить HiddenPool (`LaunchProblem::NewerBrowser`). User-Agent следует за новой версией сам: в отпечатке хранится только тот, что человек вписал. `engine_version_previous` и статусов версий пока нет.

На новую версию профили переводит человек или агент: `profile_update_browser` для выбранных профилей или для всех, в окне — кнопка у прежней версии на странице «Браузеры» и строка в меню профилей. Команда ставит рекомендованную версию того же движка и никогда не ставит более старый браузер (`Packages::newer`, то же сравнение, что выше). Новая версия должна стоять на диске или скачиваться, иначе ответ `ENGINE_NOT_INSTALLED` и никто не остаётся без браузера. Открытые профили и те, чей браузер ещё скачивается, ждут: они записаны в `run\state.json` (`outdated`) и переходят после закрытия, после загрузки или при следующем запуске программы. Профиль, который за это время заблокировали, переходит, когда введён пароль. Уже заблокированные профили команда только считает: до ввода пароля их версия не видна. Копия профиля сразу получает рекомендованную версию: данных прежнего браузера в ней нет.

Профиль хранит `engine: EngineId`, `engine_version: EngineVersion` и `engine_version_previous: Option<EngineVersion>`.

- Движок профиля не меняется никогда (гл. док §7): машина отпечатка принадлежит движку (у Camoucat её собирает наш сэмплер, у AliasMode сам движок по сиду), а данные Chromium и Firefox несовместимы. Чтобы сменить движок, пользователь клонирует профиль с другим движком: настройки копируются, данные браузера нет, копия всегда получает новый отпечаток.
- Новый профиль получает `recommended` версию канала пользователя. Если она не установлена, профиль создаётся, а установка начнётся при первом запуске.
- Версия профиля меняется только явным действием: «Обновить движок» в панели профиля, массово для выделенных профилей или из раздела «Движки» («Перевести профили на версию…»). С заблокированным профилем в выделении массовое действие не предлагается (09 §5.3).
- Версии `rollback_only` (§6.1) новый профиль не получает никогда, а «Обновить движок» и «Перевести профили на версию…» их не показывают. Их видно только в выборе версии у существующего профиля, последними, с пометкой «Только для отката: Chromium {155}, сайты увидят более старый браузер». Переход на такую версию — откат браузера, поэтому действует проверка ниже (копия данных по умолчанию) и обязательная разница отпечатка (шаг 2).

Обновление:
1. Поставить новую версию, если её нет.
2. Посчитать разницу отпечатка:
   - AliasMode: предпросмотр на старой и новой версии с тем же сидом и флагами, сравнение строки `catalogue` и полей (§6.7). Если старой версии уже нет на диске, берётся сохранённый в профиле вывод предпросмотра, если он снят на этой версии.
   - Camoucat: идентичность наша, поэтому разница — смена версии Firefox в UA (ожидаемая) и ключи нашего конфига, которые новая сборка больше не принимает (по `properties.json`).
3. Показать итог: «Отпечаток не изменится» или «Отпечаток изменится» со списком полей. Подтверждение.
4. Перезакрепить версию, прежнюю записать в `engine_version_previous`.

Откат профиля — «Вернуть версию {prev}» в панели профиля. Если прежняя версия не на диске и не отозвана, она скачивается.

Откат на более старую версию браузера может повредить данные профиля: Firefox показывает окно «вы запустили более старую версию», поведение Chromium не изучено (M0). Поэтому перед каждым запуском проверяется версия, которой профиль открывали в последний раз:
- AliasMode: файл `Last Version` в корне user-data-dir;
- Camoucat: строка `LastVersion` в `compatibility.ini` профиля.

Если она новее версии запуска и `downgrade_confirmed == false`, запуск не начинается, пользователь видит предупреждение с выбором: «Сохранить копию данных браузера ({размер}) и запустить» (галочка включена по умолчанию) или «Отмена». После подтверждения Camoucat запускается с `-allow-downgrade`. **Решение исполнителя спецификации:** откат через мажорную версию — редкое действие с риском потери cookies, поэтому копия по умолчанию.

Статусы версий в индексе:
- `deprecated` — запуск разрешён, у профиля пометка «Версия устарела: {причина}».
- `revoked` — установка и запуск запрещены. Профиль видит «Версия {v} отозвана: {причина}» и кнопку «Перевести на {recommended}». **Решение исполнителя спецификации:** отзыв нужен на случай подмены релиза у апстрима; продолжать запуск подменённого бинарника хуже, чем остановить профиль.

### 5.11 Удаление и уборка

- Удалить версию можно, если ни один профиль за ней не закреплён, её нет в таблице `sealed_engine_pin` и ни один процесс из неё не запущен. Иначе кнопка недоступна с подсказкой «Используется в N профилях» (по клику таблица профилей фильтруется по `engine:` и версии).
- `sealed_engine_pin` (09 §5.1, §5.3) — открытое множество пар «движок, версия», на которые ссылается хотя бы один зашифрованный профиль, без связи с профилями: у заблокированного профиля закреплённая версия лежит в зашифрованном блоке, и иначе менеджер удалил бы движок, без которого профиль не запустится. Пару добавляет и убирает сервис шифрования (09 §5.3), менеджер пакетов её только читает. У такой версии строка «Нужна заблокированным профилям» с подсказкой «Разблокируйте зашифрованные профили, чтобы увидеть, какие на ней» — без числа и имён. MCP `engine_remove` получает `ENGINE_IN_USE` (06-mcp-automation §7.10) со списком известных профилей и признаком, что версия нужна заблокированным.
- Подтверждение: «Удалить {Движок} {версия}? Освободится {2,6 ГБ}. Файлы можно скачать заново.»
- Шаги: переименовать каталог в `.trash-…` (атомарно; если файл занят, «Версия используется запущенным процессом»), удалить в фоне. Если удаление не закончилось, оно повторяется при следующем старте.
- «Проверить файлы» сравнивает диск со списком в `install.json` и показывает отсутствующие и изменённые файлы с предложением «Установить заново».
- Уборка при старте приложения: каталоги `.staging-*` и `.trash-*`, файлы `.part` старше 14 дней, которых нет в очереди.

### 5.12 Smart App Control и Microsoft Defender

Ни одна сборка движков v1 не подписана, переподписать чужие бинарники мы не можем (гл. док §3). Приложение распознаёт блокировку и объясняет, что делать. Ничего в настройках безопасности Windows приложение само не меняет.

Состояние Smart App Control читает `hp-platform`: значение `VerifiedAndReputablePolicyState` в `HKLM\SYSTEM\CurrentControlSet\Control\CI\Policy` (0 выключен, 1 включён, 2 режим оценки). M0: доступно ли чтение без прав администратора и верны ли значения.

| Когда | Признак | Вывод |
|---|---|---|
| Перед загрузкой | SAC = 1 и у версии `unsigned_windows_binaries` | Предупреждение в окне подтверждения загрузки |
| Перед загрузкой | SAC = 2 | Мягкое предупреждение: режим оценки может включиться сам |
| Распаковка | Запись или переименование падает с `ERROR_VIRUS_INFECTED` (225) или `ERROR_VIRUS_DELETED` (226) | `PolicyBlock::Antivirus` |
| Проверка файлов после распаковки | Файл исчез, нулевой длины или хэш изменился | `PolicyBlock::Antivirus` |
| Пробный запуск или запуск | `CreateProcessW` падает с `ERROR_INVALID_IMAGE_HASH` (577) или процесс выходит с `STATUS_INVALID_IMAGE_HASH` (0xC0000428); при этом SAC = 1 или 2 | `PolicyBlock::SmartAppControl` |
| То же | Тот же код при SAC = 0 | `PolicyBlock::CodeIntegrity` (политика организации) |
| Запуск | `CreateProcessW` падает с 225 | `PolicyBlock::Antivirus` |
| Запуск | Выход с `STATUS_DLL_NOT_FOUND` (0xC0000135) | Проверить файлы; если файлов не хватает, `PolicyBlock::Antivirus` |

Пробный запуск сразу после установки (`trial_plan`) ловит блокировку до того, как пользователь создаст профили:
- AliasMode: `--fingerprint-explain` с временным user-data-dir (§6.7), ожидается код 0 за 30 с;
- Camoucat: `-headless -no-remote -profile <временный> -wait-for-browser about:blank`, прокси в `user.js` временного профиля на закрытый порт; процесс должен прожить 10 с, после чего он останавливается.

Блокировка не удаляет установку: версия остаётся в статусе «Установлена, Windows блокирует запуск», в выборе движка пункт недоступен с этой причиной. Кнопка «Проверить снова» повторяет пробный запуск (пользователь мог выключить SAC или добавить исключение). Тексты сообщений в §11.

### 5.13 Где менеджер пакетов виден пользователю

- Раздел «Движки»: движки с названием и знаком по 07-ui §18 (у Camoucat логотип, у AliasMode своего логотипа нет, поэтому наш нейтральный знак типа, гл. док §14), лицензией и ссылкой на исходники; установленные версии с размером, каналом, статусом и числом профилей (и строкой «Нужна заблокированным профилям», §5.11); доступные версии, `rollback_only` с пометкой «Только для отката»; кнопки «Установить», «Удалить», «Проверить файлы», «Проверить снова» (после блокировки); прогресс загрузки с паузой и отменой; время последней проверки индекса и «Проверить сейчас»; строка о состоянии Smart App Control, если он не выключен.
- Окно подтверждения загрузки: размер архива и места на диске, предупреждение SAC. Для Camoucat при первой загрузке — пояснение про шрифты: «В архиве Camoucat есть шрифты с ограниченной лицензией (только для исследований). HiddenPool их не распространяет: архив скачивается напрямую с GitHub проекта Camoucat».
- Таблица профилей: значок «есть более новая версия движка» (иконка и подсказка, не цвет); «версия устарела» и «версия отозвана» — иконка, текст и цвет.
- «О программе», блок «Движки» (07-ui §8.2): лицензии движков и ссылки на исходники каждой установленной версии; у логотипа Camoucat строка об авторстве и «HiddenPool не связан с …», то же в `THIRD_PARTY_NOTICES` (гл. док §14).
- Настройки → Обновления, блок «Список версий движков и внешних программ» (07-ui §8.2): канал версий, автопроверка индекса, зеркала; сеть для загрузок — общая настройка трафика приложения («Сеть приложения»).
- Настройки → Хранилище (07-ui §8.2): путь «Движки» с занятым местом и `[Перенести…]` (§5.14).

### 5.14 Перенос папки движков

Главный документ (§13) разрешает перенести папку движков вместе с внешними программами на другой диск: одна версия Camoucat занимает около 2,6 ГБ. Переносятся `engines\` и `sidecars\` целиком; `index\` и `downloads\` остаются в local root. Квитанции `install.json` переписывать не нужно: пути в них относительно каталога версии. Путь хранится в `settings.toml`, ключ `[paths] components_dir` (корень компонентов 08 §1.1, §1.6; пусто — local root; правило размещения 01-architecture §13: настройка этой машины). Кнопка `[Перенести…]` у строки «Движки» в «Настройки → Хранилище»; в портативном режиме пути не меняются (07-ui §8.2).

Проверки до начала (модуль `packages::relocate`), пароль для них не нужен:

| Условие | Что видит пользователь |
|---|---|
| Ни один процесс не запущен из `engines\` и `sidecars\`: браузеры профилей (в том числе подхваченные и временные экземпляры самопроверки), воркеры с Xray, hysteria или lyrebird, пробный запуск (§5.12), предпросмотр (§6.7), проба GPU (§7.10). Запущенный файл на Windows не переместить | «Остановите профили (3) и маршруты с внешними программами (2): их файлы открыты, перенести папку нельзя.» `[Показать]` (фильтр таблиц по этим профилям и маршрутам). Перенос не начинается |
| Очередь менеджера пуста: нет загрузок, установок, удалений и «Проверить файлы» | «Дождитесь окончания загрузки {Camoucat 159.0-beta.43} или отмените её.» |
| Цель — пустая или новая папка на локальном диске (`DRIVE_FIXED`, `DRIVE_REMOVABLE`); не внутри текущей папки движков, папки программы и корня профилей, и они не внутри неё | Тексты те же, что у переноса папки профилей (08 §1.6). Корень профилей исключён потому, что при старте его просматривают в поисках зашифрованных папок (09 §7.5) |
| Цель не в папке облачной синхронизации (`hp-platform::fs::cloud_sync_root`, 09 §7.1) | «Папку движков нельзя держать в `<OneDrive>`: клиент синхронизации выгрузит гигабайты в облако и может оставить вместо файлов заглушки, которые без сети не откроются.» Перенос не начинается |
| Свободно на томе цели не меньше `занято × 1,1 + 1 ГиБ` | «На диске `<X:>` нужно `<N>` ГБ, свободно `<M>` ГБ.» |
| Самый длинный путь на новом месте (папка, каталог версии, `archive_root` и самый длинный `files[].p` из `install.json`) не длиннее 240 символов | warning, как в §5.8: «На новом месте путь к файлам движка длиннее 240 символов: движок может не найти файл. Выберите папку ближе к корню диска.» Перенос разрешён |
| Цель на съёмном диске | warning: «Если отключить диск `<E:>`, профили не запустятся, пока его не подключат.» Перенос разрешён |

Сам перенос идёт по шагам и журналу переноса папки профилей (08 §1.6): тот же том — один `rename`; другой том — копирование с прогрессом и отменой, проверка, атомарная запись `components_dir` в `settings.toml`, удаление старой папки. Журнал общий с переносом папки профилей: `folder-move.json` в local root с `"folder":"components"`; сбои и восстановление после падения — как в таблице 08 §1.6. Проверка копии сверяет каждый файл со списком `files` в `install.json` (наличие и размер) и `executable_sha256` каждой версии и каждой внешней программы. На время переноса запуск профилей и маршрутов с внешними программами, загрузки и установки недоступны с подписью «Идёт перенос папки движков».

После переноса:
- Поиск сирот (01-architecture §8.3), проверка «профиль занят» (§10.2) и подхват (§10.8) берут путь из `hp-platform::paths`, то есть уже новый.
- Уведомление: «Движки перенесены в `<D:\HiddenPool>`. Если старая папка была в исключениях Microsoft Defender (§5.12), добавьте новую.» `[Скопировать путь]`.
- Camoucat при следующем запуске каждого профиля увидит в `compatibility.ini` новую папку программы и сбросит кэш старта; данные и расширения профиля остаются (M0 п. 34). Проверка отката (§5.10) не срабатывает: версия та же.

Если при старте папки движков нет (съёмный диск отключён), установленные версии считаются недоступными, а не удалёнными: квитанции и закрепления не трогаются, автозагрузки нет (иначе гигабайты ушли бы на системный диск). Раздел «Движки» и запуск профиля показывают «Папка движков `<E:\HiddenPool>` недоступна. Подключите диск или верните папку на место.» `[Открыть настройки]`.

---

## 6. Адаптер AliasMode

### 6.1 Версия и правила тегов

- Закреплённая версия: `159.0.8154.34-aliasmode.1`, тег `v159.0.8154.34-aliasmode.1`, Chromium 159.0.8154.34, релиз 2026-11-29, каталог `catalogue_version` 2.
- В индекс попадают только теги по шаблону `^v(?P<chromium>\d+\.\d+\.\d+\.\d+)-aliasmode\.(?P<n>\d+)$`, у которых в релизе есть `aliasmode-chromium-<chromium>-manifest.json` и `SHA256SUMS.txt`. SHA-256 архива и исполняемого файла берутся из манифеста и сверяются со `SHA256SUMS.txt` и с фактическим файлом. Исключение — записи «только для отката» ниже.
- Теги `gates-candidate-*` и всё, что не подходит под шаблон, не попадают в индекс никогда (автор прямо пишет «do not install or pin»). Приложение дополнительно отбрасывает записи `aliasmode`, у которых `upstream.tag` не подходит под шаблон.
- Флаг pre-release на GitHub игнорируется: так помечены все релизы репозитория.
- `source_revision` и `patch_series_sha256` хранятся по платформам: сборки macOS собраны из другой ревизии (`824310913ce3…`).
- Сейчас релиз с манифестом один (159). Чтобы было куда откатиться, прежние релизы без манифеста (155.x, например последний `v155.0.8059.85-aliasmode.5`) допускаются только для отката (гл. док §8). Тег подходит под тот же шаблон. SHA-256 архива сборщик индекса берёт из `SHA256SUMS.txt` релиза и сверяет с фактическим файлом, `executable_sha256`, `unpacked_size` и `entries` считает сам после распаковки, `patch_series_sha256` нет (`null`), `engine_meta.catalogue_version` берётся из строки `catalogue` вывода `--fingerprint-explain` этой сборки. Запись попадает в подписанный индекс только после стенда детекта, в канал `stable`, с `rollback_only: true` и никогда с `recommended: true` (§5.1, §5.3). Как приложение её показывает — §5.10.

### 6.2 Каталог профиля

```
profiles\<dir_name>\           profile.dir_name, по умолчанию = id профиля (08 §2.4)
  browser\                    --user-data-dir
    Default\Preferences       правим до запуска (§6.4)
    Local State               правим до запуска (§6.4)
    Last Version              пишет движок; читаем для проверки отката (§5.10)
    apostate\identity         пишет движок; источником правды не считается
    lockfile                  занят, пока браузер работает
  ext\<chrome_id>\            распакованные копии расширений (05-extensions §4.1)
  downloads\                  папка загрузок по умолчанию, ProfilePaths::downloads (§6.4)
```

Вывод браузера пишется не сюда, а в журнал профиля `logs\profiles\<profile_id>\engine.log` в каталоге логов приложения (§10.4, 01-architecture §12.1).

У зашифрованного профиля тот же каталог лежит внутри рабочей копии (09 §4.2): `profiles\<dir_name>\work\browser\` и `work\ext\`, рядом `work\tmp\`, `work\downloads\` и журнал `work\logs\engine.log`. `work\` — папка на диске (09 §7) или точка монтирования тома WinFsp (09 §8; если корень профилей не на NTFS или в облачной папке, том монтируется в `<local root>\mnt\<profile_id>\`, 09 §8.3); адаптер получает её как `ProfilePaths::root` и разницы не видит, кроме предела кэша в режиме «в памяти» (§6.3). Расшифровывает и создаёт копию `hp-core` до вызова адаптера, запечатывает после выхода браузера (09 §7.2, §7.3). Какие папки `browser\` в архив не попадают, задаёт `seal_excludes` (§3.2, 09 §6.1).

Сид всегда передаётся флагом `--fingerprint`, поэтому файл `apostate\identity` (в том числе в клоне профиля) на машину не влияет. Метаданные профиля живут в нашей базе, не в user-data-dir.

### 6.3 Флаги запуска

Порядок аргументов не важен. Значения с пробелами и кавычками экранирует `hp-platform` по правилам `CommandLineToArgvW`. Общая длина командной строки проверяется: больше 30 000 символов — ошибка «Слишком много расширений для командной строки» (лимит Windows 32 767).

| Флаг | Когда | Значение и источник |
|---|---|---|
| `--user-data-dir=<ProfilePaths::user_data_dir>` | всегда | `profiles\<dir_name>\browser`, у зашифрованного `…\work\browser` (§6.2) |
| `--fingerprint=<seed>` | всегда | Сид из базы: 32 символа `[0-9a-f]`, создаётся из `OsRng` при создании профиля. Проверка: 1–512 печатных ASCII без пробелов, не одно из `host`, `off`, `false`, `0`, `disable`, `disabled` без учёта регистра |
| `--fingerprint-platform=<windows, macos или linux>` | всегда | ОС персоны из идентичности, явно, даже если совпадает с умолчанием движка |
| `--fingerprint-locale=<l1,l2,…>` | всегда | `LaunchGeo.languages` через запятую; задаёт и `navigator.languages`, и `Accept-Language` |
| `--fingerprint-timezone=<IANA>` | всегда | `LaunchGeo.timezone`. Без флага за прокси осталась бы зона хоста |
| `--fingerprint-webrtc-ip=<IP>` | всегда | IP выхода: IPv4, если есть, иначе IPv6 |
| `--fingerprint-webrtc-udp=block` | маршрут без UDP | Иначе флаг не передаётся: при одном SOCKS5-прокси UDP идёт через него |
| `--fingerprint-geolocation=<lat>,<lon>,<acc>` | всегда | Из `LaunchGeo`, десятичная точка, 6 знаков после неё, точность в метрах (§6.6) |
| `--fingerprint-screen-width=<w>`, `--fingerprint-screen-height=<h>` | если заданы в идентичности (по умолчанию заданы) | По умолчанию размер основного монитора в CSS px (гл. док §10, §9.3); другой размер из списка — расширенный уровень |
| `--fingerprint-hardware-concurrency=<n>` | если задано | Не больше логических ядер хоста |
| `--fingerprint-device-memory=<GiB>` | если задано | Не больше памяти хоста в целых ГиБ |
| `--fingerprint-anchor=<gpu-family-id>` | если задано | Расширенный уровень. Неизвестный id молча даёт значения хоста, поэтому после выбора обязателен предпросмотр |
| `--fingerprint-gpu-host` | GPU = компьютера: по умолчанию у персоны ОС хоста | Настоящий GPU компьютера, шум не нужен (гл. док §10; §6.10 п. 4). С `--fingerprint-anchor` не передаётся |
| `--fingerprint-gpu-vendor=<…>`, `--fingerprint-gpu-renderer=<…>` | если заданы | Экспертный уровень; движок отказывает со списком допустимых моделей |
| `--fingerprint-noise` | только если политика canvas = шум | Флаг присутствия: любое значение, даже `false`, включает шум. Поэтому `--fingerprint-noise=false` не передаётся никогда |
| `--proxy-server=socks5://127.0.0.1:<port>` | всегда | `NetworkBinding.socks5_port`. Ровно один прокси, без `direct://`, без `user:pass@`: мост SOCKS5 без пароля у обоих движков (гл. док §9), порты приложения закрывает `--aliasmode-closed-loopback-ports` |
| `--proxy-bypass-list=<-loopback>` | всегда | Запросы к loopback тоже идут в мост, а мост их отклоняет (04 §7) |
| `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1` | всегда, M0 | Запрещает локальный резолв имён. Если на спайке ломает загрузку страниц, флаг убирается: `socks5://` и так резолвит на стороне прокси |
| `--disable-features=EnableBoundSessionCredentials,DeviceBoundSessions` | всегда; второе не выключается, пока в профиле есть уже привязанные входы (`Device Bound Sessions`), у телефона к ним добавляются `EyeDropperAPI,WebHID` | Иначе сайт привязывает вход к ключу в TPM, и на другом компьютере профиль из аккаунта выходит |
| `--test-type` | всегда | Убирает полосу о флаге выше, странице не виден |
| `--disable-quic` | маршрут без UDP | Гл. док §9 |
| `--disk-cache-size=268435456` | `ProfileStorage::SealedMemory` | Предел HTTP-кэша 256 МиБ: в режиме «в памяти» кэш живёт в памяти тома, а без предела Chromium считал бы его от свободного места тома (09 §8.5) |
| `--aliasmode-closed-loopback-ports=<p1,p2,…>` | всегда | §6.11 |
| `--aliasmode-window-label=<имя> — ` | всегда | Имя профиля без управляющих символов и кавычек, не длиннее 64 символов, плюс « — ». Страница метку не видит |
| `--window-size=<w>,<h>`, `--window-position=<x>,<y>` | всегда | §9 |
| `--restore-last-session` | `StartupPlan::RestoreLast` | §6.4 |
| `<url> …` (позиционные) | `StartupPlan::Urls` | Только `http` и `https`, не больше 20 |
| `--load-extension=<dir1>,<dir2>,…` | есть расширения | Каталоги `ext\<chrome_id>` (05-extensions §4.1, §9.2): имена без запятых |
| `--remote-debugging-pipe` | управляемый режим | Канал CDP на CRT fd 3 и 4 (§10.1). M0: если не работает, `--remote-debugging-io-pipes=<in>,<out>` с наследуемыми HANDLE |
| `--headless=new` | управляемый headless | UA остаётся `Chrome` |
| `--no-first-run`, `--no-default-browser-check` | всегда | |

Не передаются никогда:

| Флаг | Почему |
|---|---|
| `--enable-automation` | Выдаёт автоматизацию |
| `--remote-debugging-port` | Гл. док §12: без открытого порта; внешний CDP отдаётся через наш прокси поверх pipe |
| `--user-agent` | Ломает согласованность UA и UA-CH (07 R5) |
| `--lang` | На персону не действует (02 §6.1) |
| `--force-webrtc-ip-handling-policy` | Его влияние на персону AliasMode не изучено; политика пишется в Preferences (§6.5) |
| `--force-device-scale-factor`, `--disable-component-update`, `--use-angle`, `--disable-gpu` | Влияют на персону по документации движка; в v1 не используем |
| `--apostate-profile` | Схема не изучена (00 G3); в v1 не используем |
| `--fingerprint-media-catalogue=2` | Передаётся только профилям, созданным с ним. **Решение исполнителя спецификации:** в v1 не используем, меньше неизвестных; поле в модели есть, при импорте сохраняется |
| `--aliasmode-keep-alive` | В v1 нет сценария, которому он нужен |
| `--disable-extensions-except` | Не нужен небрендированному Chromium (06 A1; 00 C17) |
| `--disk-cache-dir` | Унёс бы HTTP-кэш из `user-data-dir`: у зашифрованного профиля мимо рабочей копии и мимо `seal_excludes`, открытым на диске (09 §6) |

Окружение. У зашифрованного профиля `TMP` и `TEMP` указывают на `ProfilePaths::tmp` (`work\tmp\`): иначе загрузки в процессе, перетаскивание и печать оставили бы открытые файлы в `%TEMP%` (09 §6.5). Аварийные дампы Chromium пишет в `browser\Crashpad\`, внутри рабочей копии; в архив они не попадают (09 §6.1).

### 6.4 Preferences и Local State

Файлы правятся только при остановленном браузере, атомарно (временный файл в том же каталоге и замена). Если файла нет (первый запуск), создаются `Default\` и минимальный JSON с нашими ключами. Остальные ключи сохраняются как есть.

`Default\Preferences`:

| Ключ | Значение | Зачем |
|---|---|---|
| `webrtc.ip_handling_policy` | маршрут с UDP: `default_public_interface_only`; без UDP: `disable_non_proxied_udp` | §6.5 |
| `safebrowsing.enhanced` | `false` | При включённой Enhanced Safe Browsing Chromium молча игнорирует `--load-extension` (06 A1) |
| `intl.accept_languages` | Тот же список, что в `--fingerprint-locale` | **Решение исполнителя спецификации:** что главнее, флаг или преф, не проверено (M0); одинаковое значение в обоих местах снимает вопрос |
| `browser.window_placement` | удаляется | Иначе Chromium восстановит прошлое окно вместо `--window-size` (§9) |
| `profile.exit_type` | `"Normal"` | Без него после принудительной остановки Chromium показывает «Chromium was not shut down properly» |
| `profile.exited_cleanly` | `true` | То же |
| `download.default_directory`, `savefile.default_directory` | `ProfilePaths::downloads` у любого профиля: `profiles\<dir_name>\downloads\`, у зашифрованного `work\downloads\`. Пишется при каждом запуске, поэтому значение, оставшееся после снятия шифрования (09 §10.4), тоже заменяется. Папку создаёт `FileOp::EnsureDir` до запуска | Загрузки всех профилей лежат в известной папке, и `download_list` их видит (06-mcp-automation §8.5). У зашифрованного загрузки и «Сохранить как» по умолчанию остаются в рабочей копии и попадают в архив, а не в «Загрузки» пользователя открытыми (09 §6.5). Сохранить файл в другое место пользователь может, это его решение |

`Local State`:

| Ключ | Значение | Зачем |
|---|---|---|
| `background_mode.enabled` | `false` | Иначе расширение с правом `background` держит браузер живым после закрытия окон, и мягкая остановка не сработает |

`os_crypt.encrypted_key` в `Local State` (ключ, которым Chromium шифрует cookies и сохранённые пароли, защищён DPAPI) адаптер не трогает: `PatchJson` меняет только свои ключи. Этот ключ вписывает `hp-platform::dpapi` до записи файлов адаптером: при импорте (08 §4.5) и при открытии зашифрованного профиля, если DPAPI текущего пользователя его не снимает (другой компьютер или пользователь); у зашифрованного профиля 32 байта ключа лежат в архиве записью `.hiddenpool/os_crypt_key` (09 §4.5, §7.2 шаг 5).

Защищённые (tracked) ключи не трогаем: `session.restore_on_startup`, `session.startup_urls`, `homepage`, `extensions.settings`, `default_search_provider*`, а также `Secure Preferences` и `protection.macs`. Правка без пересчёта MAC может привести к сбросу настроек. Поэтому старт с прошлой сессии задаётся флагом `--restore-last-session`, а стартовые страницы — аргументами. **Решение исполнителя спецификации:** флаги не трогают защищённые ключи. M0: проверить, что наши ключи не защищены и переживают запуск.

Если `Preferences` не разбирается как JSON, он переименовывается в `Preferences.hp-broken-<время>`, пишется новый минимальный файл, пользователь видит «Настройки браузера профиля были повреждены и сброшены. Копия сохранена рядом» (`CorruptPolicy::BackupAndReset`).

### 6.5 Сеть: UDP, QUIC, WebRTC (снимает C5)

Главный документ (§9) решает так: если маршрут умеет UDP, через него идут WebRTC обоих движков и QUIC у AliasMode (у Camoucat HTTP/3 выключен всегда, §7.6); если не умеет, «WebRTC только через прокси» и QUIC выключен. Для AliasMode это значит:

| | Маршрут с UDP | Маршрут без UDP (HTTP, SOCKS4, Tor, SOCKS5 без UDP) |
|---|---|---|
| QUIC | Включён (патчи движка гонят его через SOCKS5 UDP ASSOCIATE) | `--disable-quic` |
| UDP WebRTC | Через прокси (умолчание движка при одном SOCKS5) | `--fingerprint-webrtc-udp=block` |
| IP в кандидатах | `--fingerprint-webrtc-ip=<IP выхода>` | `--fingerprint-webrtc-ip=<IP выхода>` |
| `webrtc.ip_handling_policy` | `default_public_interface_only` | `disable_non_proxied_udp` |

Флаг `--force-webrtc-ip-handling-policy` не передаётся: стоковый полный Chromium его игнорирует (07 §5.1), а влияние на персону AliasMode не изучено. Преф пишется явно в обоих случаях, чтобы пользователь не мог ослабить его в настройках браузера. **Решение исполнителя спецификации:** `default_public_interface_only` для маршрута с UDP ограничивает перечисление локальных интерфейсов. M0: проверить через STUN-страницу, что srflx равен IP выхода, LAN-адресов нет, а при `default_public_interface_only` проксированный UDP продолжает работать. Если ломается, ставится `default`.

Признак «маршрут несёт UDP» приходит из проверки маршрута (03): засчитывается только реальный ответ STUN через relay.

### 6.6 Геолокация (снимает C6)

`--fingerprint-geolocation` передаётся всегда. Без него Chromium на Windows может взять настоящее положение у службы геолокации ОС (07 §4.1). Значение даёт гео-слой (04): координаты идентичности. При создании и подгонке это точка выхода со сдвигом в пределах радиуса и правдоподобная точность; меняет их только гео-гейт с согласия пользователя, при каждом запуске молча они не пересчитываются (гл. док §10). Разрешение на геолокацию по умолчанию «спрашивать», как у стокового браузера; флаг действует после выдачи разрешения. Если выход определить не удалось, гео-гейт уже запретил запуск (гл. док §10), до адаптера дело не доходит.

Проверка значений: широта от −90 до 90, долгота от −180 до 180, точность от 1 до 100 000 м. M0: с включённой службой геолокации Windows страница получает координаты из флага, и системный запрос доступа к местоположению не появляется.

### 6.7 `--fingerprint-explain`: предпросмотр и разница при обновлении

Команда:

```
chrome.exe --user-data-dir=<временный пустой каталог> --fingerprint=<seed> --fingerprint-platform=<os>
  [--fingerprint-screen-width/height] [--fingerprint-hardware-concurrency] [--fingerprint-device-memory]
  [--fingerprint-anchor] [--fingerprint-gpu-host] [--fingerprint-gpu-vendor/renderer] [--fingerprint-noise]
  --fingerprint-locale=<…> --fingerprint-timezone=<…>
  --proxy-server=socks5://127.0.0.1:<закрытый порт> --no-first-run --fingerprint-explain
```

- Временный каталог, а не каталог профиля. **Решение исполнителя спецификации:** если браузер профиля запущен, повторный запуск Chromium с тем же каталогом может передать командную строку работающему экземпляру (process singleton). Каталог удаляется после выполнения. У зашифрованного профиля этот каталог — `profiles\<dir_name>\work.selfcheck-<8 hex>\` с правами рабочей копии (в режиме «в памяти» — пустой том `memfs`), а не `%TEMP%`: AliasMode кладёт туда файл сида (09 §6.4, 04-fingerprints §3.6).
- Прокси на закрытый порт (выделяет `hp-platform`: порт открыт и сразу закрыт) — на случай, если движок попробует выйти в сеть до выхода.
- Таймаут 30 с, stdout не больше 1 МиБ. Процесс — короткий инструмент в общем Job «tools» (01-architecture §3.1, §3.3). Ожидается код 0. Код 1 и строка `apostate:` — отказ флагов, он показывается у поля так же, как при запуске (§6.9). Правило задаёт 04-fingerprints (§6.3, §6.4), здесь только итог: перед первым запуском профиля предпросмотр обязателен, таймаут 30 с или отказ блокируют этот запуск с понятной ошибкой и кнопкой «Повторить» («AliasMode не ответил на запрос отпечатка за 30 с»); следующие запуски берут сохранённый снимок и explain не ждут.
- Формат вывода не описан ни в исследовании, ни в документации (00 G3). Разбор устойчивый: если stdout — JSON, берём структуру; иначе строки вида `ключ: значение` или `ключ = значение`; строку `catalogue` ищем в любом случае. Сырой текст хранится всегда. M0: снять вывод на трёх персонах, закрепить разбор золотыми тестами.
- В профиле хранятся `explain_raw` (сжатый), `catalogue_digest`, `explained_with_version`. Кэш по ключу SHA-256 от версии и полного списка флагов. У зашифрованного профиля всё это лежит в зашифрованном блоке настроек или только в памяти (09 §5.5).
- `EnginePreview { fields: Vec<(String, String)>, limitations: Vec<String>, catalogue: Option<String>, raw: String }`. Как показывать поля, решает 04-fingerprints; движок даёт разобранные пары и список `limitations`.
- Когда запускается: при создании профиля (с задержкой 500 мс после последней правки флагов), перед первым запуском профиля, если снимка ещё нет, по кнопке «Показать отпечаток», при обновлении версии, после установки (пробный запуск, §5.12). Остальные запуски explain не вызывают: план строится из сохранённых флагов, снимок нужен только для показа и сравнения.
- Разница (`diff_preview`): сравнить `catalogue`, затем поля после нормализации (убрать строки с путями и временем; точный список — по итогам M0). Итог `PreviewDiff { same: bool, changed: Vec<(key, old, new)> }`.

### 6.8 Проверки перед запуском

| Проверка | Серьёзность | Текст у поля |
|---|---|---|
| Персона ОС со статусом `Hidden` (macOS или Linux на Windows-хосте, §5.3). В интерфейсе её не выбрать; бывает у запроса MCP, экспертного ввода и импорта | Error | «На Windows AliasMode {версия} работает только с Windows-отпечатком: macOS-отпечаток не запускается, а Linux-отпечаток антифрод-скрипты отмечают как аномалию. Выберите Windows» |
| Ядер больше, чем у хоста | Error | «В отпечатке {16} ядер, а у компьютера {8}. AliasMode не даёт заявить больше: сайты это измеряют» |
| Памяти больше, чем у хоста | Error | Аналогично |
| Экран меньше окна | Error | §9.2 |
| Значения вне диапазонов движка (экран 1–65 535, ядра и память 1–4096) | Error | «Допустимо от … до …» |
| `--fingerprint-anchor` не по шаблону `^[a-z0-9-]{1,128}$` | Error | «Неверный идентификатор семейства GPU» |
| `--fingerprint-anchor` задан | Warning | «Неизвестный идентификатор движок молча заменит на GPU компьютера. Проверьте предпросмотр» |
| Неизвестная IANA-зона | Error | Движок молча оставил бы зону хоста |
| Тег языка не BCP 47 | Error | |
| IP для WebRTC частный, loopback или link-local | Error | Ошибка гео-слоя, в норме не случается |
| Путь расширения с запятой | Error | Ошибка подготовки расширений, в норме не случается |
| Командная строка длиннее 30 000 символов | Error | |
| Версия `revoked` | Error | §5.10 |
| Версия `deprecated` | Warning | §5.10 |

### 6.9 Отказы и разбор вывода

- Отказ на недопустимое значение: строка `apostate: <причина>` в stderr и код выхода 1. Маркер ищется по шаблону `(?:^|\]\s)apostate: (?P<reason>.+)$` (строка может идти после префикса лога Chromium), берётся первое совпадение.
- Часть неверных значений движок не отклоняет, а пишет в лог и игнорирует: неизвестная платформа, неизвестная зона, неизвестный `--fingerprint-anchor` (везде значения хоста), `--fingerprint-webrtc-udp` кроме `direct` и `block` (считается `block`). Поэтому всё это проверяется до запуска (§6.8).
- Причина из движка показывается как есть в «Подробностях» (моноширинным), заголовок наш (§11). Если в причине упомянут флаг, поле подсвечивается по таблице «флаг → поле».
- Автоматического перезапуска после отказа нет.

### 6.10 Известные проблемы и обходы

| # | Проблема | Что делаем |
|---|---|---|
| 1 | Расширение не получает `runtime.onStartup` (aliasmode-chromium#8) | Обхода на уровне движка нет. У затронутых расширений пометка в библиотеке (гл. док §18, 05-extensions), в группе расширений у профилей AliasMode пометка «Известная проблема AliasMode: расширения не получают событие запуска браузера. Кошельки и менеджеры паролей могут потребовать открыть их вручную». M0: проверить MetaMask и Bitwarden |
| 2 | macOS-персона на Windows-хосте не стартует (профиль детям не влезает в 32 767 символов; исправление 0180 не выпущено) | `Hidden` через `known_issues` (гл. док §10). Когда выйдет версия с исправлением, её запись в индексе будет без этого id, приложение обновлять не нужно |
| 3 | Персона не может заявить больше ядер и памяти, чем у хоста | Проверка §6.8 |
| 4 | По умолчанию GPU берётся из каталога семейств, а пиксели рисует GPU хоста | Решено в главном документе §10: для персоны ОС компьютера всегда передаётся `--fingerprint-gpu-host` (настоящий GPU, шум не нужен). Семейство из каталога (`--fingerprint-anchor`) — только расширенный уровень, тогда шум включён (04-fingerprints §6.2). M0 на GPU NVIDIA, Intel и AMD (§13 п. 30) |
| 5 | Обновление каталога «перерисовывает» машину у существующих сидов | Версия закреплена за профилем; разница через предпросмотр (§6.7) |
| 6 | Неизвестный `--fingerprint-anchor` даёт значения хоста | Проверка формата и обязательный предпросмотр |
| 7 | Флаг `--fingerprint-noise` включается при любом значении | Передаётся только когда нужен, без значения |
| 8 | Собранный профиль уходит детям в argv и виден локальным процессам | Пояснение в справке; для веб-детекта не сигнал |
| 9 | Widevine на Windows не проверен, Spotify отвечает 403 (aliasmode#229) | Подсказка в панели профиля: «Сайты с защищённым видео (Netflix, Spotify) могут не работать» |
| 10 | iphey ставит «Unreliable» собранной персоне из-за шрифтов (замер Apostate 0.4.3) | Проверить на стенде детекта, в продукте ничего |
| 11 | Linux-персону AliasMode Fingerprint Pro отмечает как аномалию | `Hidden` через `linux_persona_fpjs_anomaly` (гл. док §10), как п. 2 |

### 6.11 Закрытые loopback-порты

`--aliasmode-closed-loopback-ports` получает через запятую: порт SOCKS5 этого профиля, порт MCP по HTTP (если включён), порт внешнего CDP-прокси (если включён), порты SOCKS5 всех воркеров и сайдкаров, работающих в момент запуска (список даёт `hp-net-client`). Порты, открытые после запуска браузера, в список не попадут, но страница их всё равно не достанет: loopback-запросы уходят в мост, а мост отклоняет назначения на loopback (гл. док §9). Флаг закрывает различие по таймингам. M0: принимает ли флаг диапазоны вида `a-b`; если да, приложение резервирует диапазон портов и передаёт его целиком.

AliasMode для macOS этот флаг не понимает. Запросы страницы к loopback и там уходят в мост, а мост их отклоняет: до программ на компьютере они не доходят. Различие по таймингам на Mac остаётся.

Самопроверка по странице на loopback (07 §8) при таком флаге не сработает; как устроить самопроверку, решает 04-fingerprints (00 C7).

---

## 7. Адаптер Camoucat

### 7.1 Версии и имена ассетов

- Закреплённая версия: `v159.0-beta.43` (Firefox 159.0, 2026-11-22), последний релиз без флага prerelease, ассеты `camoufox-*`, interface 1.
- Запасная: сборка не старше beta.42 (гл. док §4, §8), сейчас `v159.0-beta.42` (Firefox 159.0), только Windows (§5.1). Сборки старше не берём: в beta.41 нет исправления фокуса из #997, окно, запущенное без Playwright, никогда не теряет фокус (#1037), а обычный режим запускается именно так.
- Канал `testing`: `v159.0-beta.45` и новее, ассеты уже `camoucat-*`, исполняемый файл `camoucat.exe`.
- Шаблон имени ассета для сборщика индекса: `^(camoufox|camoucat)-(?P<ver>\d+(?:\.\d+)*)-(?P<build>[a-z]+\.\d+)-(?P<os>lin|mac|win)\.(?P<arch>x86_64|arm64|i686)\.zip$`. В v1 берётся только `win.x86_64`. Имя исполняемого файла (`camoufox.exe` или `camoucat.exe`) сборщик берёт из архива; приложение доверяет полю `executable` индекса.
- `interface` из `manifest.json` релиза: приложение поддерживает диапазон `[1, 1]`. Запись с другим значением скрыта: «Для этой версии Camoucat нужна новая версия HiddenPool».

### 7.2 Каталог профиля

```
profiles\<dir_name>\         profile.dir_name, по умолчанию = id профиля (08 §2.4)
  browser\                  -profile
    prefs.js                пишет браузер; мы удаляем из него управляемые ключи (п.3 ниже)
    user.js                 наш, перезаписывается при каждом запуске (§7.6)
    extensions\<gecko_id>.xpi   расширения (05-extensions)
    compatibility.ini       читаем для проверки отката (§5.10)
    xulstore.json           геометрия окон; правим по политике окна (§9)
    parent.lock             занят, пока браузер работает
  downloads\                папка загрузок по умолчанию, ProfilePaths::downloads (§7.6)
```

Вывод браузера — в журнале профиля из 01-architecture §12.1 (§10.4).

У зашифрованного профиля каталог лежит в рабочей копии `work\browser\` на диске или на томе WinFsp, как у AliasMode (§6.2, 09 §4.2). Каталог задан `-profile` вне каталога профилей Firefox по умолчанию, поэтому кэши Firefox тоже лежат внутри `browser\` (09 §6.2) и в архив не попадают (`seal_excludes`).

Перед каждым запуском (`FileOp` по порядку):
1. `EnsureDir browser\`, `EnsureDir browser\extensions\`, `EnsureDir downloads\`; у зашифрованного профиля ещё `EnsureDir tmp\crash\` (§7.9).
2. Проверка отката по `compatibility.ini` (§5.10).
3. `EditPrefsJs`: удалить из `prefs.js` все ключи, которые идут через `CAMOU_PREFS` (иначе значение пользователя из `prefs.js` перекроет наше по умолчанию), в управляемом режиме ещё `browser.startup.page`, и ключи из списка `RETIRED_USERJS_KEYS` (ключи, которые прежние версии приложения писали в `user.js`, а нынешняя не пишет). Всегда удаляется `browser.cache.disk.parent_directory`: с ним кэш ушёл бы из каталога профиля, у зашифрованного — мимо рабочей копии и открытым на диск. Ключи загрузок здесь не трогаются: `user.js` пишет их при каждом запуске (§7.6), и значение, оставшееся после снятия шифрования (09 §10.4), заменяется.
4. `WriteAtomic user.js`.
5. `EditXulStore` при политике окна «по отпечатку» или «свой размер» (§9.4).
6. Операции расширений от `hp-extensions` (копирование XPI, удаление лишних).

Правка `prefs.js`: файл читается построчно, строка `user_pref("<ключ>", …);` с ключом из списка удаляется, остальные строки (в том числе неразобранные) сохраняются как есть. Запись атомарная.

### 7.3 Выпуск идентичности: `CAMOU_CONFIG`

`camoucat::emit` переводит идентичность в плоский JSON-объект с ключами `properties.json`. Какие значения выбирать, решает 04-fingerprints; здесь — какие ключи пишем.

| Группа | Ключи | Замечание |
|---|---|---|
| Navigator | `navigator.userAgent`, `navigator.appVersion`, `navigator.oscpu`, `navigator.platform`, `navigator.language`, `navigator.hardwareConcurrency`, `navigator.maxTouchPoints` | Строки UA вычисляются из ОС идентичности и `browser_version` установки (07 R1); при обновлении версии меняются сами |
| Заголовки | `headers.User-Agent`, `headers.Accept-Language` | `headers.Accept-Encoding` не пишем: сток сам шлёт `br, zstd` |
| Экран | `screen.width`, `screen.height`, `screen.availWidth`, `screen.availHeight`, `screen.availTop`, `screen.availLeft`, `screen.colorDepth`, `screen.pixelDepth` | |
| Окно | `window.outerWidth`, `window.outerHeight`, `window.screenX`, `window.screenY`, `window.devicePixelRatio` | `inner*` не пишем (03 §3.2). Значения согласованы с политикой окна (§9) |
| WebGL | `webGl:vendor`, `webGl:renderer`, `webGl:supportedExtensions`, `webGl2:supportedExtensions`, `webGl:parameters`, `webGl2:parameters`, `webGl:shaderPrecisionFormats`, `webGl2:shaderPrecisionFormats` | Одна запись устройства (07 R8) |
| CPU | `cpu:arch`, `cpu:manufacturer` | |
| Audio | `AudioContext:sampleRate`, `AudioContext:outputLatency`, `AudioContext:maxChannelCount` | |
| Шрифты | `fonts` | |
| Голоса | `voices`, `voices:blockIfNotDefined` = `true` | Без блокировки утекают голоса хоста |
| Медиаустройства | `mediaDevices:enabled`, `mediaDevices:micros`, `mediaDevices:webcams`, `mediaDevices:speakers`, `mediaDevices:*Labels`, `mediaDevices:*Groups` | |
| Гео и время | `geolocation:latitude`, `geolocation:longitude`, `geolocation:accuracy`, `timezone`, `locale:language`, `locale:region`, `locale:script`, `locale:all` | Из `LaunchGeo` |
| WebRTC и сеть | `webrtc:ipv4`, `webrtc:ipv6`, `network:ipv4Only` | `network:ipv4Only = !NetworkBinding.ipv6` |
| Ввод | `input:windowsKeyboard` | Только Windows-идентичность на чужом хосте |

Не пишем никогда: `addons` (временные аддоны теряют данные, гл. док §11; вшитый uBlock Origin поэтому не ставится), `allowAddonNewtab`, `certificatePaths`, `certificates`, `allowMainWorld`, `disableWorldIsolation`, `forceScopeAccess`, `instantAnimations`, `showcursor`, `debug`, `navigator.doNotTrack`, `navigator.globalPrivacyControl` (идут префами). В экспертном уровне ключи автоматизации и отладки тоже запрещены с пояснением «Этот ключ выдаёт автоматизацию». **Решение исполнителя спецификации:** экспертный JSON не должен включать то, что делает профиль заметным.

Сериализация: `serde_json` без пробелов, UTF-8. Ключи в порядке сортировки (детерминизм для золотых тестов).

### 7.4 Нарезка переменных окружения (`camou_env.rs`)

- `CAMOU_CONFIG_1`, `CAMOU_CONFIG_2`, … до N; браузер читает их по порядку до первой отсутствующей и склеивает.
- Длина куска на Windows — 2047, как у эталонных лаунчеров (на других ОС 32 767). Длина считается в единицах UTF-16, разрез только по границе символа: браузер переводит каждый кусок из UTF-16 отдельно, и разрезанная суррогатная пара сломала бы JSON. **Решение исполнителя спецификации:** счёт в UTF-16 и разрез по символам — самый осторожный вариант при неизвестном пути запуска.
- `CAMOU_PREFS_1..N` — по тем же правилам, но JSON только в ASCII: всё за пределами ASCII экранируется `\uXXXX` (autoconfig на Windows читает окружение в кодовой странице ANSI). Значения только строки, целые и логические: float `camoufox.cfg` не поддерживает, такие префы (например, `layout.css.devPixelsPerPx`) передаются строкой.
- Из унаследованного окружения удаляются все переменные с префиксами `CAMOU`, `CAMOUFOX_`, `CAMOUCAT_`, `MOZ_`, `PW_PIPE_`, а также `FONTCONFIG_FILE`, `SNAP_NAME`, `SNAP_INSTANCE_NAME` и `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY` в любом регистре. **Решение исполнителя спецификации:** лишний `CAMOU_CONFIG_7` из окружения приложения приклеился бы к нашим шести кускам и сломал JSON. Наши `MOZ_*` (§7.9) ставятся после чистки.

### 7.5 `CAMOU_PREFS`: префы идентичности

Через `CAMOU_PREFS` (ветка по умолчанию, в `prefs.js` не сохраняется) идут префы, которые зависят от идентичности и могут меняться от запуска к запуску. Список повторяет лаунчер camoucore (03 §3.4); значения выводит 04-fingerprints.

| Преф | Когда |
|---|---|
| `intl.locale.requested` | всегда |
| `browser.search.region` | есть `locale:region` |
| `ui.useOverlayScrollbars` | всегда |
| `widget.non-native-theme.scrollbar.style` | Windows-идентичность на хосте другой ОС |
| `mousewheel.system_scroll_override.enabled` | всегда |
| `javascript.options.use_ucrt_math` и набор префов поведения Windows | Windows-идентичность на хосте другой ОС |
| `gfx.font_rendering.fallback.async` | Linux-идентичность |
| `dom.quotaManager.temporaryStorage.fixedLimit` | всегда |
| `privacy.donottrackheader.enabled`, `privacy.globalprivacycontrol.enabled` | всегда |
| `privacy.baselineFingerprintingProtection.overrides` | политика canvas = шум |
| `webgl.enable-webgl2`, `webgl.force-enabled` | WebGL не заблокирован |
| `general.cpu_identity` | всегда |
| `media.libvpx.realtime_only` | ARM-идентичность |
| `layout.css.devPixelsPerPx` | задан `window.devicePixelRatio` |
| `dom.webgpu.enabled`, `gfx.blacklist.webgpu` | всегда |

`permissions.default.geo = 1` (так делает лаунчер camoucore) не ставим: разрешение на геолокацию остаётся «спрашивать», как у стокового браузера. **Решение исполнителя спецификации:** авто-разрешение нетипично (07 §4.1).

Если преф не применился, `camoufox.cfg` закрывает браузер со строкой `CAMOU_PREFS could not be applied` (§7.12).

### 7.6 `user.js`

Перезаписывается целиком при каждом запуске. Каждый управляемый ключ пишется всегда, в обоих состояниях: значение из `user.js` сохраняется браузером в `prefs.js`, и если в следующий раз строку не написать, старое значение останется.

```js
// HiddenPool: файл перезаписывается при каждом запуске профиля. Правки вручную пропадут.
// Сеть: только локальный SOCKS5 воркера профиля
user_pref("network.proxy.type", 1);
user_pref("network.proxy.socks", "127.0.0.1");
user_pref("network.proxy.socks_port", <port>);
user_pref("network.proxy.socks_version", 5);
user_pref("network.proxy.socks5_remote_dns", true);
user_pref("network.proxy.socks_remote_dns", true);
user_pref("network.proxy.no_proxies_on", "");
user_pref("network.proxy.allow_hijacking_localhost", true);
user_pref("network.proxy.failover_direct", false);
user_pref("network.proxy.allow_bypass", false);
user_pref("network.trr.mode", 5);
user_pref("network.dns.disablePrefetch", true);
user_pref("network.http.http3.enable", false);
// WebRTC: true, если маршрут без UDP
user_pref("media.peerconnection.ice.proxy_only", <!udp>);
// Расширения из extensions\<gecko_id>.xpi
user_pref("xpinstall.signatures.required", false);
user_pref("extensions.startupScanScopes", 1);
user_pref("extensions.enabledScopes", 5);
user_pref("extensions.autoDisableScopes", 0);
user_pref("extensions.update.enabled", false);
// Без диалогов, которые мешают мягкой остановке и запуску
user_pref("browser.tabs.warnOnClose", false);
user_pref("browser.warnOnQuit", false);
user_pref("browser.warnOnQuitShortcut", false);
user_pref("browser.sessionstore.warnOnQuit", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("toolkit.startup.max_resumed_crashes", -1);
// Кэш как у стокового Firefox; в режиме «в памяти» с пределом 256 МиБ (09 §8.5)
user_pref("browser.cache.memory.enable", true);
user_pref("browser.cache.disk_cache_ssl", true);
user_pref("browser.cache.disk.smart_size.enabled", <true | false в режиме «в памяти»>);
user_pref("browser.cache.disk.capacity", <256000 | 262144 в режиме «в памяти»>);
user_pref("browser.sessionhistory.max_total_viewers", -1);
// Списки переходов Windows: false у зашифрованного профиля (09 §6.5)
user_pref("browser.taskbar.lists.enabled", <true | false>);
// Загрузки: у любого профиля в ProfilePaths::downloads, у зашифрованного это рабочая копия (09 §6.5)
user_pref("browser.download.folderList", 2);
user_pref("browser.download.dir", "<ProfilePaths::downloads>");
// Старт: только в обычном режиме (в управляемом строки нет, §7.2 п.3)
user_pref("browser.startup.page", <1 | 3>);
```

Пояснения:
- `network.proxy.failover_direct=false`: иначе служебные запросы браузера уходят напрямую, если туннель лежит. `network.proxy.allow_bypass=false`: **решение исполнителя спецификации**, более строгий вариант (03 §3.9 советует оценить). M0: при выключенном воркере браузер не делает ни одного соединения мимо порта.
- `network.http.http3.enable=false` всегда: HTTP/3 через SOCKS5 не умеет ни одна вышедшая сборка (03 §3.9). Даже на маршруте с UDP QUIC у Camoucat недоступен; это видно в матрице (§4.2).
- `media.peerconnection.ice.proxy_only`: на маршруте без UDP WebRTC работает только через TURN по TCP. На маршруте с UDP пишется `false` (значение Firefox по умолчанию), а прочие WebRTC-префы задаёт `camoufox.cfg`.
- `extensions.enabledScopes`, `autoDisableScopes`, `update.enabled` уже стоят в `camoufox.cfg` как значения по умолчанию; повтор в `user.js` защищает от правки через about:config.
- `toolkit.startup.max_resumed_crashes=-1`: после нескольких сбоев подряд Firefox иначе предложит безопасный режим модальным окном, и запуск зависнет.
- Кэш: `camoufox.cfg` его выключает, лаунчер включает для постоянных профилей. **Решение исполнителя спецификации:** профиль без кэша нетипичен и медленный. M0: проверить, что значения перекрывают `camoufox.cfg`. `256000` — значение Firefox по умолчанию; при включённом smart size оно не действует. В режиме «в памяти» smart size выключен, а предел 256 МиБ задан явно: кэш живёт в памяти тома, а smart size считал бы его от свободного места тома (09 §8.5). У зашифрованного профиля кэш при запечатывании не сохраняется (09 §6.2); хранить его между запусками главный документ не стал (§13.1).
- Загрузки: `browser.download.folderList = 2` и `browser.download.dir` пишутся у любого профиля, путь — `ProfilePaths::downloads` (`profiles\<dir_name>\downloads\`, у зашифрованного `work\downloads\`). Так `download_list` видит загрузки всех профилей (06-mcp-automation §8.5), а у зашифрованного они остаются в рабочей копии и уходят в архив (09 §6.5). Папку, которую пользователь выбрал в настройках Firefox, следующий запуск возвращает на `downloads\`; сохранить файл в другое место пользователь может, это его решение. Путь пишется JS-строкой, `\` экранируется. `browser.taskbar.lists.enabled` у незашифрованного профиля пишется `true` (значение Firefox).
- `browser.startup.page`: `3` для `StartupPlan::RestoreLast`, иначе `1`. Стартовые страницы `StartupPlan::Urls` передаются аргументами.
- Ключ `network.proxy.socks_remote_dns` относится к SOCKS4, но безвреден; пишется на случай старой базы Firefox (04 §4).

### 7.7 Проверка по `properties.json`

- При установке (`inspect_install`) файл `properties.json` сборки разбирается в `CamouSchema`: ключ, тип (`str`, `uint`, `int`, `double`, `bool`, `array`, `dict`), признак `removed`. Точный формат файла фиксируется на M0 по сборке beta.43; копия файла с уведомлением MPL лежит в `tests/fixtures/camoucat-159.0-beta.43/` для золотого теста.
- Совместимость при установке: все ключи, которые может выпустить `emit`, есть в схеме (допустимы `removed`). Если в сборке нет ключа, без которого идентичность теряет смысл (`timezone`, `navigator.userAgent`, `locale:all`, `webrtc:ipv4`, `fonts`, `webGl:vendor`), установка завершается `IncompatibleBuild`: «Эта сборка Camoucat несовместима с вашей версией HiddenPool».
- Перед каждым запуском (`validate`):
  - неизвестный ключ — ошибка: в выпуске это ошибка HiddenPool («Сборка Camoucat {v} не принимает поле {ключ}. Обновите HiddenPool или выберите другую версию»), в экспертном JSON — ошибка у поля;
  - ключ `removed` — выпуск пропускает его с записью в лог, экспертный JSON показывает предупреждение «Поле {ключ} эта сборка больше не читает»;
  - типы: `uint` — целое ≥ 0, `int` — целое, `double` — конечное число, остальное по имени;
  - каждый элемент `voices` содержит `lang`, `name`, `voiceUri`, `isDefault`, `isLocalService`;
  - размер JSON не больше 1 МиБ.
- Строгость задаём сами: проверка эквивалентна `CAMOUCAT_STRICT_CONFIG=1` лаунчера, но эту переменную мы не используем, она для Python-лаунчера.

### 7.8 Режимы

| | Обычный | Управляемый |
|---|---|---|
| Juggler | Нет | `-juggler-pipe`, fd 3 (команды) и 4 (ответы) |
| Что видят страницы | Ближе всего к стоковому Firefox | Juggler в ветке по умолчанию ставит `focusmanager.testmode=true`, `fission.webContentIsolationStrategy=0` (межсайтовые iframe в процессе родителя), `fission.bfcacheInParent=false` (bfcache выключен), `browser.startup.page=0`, регистрирует frame actor-ы. Сайт может это различить |
| Восстановление вкладок | Да (`browser.startup.page=3`) | Нет |
| Падение приложения | Браузер работает дальше | Pipe закрывается, Juggler вызывает `Browser.close`, браузер закрывается |
| Остановка | «Выход» (`IDC_EXIT`) или `WM_CLOSE` окнам (01 §3.2) | так же |

Префы, которые ставит Juggler, мы в `user.js` не перекрываем: без них автоматизация может не работать.

### 7.9 Аргументы запуска и окружение

| Режим | Аргументы |
|---|---|
| Обычный | `-no-remote -profile <browser> -wait-for-browser [<url> …]` |
| Управляемый, с окном | `-no-remote -profile <browser> -wait-for-browser -juggler-pipe about:blank` |
| Управляемый, headless | `-no-remote -headless -profile <browser> -juggler-pipe -silent` |

- `-wait-for-browser` на Windows: без него PID принадлежит короткому процессу-запускателю, и выход браузера не отследить (03 §6.2). В headless он подразумевается.
- `-foreground` не передаём (на macOS перехватывает фокус).
- `-silent` только в headless: браузер переживает закрытие последнего окна. В управляемом режиме с окном закрытие окна завершает браузер.

Окружение (после чистки §7.4):

| Переменная | Значение | Когда |
|---|---|---|
| `CAMOU_CONFIG_1..N` | §7.3–7.4 | всегда |
| `CAMOU_PREFS_1..N` | §7.5 | всегда |
| `MOZ_NO_REMOTE` | `1` | всегда |
| `MOZ_DISABLE_SAFE_MODE_KEY` | `1` | всегда |
| `MOZ_REMOTE_SETTINGS_DISABLED`, `MOZ_REMOTE_SETTINGS_DEVTOOLS` | `1` | только управляемый режим (так CI Camoucat тестирует браузер под Playwright). M0: сравнить обычный режим с ними и без них на CreepJS |
| `TMP`, `TEMP` | `ProfilePaths::tmp` (`work\tmp\`) | только зашифрованный профиль: временные файлы остаются в рабочей копии и в архив не идут (09 §6.4, §6.5) |
| `MOZ_CRASHREPORTER_NO_REPORT` | `1` | только зашифрованный профиль: дампы остаются в `browser\minidumps\`, а не в `Crash Reports` каталога приложения в `%APPDATA%` (09 §6.5); в архив `minidumps\` не идёт (09 §6.2) |
| `MOZ_CRASHREPORTER_DATA_DIRECTORY`, `MOZ_CRASHREPORTER_PING_DIRECTORY`, `MOZ_CRASHREPORTER_EVENTS_DIRECTORY` | `work\tmp\crash\` | только зашифрованный профиль. Собран ли репортёр в Camoucat и не пишет ли он что-то ещё — M0 (09 §15 п. 22) |
| `FONTCONFIG_FILE` | путь к сгенерированному `fonts.conf` | только Linux, этап 2 |

### 7.10 Проба GPU хоста

Для идентичности на ОС хоста нужен GPU хоста в понимании Camoucat (07 R9). Проба — сценарий `hp-core`, потому что требует и движка, и Juggler-клиента:
1. `hp-engines` строит план: временный профиль, `-headless -juggler-pipe -silent`, без переменных `CAMOU_CONFIG` (браузер без идентичности показывает настоящий GPU), `user.js` с прокси на заведомо закрытый порт (сети нет).
2. `hp-automation` читает в изолированном мире `UNMASKED_VENDOR_WEBGL` и `UNMASKED_RENDERER_WEBGL`.
3. `hp-core` останавливает процесс, удаляет временный профиль, кэширует результат по версии сборки и драйверу GPU (версия драйвера и LUID адаптера из `hp-platform`).

Таймаут 30 с, при `gpu_probe_timeout` 60 с. Неудача пробы не блокирует создание профиля: 04-fingerprints переходит на GPU из каталога и включает шум (07 §10, шаг 3).

### 7.11 Почему не временные аддоны и не `policies.json`

Решено в главном документе (§11), здесь только следствия для адаптера: ключ `addons` не выпускается; `policies.json` и `distribution/` не трогаем (сборка собрана с `--disable-system-policies`, политики действуют на всю установку, а не на профиль).

### 7.12 Отказы

| Маркер | Поток | Значение | Действие |
|---|---|---|---|
| `ERROR: Invalid JSON passed to CAMOU_CONFIG!` | stderr | Браузер запустился **без идентичности** | Немедленно убить процесс (job). `ExitClass::IdentityMissing`. В норме не случается: JSON проверяется до запуска |
| `CAMOU_PREFS could not be applied` | stderr | Преф не применился, браузер закрывается сам | `ExitClass::PrefsRejected { pref }` (имя префа из строки, если есть) |
| `Juggler listening to the pipe` | stdout | Готовность управляемого режима | `Readiness::StdoutLine` |

Все три маркера учитываются только до готовности (`only_before_ready`). Причина: `camoufox.cfg` включает `browser.dom.window.dump.enabled`, и функция `dump()` становится доступна страницам; после старта страница могла бы напечатать любой маркер. Строка про невалидный JSON печатается при разборе конфига, то есть задолго до первой страницы.

### 7.13 Известные проблемы

| Проблема | Что делаем |
|---|---|
| Нет Authenticode; Smart App Control блокирует `camoufox.exe` и `nss3.dll`, Defender ловил релиз 158 (#862, #1008) | §5.12 |
| Проба GPU на Windows иногда не укладывается в 30 с (#1188) | Таймаут 60 с, кэш результата |
| Часовой пояс хоста в `document.lastModified` и XSLT (#1130) | Пометка `tz_leak_lastmodified` в разделе «Отпечаток» |
| Артефакты при ресайзе окна (#734), гонка шрифта по умолчанию при старте (#783), не работает левый клик в попапах расширений (#1141) | Справка; на стенде детекта отмечаем, не влияют ли на детект |
| Сборки до beta.42: фокус окна и шрифты при голом запуске (#1037) | Не включаем в индекс (гл. док §4, §8); запасная — beta.42 (§5.1) |
| Строгая схема Juggler: лишний параметр даёт ошибку (#1103) | Клиент типизирован по `Protocol.js` закреплённой сборки (06-mcp-automation); `juggler_protocol_sha256` в индексе. Если хэш версии не входит в поддерживаемые нашим клиентом, у версии `managed = No(reason)`, обычный режим работает |
| Вшитый uBlock Origin грузит CPU и мешает перехвату запросов (#1109, #1142) | Не ставится: ключ `addons` не выпускаем. Пользователь может добавить uBO из AMO как обычное расширение |
| Сам бинарь может обращаться в сеть без лаунчера (07 §11 п.9) | M0: на старте профиля никаких соединений, кроме страниц пользователя. Даже если обращается, трафик идёт через маршрут профиля |

---

## 8. Режимы: обычный и управляемый

Решено в главном документе (§5, §6.1): у обоих движков два режима, обычный (`normal`, без канала автоматизации, переживает падение приложения) и управляемый (`managed`, CDP по pipe у AliasMode, Juggler по pipe у Camoucat; при обрыве pipe браузер закрывается сам). Режим запуска — настройка профиля `launch_mode` (`normal` | `managed`), в интерфейсе «Режим запуска: обычный / управляемый» (07-ui §3.9.7). Автоматизация страницы через MCP, cookies запущенного профиля и внешний CDP-адрес работают только в управляемом режиме. Переход между режимами — только перезапуском: канал pipe открывается только при запуске процесса.

- У нового профиля `launch_mode = normal`: канал автоматизации не открыт. Запуск из интерфейса следует настройке профиля.
- MCP-запуск остановленного профиля (`profile_launch`) по умолчанию идёт в управляемом режиме и настройку профиля не меняет; явный `launch_mode: normal` тоже допустим (гл. док §6.1, 06-mcp-automation §7.3, §8.1).
- Управляемый режим ещё нужен операциям с cookies запущенного профиля и внешнему CDP-адресу AliasMode; пользователь выбирает его настройкой «Режим запуска» (07-ui §3.9.7). Самопроверка отпечатка (гл. док §10) профиль не перезапускает: она всегда идёт во временном экземпляре профиля в управляемом режиме, даже если профиль уже запущен в любом режиме (04-fingerprints §11.1). У Camoucat управляемый режим сам немного меняет то, что видит страница (§7.8), поэтому интерфейс говорит, что самопроверка не доказывает полностью, как выглядит обычный режим. У зашифрованного профиля самопроверка требует разблокировки, а временный экземпляр работает в `work.selfcheck-<8 hex>\` с теми же правами, что рабочая копия, в режиме «в памяти» — на пустом томе (09 §6.4).
- Если профиль уже работает в обычном режиме, а MCP-клиенту нужен управляемый, профиль перезапускается (`profile_restart` с `launch_mode: managed`) после подтверждения человеком в окне приложения. Тексты подтверждения ведёт 06-mcp-automation §8.1, в том числе пометку для Camoucat, что открытые вкладки не восстановятся (§7.8). Для AliasMode при таком перезапуске передаётся `--restore-last-session`, вкладки восстанавливаются. У зашифрованного профиля перезапуск идёт на той же рабочей копии, без запечатывания и новой расшифровки (09 §7.2, «Перезапуск без запечатывания»).
- Обратно в обычный режим — тоже перезапуском: «Перезапустить в обычном режиме…» в меню профиля (07-ui §3.7) или остановка профиля агентом. Если перезапуск в обычный режим просит MCP-клиент (`profile_restart` с `launch_mode: normal`), нужно такое же подтверждение в окне, как для перехода в управляемый (главный документ §6.1, 06-mcp-automation §8.1).
- Строка профиля в управляемом режиме показывает иконку и текст «Управляемый» (не только цвет).
- При выходе приложения с настройкой «оставлять браузеры работать» (`keep_browsers_on_exit = true`) профили в управляемом режиме всё равно закроются, а зашифрованные остановятся и запечатаются в любом режиме: после выхода ключей в памяти нет (гл. док §6.1, 09 §9.3). Поэтому, если запущен хотя бы один такой профиль, выход показывает диалог со списком этих профилей (07-ui §10, 01-architecture §9.4); об этом же говорит подпись к настройке (07-ui §8.2). Если таких профилей нет, диалога нет.

Что видит страница в управляемом режиме AliasMode: CDP по pipe без `Runtime.enable`, действия в изолированном мире (06-mcp-automation). Известных отличий для страницы нет; M0 проверяет на CreepJS и Fingerprint demo, что флаг `--remote-debugging-pipe` сам по себе ничего не меняет.

---

## 9. Окно: размер, положение, экран

### 9.1 Политика окна

`WindowPlan` в параметрах запуска профиля:
- `ByIdentity` (по умолчанию). Camoucat: размер `window.outerWidth/outerHeight`, положение `window.screenX/screenY` из идентичности. AliasMode: размер равен доступной области экрана персоны (`availWidth × availHeight` из предпросмотра), но не больше рабочей области монитора хоста; положение — левый верхний угол рабочей области основного монитора.
- `Custom { width, height, x, y }`: свой размер и положение в CSS-пикселях.

Во время сессии пользователь меняет окно как хочет; при следующем запуске размер снова берётся из политики. **Решение исполнителя спецификации:** третий вариант «запоминать последнее» не нужен, он ломает согласованность окна и экрана между запусками.

Для Camoucat при `Custom` выпуск конфига подставляет те же значения в `window.outer*` и `window.screenX/Y`, чтобы JS видел настоящий размер окна. Правило 07 R18 (`outerHeight − innerHeight` ≥ высоты панели браузера) проверяет 04-fingerprints.

### 9.2 Согласованность окна и экрана

| Проверка | Серьёзность | Текст |
|---|---|---|
| Окно шире или выше доступной области экрана отпечатка | Error | «Окно {1920×1080} больше экрана отпечатка {1600×900}. Уменьшите окно или увеличьте экран в отпечатке» |
| AliasMode: экран (`--fingerprint-screen-*`) меньше `--window-size` | Error | Тот же текст; движок сам отказал бы (02 §6.1) |
| Экран отпечатка больше монитора, на котором откроется окно | Warning | «Экран отпечатка {2560×1440} больше вашего монитора {1920×1080}. Если развернуть окно на весь экран, сайты увидят настоящий размер монитора» |
| Окно выходит за рабочую область монитора | Warning | «Часть окна окажется за краем экрана» |

### 9.3 Экран персоны AliasMode

Без флагов экран AliasMode выбирает движок по сиду, и он может оказаться больше монитора: тогда развёрнутое окно выдаёт настоящий монитор (07 R13). Главный документ (§10) решил: экран по умолчанию равен монитору. Поэтому при создании профиля в параметры флагов записывается `--fingerprint-screen-width/height` с размером основного монитора хоста в CSS px, числами, а не ссылкой «как у монитора»: смена монитора не должна молча менять отпечаток (04-fingerprints §6.3). Выбор другого размера из списка, который помещается на монитор, — расширенный уровень; список и правила задаёт 04-fingerprints.

### 9.4 Сохранённая геометрия

- AliasMode: из `Preferences` удаляется `browser.window_placement` (§6.4).
- Camoucat: из `xulstore.json` удаляются у документа `chrome://browser/content/browser.xhtml`, элемент `main-window`, атрибуты `width`, `height`, `screenX`, `screenY`, `sizemode`. Остальное содержимое (панели, колонки) сохраняется. M0: проверить ключи на сборке beta.43 и что после правки окно открывается по конфигу.

### 9.5 Единицы и несколько мониторов

Размеры в CSS-пикселях. `HostInfo` даёт для каждого монитора границы, рабочую область и масштаб. M0: в каких единицах AliasMode принимает `--window-position` на мониторе с масштабом 150 %. Окно открывается на мониторе, которому принадлежит точка положения; если такого монитора нет (отключён), положение сдвигается на основной монитор с предупреждением в логе.

---

## 10. Жизненный цикл процесса

### 10.1 Запуск процесса

`hp_platform::spawn` на Windows (алгоритм задаёт 01-architecture §3.2 и §3.3; здесь то, что важно движкам):
- `CreateProcessW` с `STARTUPINFOEXW` и `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`: ребёнок наследует только явно перечисленные HANDLE (stdin пустой, stdout, stderr, концы канала автоматизации). Так параллельные запуски не наследуют чужие каналы (00 C4, C4b). `std::process::Command` не годится: на stable он наследует все наследуемые хендлы.
- Канал автоматизации — две пары именованных pipe (анонимные не поддерживают overlapped I/O, 01-architecture §3.2). Концы ребёнка передаются как CRT-дескрипторы 3 (ребёнок читает команды) и 4 (ребёнок пишет ответы) через `STARTUPINFO.lpReserved2` в раскладке, которую ждёт CRT (так делают libuv и Node). `PW_PIPE_READ` и `PW_PIPE_WRITE` не выставляются и вычищаются из окружения (§7.4): патченный `wmain` Camoucat сам берёт их из `_get_osfhandle(3/4)`. Наши концы не наследуются. **Решение исполнителя спецификации:** один механизм для CDP и Juggler; три описания в исследованиях (00 C4) сведены к тому, что подтверждено чтением патча Camoucat (03 §5.2). M0 для обоих движков.
- Процесс создаётся сразу в своём Job Object через `PROC_THREAD_ATTRIBUTE_JOB_LIST`: так дочерние процессы браузера не успевают родиться вне job.
- Job Object безымянный, **без** `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: браузеры в обычном режиме переживают падение приложения (гл. док §6.1; снимает 00 C9). Хэндл держит приложение; после его падения job заново не открыть, поэтому подхваченный сеанс останавливается обходом дерева процессов (01-architecture §3.3). Job нужен для остановки всего дерева и подсчёта памяти. M0: все процессы браузера (включая песочницы рендереров) попадают в наш job.
- `CREATE_NO_WINDOW` и `DETACHED_PROCESS` не ставятся: оба браузера — приложения GUI-подсистемы, консоль для них и так не создаётся.
- В файл состояния записывается сеанс в формате 01-architecture §8.1 (`session_id`, `profile_id`, `engine`, `engine_version`, `launch_mode`, `phase`, `pid`, `created`, `exe`, `profile_dir`, порт); запись до запуска делается синхронно (write-ahead). У зашифрованного профиля `profile_dir` указывает в `work\browser` (09 §5.5).

Одновременно в фазе запуска не больше 4 браузеров (лимитер `Launch`, 01-architecture §4.6: 4 по умолчанию, настройка `limits.parallel_launches`), остальные ждут в очереди со статусом «В очереди на запуск». **Решение исполнителя спецификации:** холодный старт Camoucat тяжёл для диска; при массовом запуске 50 профилей без очереди часть упадёт по таймауту.

### 10.2 Предпроверка «профиль занят»

До записи файлов проверяется, не открыт ли user-data-dir другим процессом: файл `lockfile` (AliasMode) или `parent.lock` (Camoucat) открывается с запретом совместного доступа. Если он занят, Restart Manager (`RmGetList`, без прав администратора) называет PID. Если исполняемый файл этого процесса — наш движок из каталога движков, это сирота (01-architecture §8.3): у неё нет гарантии kill-switch, поэтому её порт резервируется, она останавливается по дереву процессов без вопроса, запуск продолжается, а пользователь видит то же уведомление, что при поиске сирот. Иначе запуск получает `PROFILE_DIR_LOCKED` (01-architecture §11.2) с кнопкой «Завершить» и подтверждением. Без этой проверки Chromium отдал бы командную строку работающему экземпляру, а Firefox показал бы модальное окно «профиль уже используется» и запуск бы завис.

### 10.3 Готовность

| Движок и режим | Условие | Таймаут |
|---|---|---|
| AliasMode, обычный | Видимое окно верхнего уровня у процесса из job | 45 с |
| AliasMode, управляемый | Ответ на CDP `Browser.getVersion` по pipe (выполняет `hp-automation`) | 45 с |
| Camoucat, обычный | Видимое окно верхнего уровня у процесса из job | 90 с при первом запуске профиля, иначе 60 с |
| Camoucat, управляемый | Строка `Juggler listening to the pipe` в stdout | 90 с при первом запуске профиля, иначе 60 с |

Все таймауты в `timeouts.rs`, уточняются по замерам M0. Окна ищутся `EnumWindows` раз в 250 мс. Если процесс вышел раньше готовности, `classify_exit` с фазой `Starting`. Если таймаут истёк, процесс убивается, `ExitClass::StartupTimeout`.

### 10.4 Вывод браузера

- stdout и stderr идут в pipe (01-architecture §3.2), их читает `log_pump`. **Решение исполнителя спецификации:** не файл, потому что страница через `dump()` может писать в stdout Camoucat без ограничений; из pipe мы читаем и отбрасываем лишнее, диск не переполнится.
- Последние 200 строк каждого потока в кольцевом буфере (для подробностей сбоя).
- Журнал профиля `engine.log` в `ProfilePaths::logs`: у незашифрованного профиля `logs\profiles\<profile_id>\engine.log` в каталоге логов приложения (01-architecture §12.1), у зашифрованного `work\logs\engine.log`. Так журнал зашифрованного профиля входит в архив и не остаётся открытым после остановки: иначе он раскрыл бы движок и версию заблокированного профиля (09 §4.2, §5.5). Строки пишутся после очистки от URL, IP и UUID (01-architecture §12.2), при запуске прежний журнал становится `engine.prev.log`, при 2 МиБ файл обрезается до последних 1 МиБ. Маркеры распознаются на сырых строках в памяти до очистки. В выгрузку диагностики журнал попадает только с явного выбора пользователя.
- Маркеры (§6.9, §7.12) проверяются на каждой строке.
- Если приложение упало, pipe рвутся. На Windows запись в разорванный pipe возвращает ошибку и браузер не роняет; после подхвата журнала у этого процесса нет. Этап 2: проверить SIGPIPE на Linux и macOS.

### 10.5 Состояния

```
Stopped ─► Starting ─► Running(mode) ─► Stopping ─► Stopped
              │              │              └─ таймаут ─► Killing ─► Stopped
              │              └─ неожиданный выход ─► Crashed(class) ─► Stopped
              └─ отказ, таймаут, блокировка ─► Failed(class) ─► Stopped
Running(adopted) — процесс подхвачен после перезапуска приложения
```

`Starting` начинается с записи файлов профиля. Подготовка маршрута и проверки перед запуском (гео-гейт и «Компьютер изменился», 04-fingerprints §4.3) идут раньше, в `hp-core`. `mode` в `Running(mode)` — режим запуска `launch_mode`. У зашифрованного профиля жизненный цикл профиля (01-architecture §5) добавляет `Unsealing` до запуска и `Sealing` после выхода процессов браузера (09 §7.2, §7.3). Исполнитель движка этих состояний не видит: он получает готовый `ProfilePaths` и сообщает, что job опустел. `Failed` и `Crashed` хранят `ExitClass`, время и хвост вывода до следующего запуска; в строке профиля видны иконка, текст и цвет.

### 10.6 Остановка

1. Мягкая:
   - обычный режим: `close_windows` (01 §3.2): AliasMode получает команду «Выход» и при следующем запуске возвращает все свои окна, Camoucat получает `WM_CLOSE`. Диалоги подтверждения выхода выключены префами (§6.4, §7.6);
   - управляемый режим: `hp-core` просит `hp-automation` отправить `Browser.close` (CDP или Juggler).
2. Ждать выхода главного процесса 10 с.
3. Не вышел:
   - остановка по кнопке одного профиля: в строке «Браузер не закрывается (возможно, открыт диалог) — [Завершить]», ожидание продолжается до решения пользователя;
   - выход приложения, массовая остановка, MCP, сбой маршрута: принудительно без вопроса.
4. Принудительно: `TerminateJobObject`, ожидание до 5 с.
5. После выхода: в `hp-core` освобождается порт воркера профиля, пишется длительность сессии, запись удаляется из файла состояния. Устаревшие `lockfile` и `parent.lock` не мешают следующему запуску: блокировка держится открытым HANDLE, и после смерти процесса снимается.
6. Процессы, которые остались в job после выхода главного (GPU, рендереры, вспомогательные), получают 10 с, затем `TerminateJobObject`. Исполнитель сообщает `hp-core`, что job опустел (`JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`; у подхваченного сеанса — по обходу дерева, §10.8). С этого события начинается запечатывание зашифрованного профиля (09 §7.3). **Решение исполнителя спецификации:** запечатывать копию, в которую ещё пишет живой процесс, нельзя, а ждать его бесконечно — значит держать открытые данные на диске.

Хуков адаптера после остановки в v1 нет: в трейте `EngineAdapter` такого метода нет, и ничего движкового после остановки не выполняется сверх того, что перечисляет 01-architecture §5.4: добить процессы, оставшиеся в job (п. 6), и у одноразового профиля удалить `browser-<launch_id>\` (§10.9). Устаревшие lock-файлы значения не имеют (п. 5).

При обычном выходе приложения остановка всех профилей идёт по 01-architecture §9.4: до 16 профилей одновременно, у каждого 10 с на мягкую фазу, через 15 с кнопка «Завершить принудительно», общий предел 60 с. Зашифрованные профили останавливаются и при `keep_browsers_on_exit = true` (гл. док §6.1, 09 §9.3); после остановки выход ждёт их запечатывания с прогрессом, кнопку «Выйти, не дожидаясь» и её предупреждение задаёт 09 §9.3.

### 10.7 Сбой

- Выход без нашей команды после готовности — `Crashed`, кроме кода 0: закрыть последнее окно — нормальная остановка пользователем (`Normal`).
- Автоматического перезапуска браузера нет никогда: решает пользователь.
- Текст по коду выхода:

| Код | Описание для пользователя | Подсказка |
|---|---|---|
| 0 | нормальное завершение | — |
| 1 и маркер `apostate:` | AliasMode не принял настройки | §6.9 |
| 1 без маркера | движок завершился с ошибкой | Открыть журнал |
| 0xC0000005 | нарушение доступа к памяти | Сбой движка; данные профиля обычно не страдают. «Запустить снова» |
| 0xC0000409 | аварийное завершение движка | То же |
| 0x80000003 | не прошла внутренняя проверка движка | То же |
| 0xC0000135 | не найдена библиотека движка | «Проверить файлы» (§5.11); возможно, файл удалил антивирус |
| 0xC0000142 | библиотека движка не запустилась | «Проверить файлы» |
| 0xC0000428 | Windows запретил загрузку файла движка | §5.12 |
| 0xC000001D | процессор не поддерживает инструкции сборки | Выбрать другой движок |
| 0xC0000017 | не хватило памяти | Закрыть часть профилей |
| прочие | код в шестнадцатеричном виде | Открыть журнал |

- Три сбоя одной версии за 10 минут: в сообщении добавляются «Проверить файлы движка» и «Запустить на версии {prev}» (если есть прежняя версия).
- Сбой воркера маршрута обрабатывает 03-network: браузер профиля останавливается с причиной от сети.

### 10.8 Подхват после перезапуска приложения

При старте приложения для каждой записи файла состояния:
1. Процесс с этим PID жив, его время создания совпадает с `created`, а путь образа (`QueryFullProcessImageNameW`) совпадает с `exe` (поля записи сеанса 01-architecture §8.1) — значит, это наш браузер. Иначе запись удаляется.
2. Job после падения приложения не открыть (01-architecture §3.3): подхваченный сеанс останавливается обходом дерева процессов (`WM_CLOSE`, затем `TerminateProcess` по дереву).
3. Профиль получает состояние `Running(adopted)`. Обычный режим работает как раньше, но журнала нет. Управляемый режим обоих движков к этому моменту закрывается сам; если браузер в управляемом режиме всё же жив (у AliasMode проверяется на M0), приложение ждёт до 10 с и останавливает его по дереву (01-architecture §8.2).
4. Зашифрованный профиль: что делать с рабочей копией, сеансовой записью ключей и процессом `memfs`, решает восстановление 09 §7.5. Живой браузер подхватывается по шагам 1–3, путь `profile_dir` указывает в `work\browser`; профиль работает и отмечен «заблокируется после остановки».

### 10.9 Одноразовые профили

Для типа «одноразовый» (`kind = disposable`, гл. док §7) user-data-dir создаётся заново на каждый запуск в `profiles\<dir_name>\browser-<launch_id>\` и удаляется после остановки. **Что есть (решения исполнителя).** Пока профиль открыт, его папка живёт в памяти: на Mac всегда, на Windows с драйвером WinFsp (09 §8). После остановки удаляется вся папка `profiles\<dir_name>\`: данные браузера, скачанные файлы и `tmp\`, куда указывают `TMP`, `TEMP` и `TMPDIR`; о скачанных файлах говорит подсказка при создании профиля и вопрос перед выходом. Папка сначала уходит со своего места в `.purge`, а занятое удаляется несколько секунд подряд, потом через минуту после старта приложения и каждые 6 часов. То, что осталось после сбоя или отключения питания, удаляется при старте приложения, если с папкой не работает живой браузер. Сразу после остановки профиль получает новый отпечаток; истории отпечатков у него нет, а место, откуда он выходил в сеть, забывается, если его не выбрал человек. Chromium на Mac спрашивает временную папку у системы, а не у `TMPDIR`; `MAC_CHROMIUM_TMPDIR` не задан, потому что путь к сокету `SingletonSocket` внутри папки профиля длиннее 104 байт. Отпечаток для каждого запуска выдаёт 04-fingerprints. Одноразовый профиль не шифруется: у копии зашифрованного профиля этот тип недоступен (09 §10.7).

---

## 11. Сообщения пользователю

Ошибка говорит, что случилось и как исправить, без извинений (08-ui-design-rules). Ниже — заголовок, текст, подсказка и действия. В фигурных скобках подстановки.

| Ситуация | Заголовок | Текст и подсказка | Действия |
|---|---|---|---|
| Хэш архива не совпал | Архив {Движок} {версия} не прошёл проверку | Контрольная сумма не совпала с подписанным списком версий, файл удалён. Обычно это обрыв загрузки. Если повторится, файл на GitHub могли подменить: не устанавливайте его и сообщите нам | Скачать заново |
| Хэш исполняемого файла не совпал | Файл {chrome.exe} не прошёл проверку | После распаковки файл отличается от опубликованного. Установка отменена. Так бывает, если антивирус изменил файл | Установить заново |
| Мало места | Не хватает места на диске {C:} | Нужно {4,9 ГБ}, свободно {2,1 ГБ}. Удалите неиспользуемые версии движков или освободите место | Неиспользуемые версии |
| Обрыв сети (повторяется сам) | — | В строке прогресса: «Загрузка прервалась, продолжим через {8} с. Скачано {812 МБ из 1,3 ГБ}» | Пауза, Отмена |
| Сеть не вернулась | Не удалось скачать {Движок} | {причина}. Скачанное сохранено. Если GitHub недоступен из вашей сети, пустите трафик приложения через маршрут: Настройки → Сеть приложения | Повторить |
| Небезопасный архив | Архив {Движок} отклонён | В архиве есть путь за пределы папки движка ({путь}). Установка отменена | — |
| Подпись индекса не сошлась | Список версий движков не обновлён | Подпись не совпала. Используется прежний список от {дата} | Проверить сейчас |
| Предупреждение SAC перед загрузкой | Smart App Control включён | Скорее всего, Windows не даст запустить {Движок}: сборка не подписана издателем, а HiddenPool не может подписать чужие файлы. Скачать всё равно ({1,3 ГБ})? | Скачать, Отмена |
| Блокировка SAC | Windows не дал запустить {Движок} | Smart App Control запускает только программы с цифровой подписью или известные Microsoft. Сборки {Движок} не подписаны. Используйте другой движок, если он запускается, или выключите Smart App Control в «Безопасность Windows → Управление приложениями и браузером». Перед этим прочитайте в справке Microsoft, что это меняет | Открыть «Безопасность Windows», Проверить снова |
| Политика организации | Запуск {Движок} запрещён политикой Windows | На этом компьютере действует политика проверки кода, её задаёт администратор. Обратитесь к нему или используйте другой движок | — |
| Defender | Microsoft Defender удалил или заблокировал файл {Движок} | Файл {имя}. Архив совпал с контрольной суммой из нашего подписанного списка, то есть это тот же файл, что опубликовал проект {апстрим}. У неподписанных сборок такое срабатывание случается, но доверять ли файлу, решаете вы. Можно добавить папку {путь} в исключения Defender и установить движок заново или выбрать другой движок | Скопировать путь, Установить заново, Открыть «Безопасность Windows» |
| Несовместимая сборка | Эта сборка {Движок} несовместима с вашей версией HiddenPool | Обновите HiddenPool или выберите другую версию | — |
| Отказ AliasMode | AliasMode не принял настройки профиля | Подробности: «{причина от движка}». Исправьте поле {поле} в разделе «Отпечаток» или сбросьте его | Открыть поле |
| Camoucat без идентичности | Camoucat не принял конфигурацию отпечатка | Браузер остановлен, чтобы не работать без отпечатка. Это ошибка HiddenPool: отправьте нам журнал запуска | Открыть журнал |
| Преф не применился | Camoucat не смог применить настройку {преф} и закрылся | Это ошибка HiddenPool или несовместимая сборка. Попробуйте другую версию движка | Открыть журнал |
| Таймаут запуска | Браузер не открылся за {45} с | Процесс остановлен. Попробуйте ещё раз; если повторяется, проверьте файлы движка или запустите на другой версии | Запустить снова, Проверить файлы |
| Сбой | Браузер профиля «{имя}» закрылся с ошибкой | {описание кода} ({0xC0000005}). {подсказка по коду} | Запустить снова, Открыть журнал |
| Профиль занят (`PROFILE_DIR_LOCKED`) | Папку профиля использует другой процесс | PID {n}. Закройте браузер, открытый для этого профиля вне HiddenPool. Процесс нашего движка без контроля HiddenPool закрывается сам, без этого окна (§10.2, 01-architecture §8.3) | Завершить, Отмена |
| Версия отозвана | Версия {Движок} {v} отозвана | {причина}. Запуск на ней запрещён | Перевести на {recommended} |
| Версия устарела | — | Пометка у профиля: «Версия устарела: {причина}» | Обновить движок |
| Версии нет нигде | Версии {v} нет на диске и в списке версий | Выберите другую версию. Покажем, изменится ли отпечаток | Выбрать версию |
| Откат через версию | Профиль открывали в более новой версии браузера ({159}) | Запуск на {158} может повредить cookies и историю | Сохранить копию и запустить, Отмена |
| Перезапуск в управляемый | Тексты ведёт 06-mcp-automation §8.1 (§8) | | Разрешить, Отклонить |
| Preferences повреждён | Настройки браузера профиля были повреждены и сброшены | Копия сохранена рядом: {файл} | Открыть папку |
| Персона скрыта (AliasMode) | AliasMode не запускает этот отпечаток на Windows | §6.8 | Открыть поле |
| Версия нужна заблокированным | — | Кнопка «Удалить» недоступна, подсказка: «Нужна заблокированным профилям. Разблокируйте зашифрованные профили, чтобы увидеть, какие на ней» (§5.11) | — |
| Перенос папки движков: файлы заняты | Нельзя перенести папку движков | Остановите профили ({3}) и маршруты с внешними программами ({2}): их файлы открыты (§5.14) | Показать |
| Перенос в облачную папку | Папку движков нельзя держать в {OneDrive} | Клиент синхронизации выгрузит гигабайты в облако и может оставить вместо файлов заглушки, которые без сети не откроются. Выберите папку вне {OneDrive} | — |
| Перенос завершён | — | Уведомление: «Движки перенесены в {D:\HiddenPool}. Если старая папка была в исключениях Microsoft Defender, добавьте новую» | Скопировать путь |
| Папка движков недоступна | Папка движков недоступна | {E:\HiddenPool} не найдена. Подключите диск или верните папку на место. Установленные версии не удалены | Открыть настройки |

---

## 12. Где движки видны в продукте

Требование владельца: новый движок готов, когда у него есть всё, что есть у соседа, во всех местах интерфейса. Список мест (детали экранов — в 07-ui):

| Место | Что показываем |
|---|---|
| Создание и правка профиля, выбор движка | Порядок: AliasMode (Chromium), Camoucat (Firefox). **Решение исполнителя спецификации:** по умолчанию выбран последний выбранный пользователем движок, при первом создании AliasMode (у Chromium-семейства самая большая доля, профиль меньше выделяется). У пункта: название и знак по 07-ui §18 (гл. док §14). У Camoucat его логотип (файл без изменений, строка об авторстве и «HiddenPool не связан с …» в «О программе» и `THIRD_PARTY_NOTICES`); у AliasMode своего логотипа нет (файлы в его репозитории — знак Apostate), поэтому наш нейтральный знак типа в едином стиле, никогда буква в кружке; семейство; версия браузера; «установлен» или «скачается {размер}»; недоступный пункт серый с причиной (например, «Windows блокирует запуск») |
| Выбор версии (расширенный уровень) | Установленные и доступные версии канала, `recommended` первой, пометки `testing`, `deprecated`, известные проблемы; версии «Только для отката» последними и только у существующих профилей (§5.10) |
| Раздел «Отпечаток» | Поля по матрице §4.3: серые с причиной, только для чтения из предпросмотра (AliasMode), предупреждения персон; персон `Hidden` в выборе ОС нет (§4.1) |
| Раздел «Запуск» | «Режим запуска: обычный / управляемый» (`launch_mode`, §8), окно (§9), старт (новая вкладка, продолжить с места остановки, страницы). Headless в интерфейсе не выбирается: он есть только как параметр MCP `profile_launch.headless` (06-mcp-automation §7.3) |
| Раздел «Расширения» | Формат движка, пометка `ext_no_runtime_on_startup` у AliasMode |
| Таблица профилей | Колонка «Движок»: название и версия; значок «есть обновление»; пометки «чужая ОС», «управляемый», «версия отозвана»; фильтры `engine:` и `version:` |
| Панель профиля во время работы | Режим запуска, PID, память дерева процессов (сумма рабочих наборов процессов job, раз в 5 с), время работы, «Подхвачен»; у зашифрованного профиля строки шифрования задаёт 09 §12.7 |
| Раздел «Движки» | §5.13 |
| Настройки → Обновления | Канал версий, автопроверка индекса, зеркала (07-ui §8.2) |
| Настройки → Хранилище | Путь «Движки» с занятым местом и `[Перенести…]` (§5.14, 07-ui §8.2) |
| «О программе» | Лицензии и ссылки на исходники установленных версий |
| Трей | Запущенные профили с названием движка в подсказке |
| MCP | Операции шины команд: список движков и версий, возможности версии (матрица), установка, удаление (разрушительное, с подтверждением), смена версии профиля. **Решение исполнителя спецификации:** смена версии с непустой разницей отпечатка требует подтверждения человеком, как опасные действия: она необратимо меняет машину профиля для сайтов. Имена и права инструментов задаёт 06-mcp-automation |

---

## 13. Что проверить на спайке M0

| # | Проверка | Критерий приёмки | Если нет |
|---|---|---|---|
| 1 | AliasMode запускается со всеми флагами §6.3 через `hp-platform::spawn` | Окно открывается, страница через тестовый SOCKS5 загружается | Разбор по флагам |
| 2 | Формат вывода `--fingerprint-explain` на трёх персонах, его стабильность между двумя запусками | Разбор §6.7 даёт поля и `catalogue`; два запуска дают одинаковый вывод | Хранить и сравнивать сырой текст |
| 3 | CDP по pipe на CRT fd 3 и 4 у AliasMode | `Browser.getVersion` отвечает | `--remote-debugging-io-pipes=<in>,<out>` |
| 4 | AliasMode закрывается при обрыве CDP pipe (гл. док §6.1, 01 §3.4) | Браузер закрывается за несколько секунд после убийства приложения | Подхват останавливает его по дереву (§10.8) |
| 5 | Juggler по pipe у Camoucat через `lpReserved2`, без `PW_PIPE_*` в окружении (01-architecture §3.2) | Строка готовности и ответ на `Browser.enable` | Перебрать варианты из 00 C4 |
| 6 | Все процессы браузеров попадают в наш job | Перечисление job совпадает со списком процессов дерева | Отслеживать дерево по PPID |
| 7 | `--host-resolver-rules` не ломает страницы | 20 популярных сайтов открываются | Убрать флаг |
| 8 | WebRTC AliasMode на маршрутах с UDP и без | С UDP: srflx = IP выхода, LAN-адресов нет. Без UDP: UDP-кандидатов нет | С UDP ставить `default` вместо `default_public_interface_only` |
| 9 | Что главнее: `--fingerprint-locale` или `intl.accept_languages` | Зафиксировать; при одинаковых значениях заголовок и JS совпадают | — |
| 10 | Ключи `Preferences` из §6.4 не защищены MAC и переживают запуск | После запуска и выхода значения на месте, сброса настроек нет | Перенести в флаги или убрать |
| 11 | `--fingerprint-geolocation` при включённой службе геолокации Windows | Координаты из флага, системного запроса нет | Блокировать геолокацию |
| 12 | Формат `--aliasmode-closed-loopback-ports` | Порты из списка закрыты для `fetch` со страницы; принимаются ли диапазоны | Только список |
| 13 | Поведение Chromium при открытии профиля более новой версии | Зафиксировать | Обязательная копия перед откатом |
| 14 | `--window-position` на мониторе с масштабом 150 % | Окно там, где ожидаем | Пересчитать координаты |
| 15 | Camoucat с `CAMOU_CONFIG` кусками по 2047 UTF-16, включая не-ASCII шрифты | Значения из конфига видны на CreepJS | — |
| 16 | Формат `properties.json` beta.43 | Парсер разбирает файл, 79 действующих и 65 удалённых ключей | Поправить парсер |
| 17 | `failover_direct=false` и `allow_bypass=false` | При выключенном воркере ни одного соединения мимо порта (монитор соединений процессов job) | Добавить префы по находкам |
| 18 | Sideload XPI с `extensions.startupScanScopes=1` | Расширение ставится, `storage.local` переживает перезапуск | 05-extensions |
| 19 | `xulstore.json`: ключи геометрии окна | После правки окно открывается по конфигу | Не трогать xulstore, полагаться на конфиг |
| 20 | Кэш-префы в `user.js` перекрывают `camoufox.cfg` | В about:config значения из `user.js` | — |
| 21 | Обычный режим Camoucat с `MOZ_REMOTE_SETTINGS_*` и без | Разницы на CreepJS и BrowserScan нет, либо выбрать лучший | — |
| 22 | Бинарь Camoucat не ходит в сеть сам | Без открытых страниц только соединения, которые делает стоковый Firefox | Задокументировать и отключить префами |
| 23 | Smart App Control на чистой Windows 11 (выключен, оценка, включён) | Чтение `VerifiedAndReputablePolicyState` без прав администратора; фактические коды ошибок запуска обоих движков; блокирует ли режим оценки | Уточнить таблицу §5.12 |
| 24 | Defender: коды ошибок при удалении файла во время распаковки | 225 или 226, либо пропажа файла | Уточнить §5.12 |
| 25 | Расширения на AliasMode при баге `runtime.onStartup`: MetaMask, Bitwarden | Зафиксировать, что ломается | Текст пометки §6.10 |
| 26 | Разрыв stdout pipe при падении приложения не роняет браузеры | Браузер в обычном режиме работает после убийства приложения | Писать вывод в файл с ограничением |
| 27 | Таймауты готовности | Замер холодного и тёплого старта обоих движков на HDD и SSD | Поправить `timeouts.rs` |
| 28 | Флаг `--remote-debugging-pipe` сам по себе не меняет отпечаток AliasMode | CreepJS и Fingerprint demo одинаковы в обоих режимах | Отметить в §8 |
| 29 | Ссылка `windowsdefender:` открывает «Безопасность Windows» | Открывается | Открывать «Параметры» |
| 30 | `--fingerprint-gpu-host` на GPU NVIDIA, Intel и AMD (гл. док §10) | Флаг принят, explain показывает настоящий GPU, canvas и WebGL без шума | Для этого вендора правило 04-fingerprints §6.2 |
| 31 | Оба движка на рабочей копии зашифрованного профиля: папка `work\` с DACL только пользователя и том WinFsp в `work\`, оба режима браузера (09 §15 п. 2–3) | Старт, данные сайтов и расширения на месте после запечатывания и открытия | Итог по режиму «в памяти» — 09 §8 |
| 32 | Записи движков вне `work\` при `TMP`/`TEMP` на `work\tmp\`: Process Monitor, аварийный репортёр Camoucat с `MOZ_CRASHREPORTER_*`, списки переходов AliasMode (09 §15 п. 8, 22) | Вне `work\` нет ничего сверх перечисленного в 09 §6.5 | Дополнить меры 09 §6.5 |
| 33 | Предел кэша в режиме «в памяти»: `--disk-cache-size` и префы кэша Camoucat (09 §8.5) | HTTP-кэш не растёт выше 256 МиБ | Уменьшить предел |
| 34 | Перенос папки движков на другой диск (§5.14) | Оба движка запускаются со старыми профилями; Camoucat после смены папки программы в `compatibility.ini` сохраняет расширения и данные | Перед первым запуском после переноса удалять `startupCache` профиля |
| 35 | AliasMode 155.x (кандидат `rollback_only`, §6.1) с профилем, созданным на 159 | Зафиксировать поведение при открытии профиля новой версии (п. 13) и разницу explain | Откат только с копией данных |
| 36 | `navigator.storage.estimate()` на томе «в памяти» у обоих движков | Квота не выдаёт маленький том (у Camoucat её задаёт `dom.quotaManager.temporaryStorage.fixedLimit`, §7.5) | Передать в 09 §8.4: том сообщает правдоподобный общий размер |
| 37 | `download.default_directory` и `savefile.default_directory` в `Preferences` (§6.4) | Не защищены MAC, загрузки идут в `ProfilePaths::downloads` (`profiles\<dir_name>\downloads\`, у зашифрованного `work\downloads\`) | Задавать папку загрузок иначе (09 §6.5) |

---

## 14. Вопросы к главному документу

Все вопросы этой спецификации главный документ закрыл, новых нет.

1. **Переживает ли управляемый AliasMode падение приложения.** Решено в главном документе §6.1: обрыв pipe закрывает и Chromium, и Firefox (§4.2, §8; M0 п. 4 это подтверждает).
2. **Пароль на мосту SOCKS5 для AliasMode.** Решено в главном документе §9: мост без пароля у обоих движков, одно правило; порты приложения AliasMode закрывает `--aliasmode-closed-loopback-ports` (§6.3, §6.11).
3. **Запасная версия Camoucat.** Решено в главном документе §4 и §8: не старше beta.42 (§5.1, §7.1).
4. **Откат AliasMode.** Решено в главном документе §8: прежние релизы 155.x допускаются только для отката, по `SHA256SUMS.txt` и после стенда детекта (§5.1, §6.1, §5.10).
5. **QUIC у Camoucat.** Решено в главном документе §9: QUIC через маршрут с UDP только у AliasMode, у Camoucat HTTP/3 выключен всегда (§6.5, §7.6).
6. **Шум и GPU по умолчанию у AliasMode.** Решено в главном документе §10: для персоны ОС компьютера `--fingerprint-gpu-host`, шум не нужен (§6.10 п. 4; M0 п. 30).
7. **Управляемый режим только по запросу.** Решено в главном документе §5 и §6.1: у обоих движков два режима, режим запуска (`launch_mode`) — настройка профиля, запуск из интерфейса ей следует, MCP-запуск остановленного профиля по умолчанию управляемый без смены настройки, переход перезапуском с подтверждением; самопроверка идёт во временном экземпляре в управляемом режиме (§8).

---

## 15. Тесты

Тесты пишутся до кода (гл. док §16). Модульные и золотые тесты не требуют сети и браузеров.

**Индекс и подпись**
- Разбор корректного индекса; отказ при `schema` ≠ 1, при пропущенных обязательных полях, при двух `recommended` в одном канале.
- Подпись тестовым ключом: верная принимается; изменённый байт индекса, чужой ключ, `sequence` в доверенном комментарии не равен полю — отказ.
- Монотонность: индекс с меньшим `sequence` отбрасывается; выбор между встроенным и скачанным.
- Фильтры: неизвестный `id`, `min_app_version` выше текущей, тег AliasMode не по шаблону, `interface` Camoucat вне диапазона — запись скрыта.
- `known_issues`: известные id меняют `Capabilities`, неизвестные игнорируются. AliasMode с `macos_persona_on_windows_host` и `linux_persona_fpjs_anomaly` на Windows-хосте: обе персоны `Hidden`; запись версии без этих id — персоны снова доступны.
- `rollback_only`: такая версия не выбирается для нового профиля и не попадает в «Обновить движок» и «Перевести профили на версию…»; видна в выборе версии существующего профиля. `index-validate` отклоняет `rollback_only` вместе с `recommended: true`, запись AliasMode без `patch_series_sha256` и без `rollback_only`, Camoucat старше `beta.42`.

**Загрузка** (локальный HTTP-сервер в тесте)
- Полная загрузка; обрыв на середине и продолжение с 206; сервер без поддержки Range (200) — начало сначала; 416 при полном файле — переход к проверке; 416 при неполном — сначала; смена ETag — сначала; `Content-Range` с другим размером — ошибка.
- Повторы и отсрочки с поддельными часами; зависание без данных 60 с.
- Пауза и отмена: `.part` сохраняется и удаляется соответственно.

**Проверка и распаковка**
- Хэш архива не совпал — файл удалён.
- Набор вредных архивов: `../evil`, `a/../../evil`, `C:\evil`, `\\server\share\x`, `/etc/x`, `file:stream`, `CON.txt`, `name.`, `name ` (с пробелом), символическая ссылка, дубликат имени, число записей не равно `entries`, превышение `unpacked_size`, файл больше заявленного размера. Каждый даёт `UnsafeArchive` и чистый каталог.
- Ошибки 225 и 226 при записи (через подставной слой файловой системы) — `PolicyBlock::Antivirus`.
- Повтор переименования при отказе доступа.
- Проверка места: подставной `free_space`, граничные значения; `downloads\` и папка движков на разных томах и на одном.
- «Проверить файлы»: удалённый, изменённый, лишний файл.
- Удаление версии: закреплена за профилем — отказ; есть в `sealed_engine_pin` — отказ с «Нужна заблокированным профилям» и без имён профилей; MCP получает `ENGINE_IN_USE`.

**Перенос папки движков** (подставная файловая система и подставные процессы)
- Каждая строка таблицы проверок §5.14: запущенный браузер из `engines\`, воркер с сайдкаром, предпросмотр, загрузка в очереди, непустая цель, цель внутри корня профилей и наоборот, облачная папка, мало места, путь длиннее 240 символов (warning), съёмный диск (warning).
- Тот же том — `rename`; другой том — копирование, проверка по `install.json` и `executable_sha256`, запись `components_dir`; падение в каждой фазе журнала `folder-move.json` (`"folder":"components"`) восстанавливается по правилам 08 §1.6.
- После переноса пути установок, поиск сирот и проверка «профиль занят» берут новую папку.
- Папки движков нет при старте: версии недоступны, закрепления и квитанции целы, автозагрузки нет.

**Адаптер AliasMode**
- Золотые планы запуска: обычный и управляемый режим; маршрут с UDP и без; персона Windows и Linux; с расширениями и без; все `StartupPlan`; `Custom` окно. Сравнение аргументов, окружения и `FileOp`.
- Правка `Preferences`: пустой каталог (создание), существующий файл с чужими ключами (сохраняются), повреждённый JSON (копия и сброс), удаление `browser.window_placement`.
- Таблица `validate` из §6.8: каждая строка — отдельный тест.
- Разбор `apostate:` с префиксом лога Chromium и без; выбор первой строки.
- Разбор и сравнение предпросмотра на выводах, снятых на M0 (фикстуры).
- `--fingerprint-noise` не появляется без политики шума; никогда не появляется со значением.
- Персона ОС хоста по умолчанию: есть `--fingerprint-gpu-host`, нет `--fingerprint-anchor` и `--fingerprint-noise`; экран по умолчанию — `--fingerprint-screen-width/height` с размером монитора в CSS px (монитор 150 %).
- Зашифрованный профиль, `SealedDisk` и `SealedMemory`: все пути в плане внутри `ProfilePaths::root` (`work\`); `TMP` и `TEMP` на `work\tmp\`; `download.default_directory` и `savefile.default_directory` на `work\downloads\`; `--disk-cache-size` только у `SealedMemory`. Незашифрованный постоянный профиль: окружение без `TMP`/`TEMP` из плана; у одноразового они указывают в его папку, `tmp\`; у обоих `download.default_directory` и `savefile.default_directory` на `profiles\<dir_name>\downloads\`, в том числе поверх прежнего значения внутри `work\`. `--disk-cache-dir` не появляется никогда.
- `os_crypt` в `Local State` после `PatchJson` не изменён.

**Адаптер Camoucat**
- Нарезка `camou_env`: пустая строка; длина ровно 2047, 2048, 4094; не-ASCII символы; суррогатная пара на границе куска; склейка кусков возвращает исходный JSON.
- `CAMOU_PREFS`: экранирование не-ASCII в `\uXXXX`; отказ на float.
- Чистка окружения: унаследованные `CAMOU_CONFIG_7`, `MOZ_HEADLESS`, `http_proxy` удаляются.
- Золотой `user.js` для маршрута с UDP, без UDP, с IPv6 и без, обычного и управляемого режима, незашифрованного профиля и зашифрованного на диске и в памяти (кэш, загрузки в `ProfilePaths::downloads` у каждого, `browser.taskbar.lists.enabled`).
- Окружение зашифрованного профиля: `TMP`, `TEMP`, `MOZ_CRASHREPORTER_NO_REPORT` и три каталога `MOZ_CRASHREPORTER_*` на `work\tmp\…`; у незашифрованного постоянного профиля их нет, а унаследованные из окружения приложения вычищает §7.4.
- Правка `prefs.js`: удаляются только нужные ключи, неразобранные строки сохраняются, в управляемом режиме удаляется `browser.startup.page`; `browser.cache.disk.parent_directory` удаляется всегда; ключи загрузок `EditPrefsJs` не трогает (их задаёт `user.js`, §7.6).

**Исключения из архива**
- `seal_excludes` обоих движков совпадает со списками 09 §6.1 и §6.2 (золотой тест); шаблон `Default\Storage\ext\*\*\GPUCache` находит вложенные кэши; регистр не важен; пути из 09 §6.3 (`Service Worker\CacheStorage`, `ScriptCache`, `storage\default\*\cache\`, IndexedDB, cookies) в набор не попадают.
- Правка `xulstore.json`: удаляются только атрибуты геометрии главного окна.
- Проверка по `properties.json` beta.43 (фикстура): неизвестный ключ, удалённый ключ, неверный тип, `voices` без поля, слишком большой JSON.
- Маркеры: строка про невалидный JSON до готовности убивает процесс, после готовности игнорируется.

**Исполнитель и жизненный цикл** (подставной движок)
- Тестовый бинарник `fake-engine` в workspace (только для тестов) умеет по аргументам: напечатать `apostate: …` и выйти с 1; напечатать строку готовности Juggler; ответить по fd 3 и 4; открыть окно и не реагировать на `WM_CLOSE`; упасть с заданным кодом; породить дочерний процесс.
- Проверяется: готовность по окну, строке и пингу; таймаут готовности; классификация выходов по таблице §10.7; мягкая остановка; принудительная после 10 с; дочерние процессы убиваются вместе с job; наследуются только перечисленные HANDLE (второй параллельный запуск не видит pipe первого); подхват по записи состояния (живой, мёртвый, PID переиспользован другим процессом); очередь не больше 4 одновременных запусков; проверка «профиль занят»; дочерний процесс, переживший главный, завершается через 10 с, и только потом приходит событие «job пуст».

**Окно**
- Таблица §9.2 на наборах мониторов (один, два с разным масштабом, отключённый монитор); подбор разрешения §9.3.

**Смоук-тесты на Windows в CI** (реальные движки, закреплённые версии из кэша CI)
- Установка из индекса с проверкой хэшей и пробным запуском.
- Запуск обоих движков в обычном и управляемом режиме через тестовый SOCKS5-сервер; страница загружается; все TCP-соединения процессов job идут только на `127.0.0.1:<порт>` (проверка таблицы соединений по PID).
- Kill-switch: тестовый SOCKS5 остановлен — страница не грузится, соединений мимо порта нет.
- WebRTC: локальный STUN через UDP ASSOCIATE тестового сервера; srflx равен «IP выхода» тестового сервера; без UDP кандидатов нет.
- Остановка: мягкая в обоих режимах укладывается в 10 с.
- Зашифрованный профиль на обоих движках: запуск из `work\` (папка с DACL только пользователя), остановка, событие «job пуст»; после остановки вне `work\` нет файлов профиля (запечатывание и открытие проверяют тесты 09).
- Отказ AliasMode на заведомо неверном значении (`--fingerprint-hardware-concurrency=99999`): видим `ConfigRejected` с причиной.

**Вручную перед каждым релизом движка**: стенд детекта (гл. док §18) и проверка Smart App Control на чистой виртуальной машине Windows 11 в трёх состояниях SAC.

---

## 16. Открытые вопросы

1. **Права на логотипы AliasMode и Camoucat** (00 G25). Решено в главном документе §14: логотип Camoucat показывается сразу, файл без изменений, со строкой об авторстве и «HiddenPool не связан с …» в «О программе» и `THIRD_PARTY_NOTICES`; у AliasMode своего логотипа нет (файлы в его репозитории — знак Apostate), поэтому название и наш нейтральный знак типа. Файлы логотипов лежат в `assets/logos/` вместе с лицензиями (07-ui §18); где движок показывается — §12.
2. **Перенос папки движков.** Решено в главном документе §13: папку движков с внешними программами можно перенести на другой диск (§5.14).
3. **Кто и где хранит ключ подписи индекса.** Процесс: сборщик в CI, подпись человеком офлайн, два ключа во встроенном списке. Нужно решение владельца, у кого секретные ключи и как их резервировать.
4. **Движок по умолчанию.** Спецификация выбрала AliasMode при первом создании профиля. Владелец может предпочесть Camoucat: по независимому бенчмарку (undetectedlabs) у него лучшие цифры обхода, а у AliasMode независимых замеров нет.
