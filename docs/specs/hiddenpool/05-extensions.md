# HiddenPool: расширения и группы расширений

Статус: черновик спецификации области. Дата: 2026-12-13. Главный документ: [../2026-12-13-hiddenpool-design.md](../2026-12-13-hiddenpool-design.md) (§6.1, §7, §11, §12, §13.1, §14, §16, §17 M0, §18). При расхождении верен главный документ. Все вопросы этой спецификации к главному документу в нём решены (раздел «Вопросы к главному документу»).

## Зачем этот документ

Здесь описано всё, что нужно для этапа M6 «Расширения»: библиотека расширений и её файлы на диске, загрузка из Chrome Web Store и addons.mozilla.org с проверкой подписи и хэша, импорт файлов и папок, разбор манифеста и проверка совместимости с движком, группы расширений и правила, по которым из групп получается набор расширений профиля, установка в профиль AliasMode и Camoucat, хранение данных расширений, обновления с подтверждением новых прав, откат и закрепление версий. Отдельно описаны все пути отказа и всё, что видит пользователь. Инженер должен суметь спланировать и сделать M6 по этому документу без вопросов.

Связанные спецификации: [01-architecture](01-architecture.md) (шина команд, файл состояния), [02-engines](02-engines.md) (адаптеры движков, `user.js`, флаги AliasMode, индекс движков), [03-network](03-network.md) (трафик приложения через маршрут), [06-mcp-automation](06-mcp-automation.md) (реестр инструментов MCP, CDP-клиент, подтверждения), [07-ui](07-ui.md) (экраны, их раскладка и тексты: экран «Расширения» §5, раздел профиля §3.9.6, логотипы §18; компоненты), [08-storage-packaging](08-storage-packaging.md) (пути, SQLite, экспорт профиля), [09-profile-encryption](09-profile-encryption.md) (шифрование профилей: рабочая копия, зашифрованный блок настроек, ссылки заблокированных профилей; единственный владелец деталей шифрования, здесь только то, что касается расширений, со ссылками на его разделы). Если имена путей или команд там окажутся другими, меняются только константы, а не правила этого документа.

Источники фактов: 06-extensions-mcp-automation (основной), 03-camoufox-integration §3.8, §7.4, 02-chromium-engine §8, §11.4, 00-gaps C17 и раздел 4.

**Что есть в M6 (решения исполнителя, проверено на настоящих браузерах своим расширением 22.12.2026).** Там, где ниже написано иначе, верен этот абзац.

- **Библиотека.** Одна запись — для одного браузера. Источники: ссылка, ID или slug из обоих магазинов, файл `.crx`, `.xpi`, `.zip`, папка. Добавление сразу, без предпросмотра: в библиотеке расширение ничего не делает, а его права видны в панели. Пакет из Chrome Web Store принимается только с подписью магазина (CRX3), из Mozilla — с хэшем из каталога. Файл `.crx` с подписью магазина считается расширением из магазина и обновляется.
- **ID.** У пакета с подписью ID тот же, что в магазине: ключ записывается в манифест один раз, при добавлении. Пакет без ключа получает случайный ключ и держит его.
- **Право `proxy`.** Такое расширение в библиотеку не попадает. Если человек поставил его сам внутри браузера, запуск останавливается с вопросом (`LaunchProblem::ForeignExtensions`). Для Camoucat смотрятся не его списки, а сами пакеты в `browser\extensions` и `extensions\staged`: спрашиваем и о том, кому нужен `experiment_apis`, и о том, что не читается однозначно. Для AliasMode — записи в `Secure Preferences` и `Preferences`, в том числе уже поставленный расширением прокси (`preferences.proxy`): он действует и тогда, когда файлов расширения нет. Ответ «Убрать и открыть» удаляет пакет или запись.
- **Пакет Firefox из файла** собирается заново из проверенных файлов, без подписи. Как пришёл, остаётся только пакет с хэшем из каталога Mozilla.
- **Профиль.** Хранит `Chosen`: наборы, добавленные и убранные. Человек видит одни галочки, и каждая действует сразу. Расширение, которое не подходит версии браузера, не отмечается, а строка говорит почему.
- **Хранение.** Одна версия и, если она ждёт согласия, следующая. Отката и закрепления нет: старая версия часто не понимает данных новой. Копии в профиле — жёсткие ссылки, где диск их умеет; открытый профиль изменений не замечает до следующего запуска. Если файлов расширения нет ни в библиотеке, ни в профиле, запуск останавливается и называет его (`LaunchProblem::NoExtension`).
- **Обновления.** Через 2 минуты после старта, потом раз в 12 часов и по кнопке. Версия без новых прав ставится сама, с новыми ждёт «Разрешить и обновить». Отказ магазина целиком (сеть, 5xx) ничего не говорит о расширениях и на них не записывается; по кнопке человек видит ошибку.
- **Проверка отпечатка** открывает браузер без расширений профиля.
- **Не проверено:** настоящие пакеты из Chrome Web Store и addons.mozilla.org.

## 1. Объём

**Входит в v1**
- Библиотека расширений: добавление из Chrome Web Store (CWS) по ссылке или ID, из addons.mozilla.org (AMO) по ссылке, slug или GUID, из локального файла (`.crx`, `.xpi`, `.zip`) и из папки.
- Готовые расширения: список внутри программы, добавление одним нажатием (раздел 5.7).
- Группы расширений. У профиля несколько групп, отдельные добавления и исключения.
- Установка в профиль: AliasMode через `--load-extension` с копиями на профиль, Camoucat через XPI в папке профиля.
- Обновления из CWS и AMO по расписанию и по кнопке, подтверждение новых прав, откат, закрепление версии.
- Команды на шине ядра, через которые работают интерфейс и MCP.
- Зашифрованные профили (главный документ §13.1): назначения расширений в зашифрованном блоке настроек, ссылки заблокированных профилей на группы, расширения и версии, staging в рабочей копии (раздел 8.5).

**Не входит в v1**
- Прямые ссылки на `.crx` и `.xpi` с произвольных сайтов. Файл нужно скачать и добавить как локальный. Решение исполнителя спецификации: произвольный хост нельзя проверить так же, как CWS и AMO.
- Импорт расширений из установленных Chrome, Edge, Firefox. Главный документ выносит импорт из чужих браузеров за v1.
- Режим «уникальный ID расширения на профиль». Главный документ требует ID как в магазине (§11). См. «Открытые вопросы».
- Темы, словари и языковые пакеты Firefox (`type` в AMO не `extension`).
- Адаптер Fury и его `--disable-extensions-except` (00-gaps C17): Fury вне v1, правила для него войдут в его спецификацию.

## 2. Термины

| Термин | Значение |
|---|---|
| Расширение (запись библиотеки) | Одна запись в библиотеке: источник, набор версий, текущая версия, политика обновлений |
| Версия | Конкретный проверенный пакет расширения в хранилище: исходный файл и распакованное содержимое |
| Текущая версия | Версия, которую получают все незакреплённые назначения |
| Семейство движков | `Chromium` (AliasMode) или `Firefox` (Camoucat) |
| Chrome ID | 32 символа `a–p`, производное от открытого ключа расширения |
| Gecko ID | ID расширения Firefox: `browser_specific_settings.gecko.id` (в старых манифестах `applications.gecko.id`) |
| Ключ разработчика | Открытый ключ разработчика расширения: ключ того подтверждения подписи в CRX3, из которого получается `crx_id`. Он же поле `key` в `manifest.json` (главный документ §11). Это не ключ магазина: тот у всех расширений один, и с ним ID всех расширений совпали бы |
| Подпись магазина | Отдельное подтверждение подписи в CRX3, сделанное ключом CWS (хэш ключа равен константе `kPublisherKeyHash` из Chromium; «publisher» в коде Chromium означает сам магазин). Только проверяется (5.3, шаг 7), в `manifest.json` не пишется никогда |
| Набор профиля | Итоговый список расширений, который ставится в профиль при запуске (раздел 8) |
| Staging | Каталог профиля с распакованными копиями расширений для `--load-extension` |

## 3. Модель данных

### 3.1 Типы `hp-domain`

Типы без ввода-вывода. Инварианты проверяются в конструкторах (`TryFrom`/`new` возвращают ошибку домена), поэтому невалидное значение нельзя создать.

```rust
pub struct ExtensionId(Uuid);              // наш ID записи библиотеки
pub struct ExtensionVersionId(Uuid);
pub struct ExtensionGroupId(Uuid);

pub enum EngineFamily { Chromium, Firefox }
pub struct EngineTargets(/* непустое множество EngineFamily */);

pub struct ChromeExtId([u8; 16]);          // показывается как 32 символа a–p
pub struct GeckoId(String);                // {UUID} или строка вида local@domain

pub enum ExtensionSource {
    ChromeWebStore,                         // ID = chrome_id записи
    Amo { addon_id: u64, slug: String },    // ID = gecko_id записи
    LocalFile { file_name: String },
    LocalFolder { path: PathBuf },          // путь запоминается для «Обновить из папки»
}

pub struct Extension {
    pub id: ExtensionId,
    pub source: ExtensionSource,
    pub targets: EngineTargets,
    pub chrome_id: Option<ChromeExtId>,     // есть, если targets содержит Chromium
    pub public_key: Option<Vec<u8>>,        // SPKI DER ключа разработчика, вписывается в manifest.json как key
    pub gecko_id: Option<GeckoId>,          // есть, если targets содержит Firefox
    pub current_version: ExtensionVersionId,
    pub update_policy: UpdatePolicy,
    pub created_at: Timestamp,
}

pub enum UpdatePolicy { Auto, Ask, Off }    // по умолчанию Auto для CWS и AMO, Off для локальных

pub struct ExtensionVersion {
    pub id: ExtensionVersionId,
    pub extension_id: ExtensionId,
    pub version: ExtVersion,                // строка из манифеста + разобранная форма для сравнения
    pub manifest_version: ManifestVersion,  // V2 | V3
    pub names: LocalizedText,               // имя по языкам: ru, en, default_locale
    pub descriptions: LocalizedText,
    pub icon: Option<RelPath>,              // путь внутри unpacked/
    pub permissions: PermissionSet,         // раздел 6.3
    pub compat: CompatInfo,                 // раздел 6.4
    pub notes: Vec<VersionNote>,            // предупреждения анализа (раздел 6.5)
    pub package: PackageInfo,               // вид (crx3|xpi|zip), sha256 файла, sha256 дерева, размер, число файлов
    pub verification: Verification,
    pub modified_by_import: bool,           // true, если мы вписали gecko id и пересобрали XPI
    pub status: VersionStatus,              // Ready | Corrupted
    pub added_at: Timestamp,
}

pub enum Verification { CwsPublisher, DeveloperSignature, AmoHash, None }

pub struct ExtensionGroup {
    pub id: ExtensionGroupId,
    pub name: GroupName,                    // 1–64 символа после обрезки пробелов, уникально без учёта регистра
    pub color: GroupColor,                  // та же ограниченная палитра, что у групп профилей
    pub position: u32,
    pub items: Vec<GroupItem>,              // порядок важен, extension_id не повторяется
}

pub struct GroupItem { pub extension_id: ExtensionId, pub pinned: Option<ExtensionVersionId> }

pub struct ProfileExtensions {
    pub groups: Vec<ExtensionGroupId>,      // порядок важен, без повторов
    pub additions: Vec<GroupItem>,          // отдельные добавления, с необязательным закреплением
    pub exclusions: Vec<ExtensionId>,       // пересечение с additions запрещено
}
```

Инварианты:
- CWS: `targets == {Chromium}`, `chrome_id` и `public_key` заданы. AMO: `targets == {Firefox}`, `gecko_id` задан.
- `chrome_id == ChromeExtId::from_public_key(public_key)`.
- Закреплённая версия (`pinned`) принадлежит тому же расширению.
- У всех версий одного расширения одинаковые `chrome_id` и `gecko_id`. Пакет с другим ID не может стать новой версией этой записи.
- `chrome_id` и `gecko_id` уникальны во всей библиотеке (без удалённых записей). Поэтому в наборе профиля не бывает двух расширений с одним ID браузера.

Перевод `ChromeExtId` в строку: 16 байт в шестнадцатеричном виде, каждая цифра `0–f` заменяется буквой `a–p` (`0→a`, …, `f→p`). Из ключа: `ChromeExtId = SHA-256(SPKI DER)[0..16]`.

`GeckoId` проверяется регулярным выражением без учёта регистра: `^\{[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\}$` или `^[a-z0-9._-]*@[a-z0-9._-]+$`, длина до 255.

### 3.2 Таблицы SQLite (`hp-store`)

Миграция `NNNN_extensions.sql`, номер выдаёт `hp-store`. Таблицы следуют соглашениям схемы 08-storage-packaging §2.3: `STRICT`, UUID строкой с проверкой длины, логические значения `0/1`, JSON с `json_valid`, уникальность имён через `name_key`, каждая колонка `profile_id` ссылается на `profile(id) ON DELETE CASCADE`. Запись идёт только через актор хранилища. Операции над несколькими строками (удаление группы, массовое назначение) выполняются одной транзакцией.

```sql
CREATE TABLE extension (
  id                 TEXT PRIMARY KEY CHECK (length(id) = 36),
  source_kind        TEXT NOT NULL CHECK (source_kind IN ('cws','amo','file','folder')),
  amo_addon_id       INTEGER,
  amo_slug           TEXT,
  local_origin       TEXT,              -- имя файла или путь папки
  targets            INTEGER NOT NULL CHECK (targets IN (1,2,3)),  -- 1 Chromium, 2 Firefox
  chrome_id          TEXT,
  public_key         BLOB,
  gecko_id           TEXT,
  current_version_id TEXT NOT NULL,
  update_policy      TEXT NOT NULL CHECK (update_policy IN ('auto','ask','off')),
  created_at         INTEGER NOT NULL,
  deleted_at         INTEGER
) STRICT;
CREATE UNIQUE INDEX extension_chrome_id ON extension(chrome_id) WHERE chrome_id IS NOT NULL AND deleted_at IS NULL;
CREATE UNIQUE INDEX extension_gecko_id  ON extension(gecko_id)  WHERE gecko_id  IS NOT NULL AND deleted_at IS NULL;

CREATE TABLE extension_version (
  id                 TEXT PRIMARY KEY CHECK (length(id) = 36),
  extension_id       TEXT NOT NULL REFERENCES extension(id),
  version            TEXT NOT NULL,
  manifest_version   INTEGER NOT NULL CHECK (manifest_version IN (2,3)),
  names_json         TEXT NOT NULL CHECK (json_valid(names_json)),
  descriptions_json  TEXT NOT NULL CHECK (json_valid(descriptions_json)),
  icon_path          TEXT,
  permissions_json   TEXT NOT NULL CHECK (json_valid(permissions_json)),
  compat_json        TEXT NOT NULL CHECK (json_valid(compat_json)),
  notes_json         TEXT NOT NULL CHECK (json_valid(notes_json)),
  json_schema        INTEGER NOT NULL,  -- версия формы JSON-колонок (08 §2.3)
  package_kind       TEXT NOT NULL CHECK (package_kind IN ('crx3','xpi','zip')),
  package_sha256     TEXT NOT NULL,
  tree_sha256        TEXT NOT NULL,
  unpacked_size      INTEGER NOT NULL,
  file_count         INTEGER NOT NULL,
  verification       TEXT NOT NULL CHECK (verification IN ('cws_publisher','developer_signature','amo_hash','none')),
  modified_by_import INTEGER NOT NULL CHECK (modified_by_import IN (0,1)),
  status             TEXT NOT NULL CHECK (status IN ('ready','corrupted')),
  added_at           INTEGER NOT NULL,
  UNIQUE (extension_id, version)
) STRICT;

CREATE TABLE extension_update (
  extension_id          TEXT PRIMARY KEY REFERENCES extension(id),
  state                 TEXT NOT NULL,     -- раздел 10.4
  candidate_version     TEXT,
  candidate_version_id  TEXT,              -- скачанная и проверенная версия, ещё не текущая
  added_permissions_json TEXT CHECK (added_permissions_json IS NULL OR json_valid(added_permissions_json)),
  reason                TEXT,
  last_checked_at       INTEGER,
  last_error            TEXT,
  declined_version      TEXT
) STRICT;

CREATE TABLE extension_group (
  id TEXT PRIMARY KEY CHECK (length(id) = 36),
  name TEXT NOT NULL,
  name_key TEXT NOT NULL UNIQUE,           -- имя после NFC и to_lowercase (08 §2.3); COLLATE NOCASE не годится для кириллицы
  color TEXT NOT NULL,
  position INTEGER NOT NULL, created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE extension_group_item (
  group_id TEXT NOT NULL REFERENCES extension_group(id) ON DELETE CASCADE,
  extension_id TEXT NOT NULL REFERENCES extension(id),
  position INTEGER NOT NULL,
  pinned_version_id TEXT REFERENCES extension_version(id),
  PRIMARY KEY (group_id, extension_id)
) STRICT;

CREATE TABLE profile_extension_group (
  profile_id TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  group_id TEXT NOT NULL REFERENCES extension_group(id) ON DELETE CASCADE,
  position INTEGER NOT NULL, PRIMARY KEY (profile_id, group_id)
) STRICT;

CREATE TABLE profile_extension_item (
  profile_id TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  extension_id TEXT NOT NULL REFERENCES extension(id),
  kind TEXT NOT NULL CHECK (kind IN ('add','exclude')),
  position INTEGER NOT NULL,
  pinned_version_id TEXT REFERENCES extension_version(id),
  PRIMARY KEY (profile_id, extension_id)
) STRICT;
```

Удаление расширения из библиотеки ставит `deleted_at` и в той же транзакции удаляет его строки из `extension_group_item` и `profile_extension_item`. Файлы удаляет сборщик (раздел 4.3).

У зашифрованного профиля (`profile.sealed = 1`) строк в `profile_extension_group` и `profile_extension_item` нет: его назначения лежат в зашифрованном блоке настроек (09 §5.1, §5.2), форма описана в 8.5. Строки появляются при снятии шифрования и удаляются при его установке (09 §10.1, §10.4). Таблицы библиотеки (`extension`, `extension_version`, `extension_update`, `extension_group`, `extension_group_item`) общие и не шифруются: шифруется только то, какие группы и расширения назначены профилю (главный документ §13.1).

## 4. Хранилище на диске

### 4.1 Раскладка

Корень данных на Windows `%LOCALAPPDATA%\HiddenPool` (local root, главный документ §13), в портативном режиме `<папка exe>\data` (08-storage-packaging §1.3).

```
<data>\extensions\
  store\
    <extension_uuid>\
      <version_uuid>\
        package.crx | package.xpi | package.zip   исходный проверенный пакет, не меняется
        unpacked\                                 распакованное содержимое, не меняется
        .complete                                 маркер: sha256 дерева, пишется последним
  tmp\
    <random>\                                     загрузки и распаковка в процессе

<profiles_root>\<dir_name>\   profile.dir_name, по умолчанию = id профиля (08-storage-packaging §2.4)
  browser\                    user-data-dir AliasMode или -profile Camoucat (02-engines)
    extensions\<gecko_id>.xpi Camoucat: XPI, разложенные нами
  ext\<chrome_id>\            AliasMode: staging, одна папка на расширение
  ext-state.json              что разложено нами в этот профиль

<profiles_root>\<dir_name>\work\   зашифрованный профиль, пока он открыт (09 §4.2)
  browser\extensions\<gecko_id>.xpi    идёт в архив вместе с browser\
  ext\<chrome_id>\                     в архив не идёт, собирается заново после открытия (9.2)
  ext-state.json                       идёт в архив
```

- Пути профиля `hp-extensions` получает из `ProfilePaths` (09 §14.4) и сам их не собирает. У зашифрованного профиля корень `ProfilePaths` — `work\` (в режиме «в памяти» — точка монтирования тома, в том числе запасная `<local root>\mnt\<profile_id>\`, 09 §8.3). Вне `sealed\` и `work*\` у зашифрованного профиля нет ни одного файла (09 §4.2), поэтому `ext\` и `ext-state.json` рядом с `work\` не пишутся никогда.
- Для папки, добавленной как источник, `package.zip` собирает приложение: файлы в порядке сортировки путей, метки времени обнулены, поэтому одинаковая папка даёт одинаковый `package_sha256`.
- `unpacked\` хранится у всех версий, в том числе у Firefox: из него читаются иконки, манифест и права.
- Почему хранится исходный пакет: CWS отдаёт только последнюю версию, поэтому повреждённую старую версию можно восстановить только из своего пакета (раздел 11).
- Дерево хэшируется так: `sha256` от конкатенации строк `<относительный путь с /, UTF-8>\0<sha256 файла hex>\n` в порядке сортировки путей по байтам.

### 4.2 Атомарная запись

1. Загрузка и распаковка идут в `tmp\<random>\`.
2. После всех проверок папка версии переносится в `store\<ext>\<ver>\` одним `rename` (один том, поэтому атомарно).
3. Последним пишется `.complete` с `tree_sha256`.
4. Только потом `hp-core` пишет строку в SQLite.

Если приложение упало между шагами, при следующем старте:
- `tmp\` очищается целиком;
- папка версии без `.complete` удаляется;
- папка версии без строки в базе удаляется;
- строка в базе без папки версии или без `.complete` получает `status = corrupted`, дальше работает восстановление из раздела 11.

### 4.3 Сборщик старых версий

Хранятся: текущая версия, две предыдущие, все закреплённые где-либо версии (у разблокированного зашифрованного профиля закрепления берутся из его блока настроек в памяти), кандидат обновления и все версии, которые сейчас используются запущенными профилями (по `applied_extensions` в файле состояния, раздел 9.1). Остальные удаляются при старте приложения, после каждого применения обновления и по кнопке «Удалить неиспользуемые версии». Файлы удалённой записи библиотеки удаляются, когда ни один запущенный профиль её не использует.

Запущенным браузерам удаление не мешает: в staging лежат жёсткие ссылки или копии, а не ссылки на папку хранилища.

**Заблокированные профили.** Закрепления версий в добавлениях зашифрованного профиля лежат в его зашифрованном блоке (8.5); пока профиль заблокирован, сборщик их не видит. Открытый список таких версий раскрыл бы, какими расширениями пользуется профиль: главный документ §7 разрешает открытый список только для версий движков. Поэтому, пока есть хотя бы один заблокированный зашифрованный профиль (в том числе в корзине и подхваченный после сбоя с живым `memfs`, 09 §7.5), автоматическая уборка версии живых записей вне набора хранения не удаляет. Она по-прежнему чистит `tmp\`, недописанные папки (4.2) и файлы удалённых записей. Полная уборка идёт, когда в сеансе разблокированы все зашифрованные профили: то же правило, что у `sealed_engine_pin` (09 §5.3). Решение исполнителя спецификации: версии расширений занимают мегабайты, отложить их удаление дешевле, чем сломать закрепление. Кнопка «Удалить неиспользуемые версии» работает всегда, но при заблокированных профилях предупреждает (8.4, раздел 12 п. 6).

## 5. Источники

### 5.1 Разбор ввода

Одно поле принимает всё. Пробелы по краям обрезаются, `http://` поднимается до `https://`, хосты сравниваются без учёта регистра. Правила применяются по порядку, первое совпавшее побеждает.

| Ввод | Пример | Результат |
|---|---|---|
| Путь к существующему файлу `.crx`, `.xpi`, `.zip` | `D:\ext\wallet.crx` | Локальный файл |
| Путь к существующей папке с `manifest.json` в корне | `D:\ext\my-ext` | Локальная папка |
| URL `chromewebstore.google.com/detail/...` или `chrome.google.com/webstore/detail/...` | `https://chromewebstore.google.com/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh` | CWS: ID из последнего сегмента пути, совпадающего с `^[a-p]{32}$` |
| Ровно 32 символа `a–p` | `ddkjiahejlhfcafbddmgiahcphecmpfh` | CWS ID |
| URL `addons.mozilla.org/[<язык>/]firefox/addon/<x>/...` | `https://addons.mozilla.org/ru/firefox/addon/ublock-origin/` | AMO по `<x>` |
| Совпадает с правилом `GeckoId` | `uBlock0@raymondhill.net` | AMO по GUID |
| Целое число | `607454` | AMO по числовому ID |
| Строка без пробелов и символов `/?#`, до 100 символов | `ublock-origin` | AMO по slug |
| URL другого хоста | | Ошибка `UnsupportedUrl` |
| Остальное | | Ошибка `UnrecognizedInput` |

Перетаскивание файла или папки на экран «Расширения» и кнопки «Выбрать файл…», «Выбрать папку…» сразу дают локальный источник без разбора строки.

### 5.2 Сетевые правила для CWS и AMO

- Трафик идёт по настройке «трафик приложения» из главного документа §9: по умолчанию напрямую, по выбору через маршрут. Через маршрут профиля загрузки не идут никогда: загрузка расширения не связана с конкретным профилем и не должна связывать профили.
- HTTP-клиент: `reqwest` 0.13.5 с rustls. Клиент создаёт `hp-core` под текущую настройку трафика и передаёт в `hp-extensions` явно.
- Автоматические редиректы выключены. `hp-extensions` проходит до 5 редиректов сам и пускает только HTTPS на разрешённые хосты:
  - CWS: `clients2.google.com`, `clients2.googleusercontent.com`, любые `*.googleusercontent.com`, `*.google.com`;
  - AMO: `addons.mozilla.org`, `*.mozilla.org`, `*.mozilla.net`.
- Заголовок `User-Agent` без имени приложения. Решение исполнителя спецификации: запрос из реального IP с именем антидетект-оболочки сообщал бы магазину лишнее. Шаблоны для Windows (на других ОС меняется только часть в скобках):
  - CWS: `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/<major>.0.0.0 Safari/537.36`, `<major>` из той же версии Chromium, что `prodversion`;
  - AMO: `Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:<ff>) Gecko/20100101 Firefox/<ff>`, `<ff>` из версии Firefox установленной сборки Camoucat (`159.0`).
- Таймауты: соединение 10 с, ответ API 30 с, загрузка файла без ограничения общего времени, но с обрывом при простое дольше 30 с.
- Повторы: при сетевой ошибке, 5xx и 429 до 3 попыток с паузами 2, 8 и 30 с; `Retry-After` учитывается, но не дольше 60 с. 4xx кроме 429 не повторяются.
- Одновременно не больше 4 загрузок на всё приложение. Две загрузки одного и того же Chrome ID или Gecko ID склеиваются в одну.
- Перед загрузкой проверяется свободное место: нужно `max(4 × ожидаемый размер, 512 МиБ)` на томе `<data>`.

### 5.3 Chrome Web Store

**Скачивание при добавлении.** Запрос (проверен в исследовании 06 на 2026-12-13):

```
https://clients2.google.com/service/update2/crx?response=redirect&acceptformat=crx3&prodversion=<chromium>&x=id%3D<ID>%26installsource%3Dondemand%26uc
```

- `<chromium>`: версия Chromium самой новой установленной сборки AliasMode (например, `159.0.8154.34`). Если AliasMode не установлен, берётся версия Chromium из записи AliasMode по умолчанию в нашем подписанном индексе движков (02-engines). От этой версии зависит, какую версию расширения отдаст CWS.
- Ответ 200 с CRX3 после редиректа на `clients2.googleusercontent.com/crx/blobs/...`. Ответ 204, пустое тело, 404 или HTML вместо CRX означают, что расширения нет или оно недоступно для этой версии Chromium (ошибка `CwsNotAvailable`).

**Формат CRX3** (по `components/crx_file/crx3.proto` и `crx_verifier.cc` Chromium, BSD-3; сообщения protobuf описываем сами через `#[derive(prost::Message)]` на `prost` 0.14.6, без `protoc`):

| Смещение | Содержимое |
|---|---|
| 0–3 | `Cr24` |
| 4–7 | версия формата, `u32` LE, должна быть 3 (2 означает устаревший CRX2) |
| 8–11 | длина заголовка `N`, `u32` LE |
| 12 … 12+N | `CrxFileHeader` (protobuf) |
| 12+N … конец | ZIP-архив |

```
CrxFileHeader { repeated AsymmetricKeyProof sha256_with_rsa = 2;
                repeated AsymmetricKeyProof sha256_with_ecdsa = 3;
                optional bytes verified_contents = 4;
                optional bytes signed_header_data = 10000; }
AsymmetricKeyProof { optional bytes public_key = 1; optional bytes signature = 2; }
SignedData { optional bytes crx_id = 1; }
```

**Проверка (модуль `crx3`, чистая функция без ввода-вывода):**
1. Файл не больше 128 МиБ. Магия `Cr24`, версия 3, `N ≤ 4 МиБ`, `12 + N ≤ длина файла`, архив начинается с `PK\x03\x04`.
2. Разобрать `CrxFileHeader`, из `signed_header_data` разобрать `SignedData`. `crx_id` ровно 16 байт.
3. Подписываемое сообщение: `"CRX3 SignedData\x00"` + `u32 LE(len(signed_header_data))` + `signed_header_data` + весь ZIP.
4. Проверить **каждое** подтверждение. `sha256_with_rsa`: RSA PKCS#1 v1.5 с SHA-256 (`rsa` 0.10.0, `sha2` 0.11.3), ключ в SPKI DER. `sha256_with_ecdsa`: ECDSA P-256 с SHA-256, подпись в DER (`p256` 0.14.0). Комментарий в `crx3.proto` говорит о PSS, но код Chromium проверяет PKCS#1 v1.5; верим коду и закрепляем это тестом на реальном CRX. Хотя бы одна неверная подпись означает отказ, как в Chromium.
5. Среди подтверждений должно быть одно, у которого `SHA-256(public_key)[0..16] == crx_id`. Его ключ становится `public_key` записи (ключ разработчика). Нет такого подтверждения: отказ. Ключ подписи магазина (шаг 7) в `public_key` не попадает никогда: его хэш не равен `crx_id`. Это закрепляет юнит-тест (раздел «Тесты»).
6. Для источника CWS: `crx_id` в виде `a–p` равен запрошенному ID. Иначе отказ `IdMismatch`.
7. Для источника CWS обязательно подтверждение подписи магазина: `SHA-256(public_key) == kPublisherKeyHash`. Значение константы берётся из `components/crx_file/crx_verifier.cc` и закрепляется тестом на реальном CRX из CWS. Нет такого подтверждения: отказ `NotSignedByStore`. Решение исполнителя спецификации: в исследовании эта проверка помечена как «строгая, по выбору»; для пакета из магазина безопаснее требовать её всегда. Проверить на спайке M0, что реальные пакеты CWS её проходят.
8. Если `SHA-256` файла известен из update check (раздел 10.2), он должен совпасть.

Готовый крейт `crx3` 2.0.1 не берём: ему месяц, 2 звезды, а своя реализация занимает около 150 строк. Решение исполнителя спецификации.

### 5.4 addons.mozilla.org

**Метаданные:** `GET https://addons.mozilla.org/api/v5/addons/addon/<slug | числовой id | guid>/` (проверено в 06 на 2026-12-13). Используем поля:

| Поле | Зачем |
|---|---|
| `id`, `slug` | запись источника |
| `guid` | Gecko ID, сверяется с манифестом |
| `type` | должен быть `extension`, иначе отказ `AmoUnsupportedType` |
| `current_version.version` | версия, сравнение при обновлении |
| `current_version.file.url` | адрес XPI |
| `current_version.file.hash` | `sha256:<hex>`; другой префикс алгоритма означает отказ |
| `current_version.file.size` | проверка места и лимита |
| `current_version.compatibility.firefox.min/max` | только для показа; решает манифест (раздел 6.4) |

Ответ 404 означает «нет на AMO». 401 и 403 означают, что дополнение скрыто или отключено. Права берутся не из API, а из `manifest.json` пакета.

**Скачивание и проверка:**
1. Скачать `file.url` с разрешёнными редиректами (раздел 5.2), не больше 128 МиБ.
2. `SHA-256` файла равен `file.hash`. Иначе отказ `HashMismatch`.
3. Распаковать (раздел 5.6), `browser_specific_settings.gecko.id` (или `applications.gecko.id`) равен `guid`. Иначе отказ `IdMismatch`.
4. Подпись XPI (каталог `META-INF`) сами не проверяем. Якорь доверия здесь хэш из API AMO, полученный по HTTPS. `verification = AmoHash`.

### 5.5 Локальный файл и папка

| Вид | Что делаем | `verification` |
|---|---|---|
| `.crx` | Шаги 1–5 из 5.3. CRX2 отклоняется с понятной ошибкой. Если есть действительная подпись магазина, запись становится источником CWS с этим ID и дальше обновляется из CWS | `CwsPublisher` или `DeveloperSignature` |
| `.xpi` | Распаковка, разбор манифеста. Если Gecko ID есть, делаем `GET` в AMO по GUID: если `file.hash` текущей версии AMO совпал с хэшем файла, запись становится источником AMO. Сбой сети здесь не ошибка, запись остаётся локальной | `AmoHash` или `None` |
| `.zip` | Распаковка, разбор манифеста, определение движков (раздел 6.4) | `None` |
| Папка | Копируется в хранилище (не ссылается на место), из неё собирается `package.zip` | `None` |

Решение исполнителя спецификации: папка копируется, а не читается на месте. Хранилище и staging опираются на неизменные файлы и хэш дерева; папка, которая меняется под запущенным браузером, ломает и то и другое. Чтобы взять новые файлы, есть действие «Обновить из папки»: повторный импорт как новой версии.

**ID для локальных пакетов:**
- Chromium, в манифесте есть `key`: base64 декодируется в SPKI DER, из него `chrome_id`. Неразборчивый base64 означает отказ `BadManifestKey`.
- Chromium, `key` нет и это не CRX: при импорте генерируется ключ RSA-2048 (`rsa` 0.10.0), хранится только открытая часть. ID постоянный на любой машине и в любом профиле, а при экспорте библиотеки переносится вместе с записью.
- Firefox, Gecko ID нет: генерируется `{UUID}`, вписывается в `browser_specific_settings.gecko.id`, пакет пересобирается в XPI, `modified_by_import = true`. Если пакет был подписан, подпись теряется; Camoucat с `xpinstall.signatures.required=false` его всё равно ставит, а в `about:addons` он помечен как непроверенный (страницам это не видно).

### 5.6 Распаковка и лимиты

Крейт `zip` 9.9.0. Каждый архив проходит одни и те же проверки, при любой ошибке пакет отклоняется целиком (`UnsafeArchive` с причиной):

| Проверка | Правило |
|---|---|
| Путь записи | Относительный, без `..`, без корня диска и `\\?\`, без `:`; разделитель `\` приводится к `/` |
| Символические ссылки | Запрещены |
| Совпадение имён | Два пути, равные без учёта регистра, запрещены (на Windows один перезапишет другой) |
| Зарезервированные имена Windows | `CON`, `PRN`, `AUX`, `NUL`, `COM1–9`, `LPT1–9` с любым расширением запрещены |
| Длина пути внутри архива | до 200 символов (вместе с нашим префиксом укладываемся в ограничения Windows и Chromium) |
| Число файлов | до 20 000 |
| Распакованный объём | до 512 МиБ суммарно |
| Сжатие | запись больше 10 МиБ со степенью сжатия выше 200 отклоняется (zip-бомба) |
| Корень | `manifest.json` в корне. Если корень архива состоит из одной папки, а `manifest.json` лежит в ней, эта папка снимается |
| `manifest.json` | до 1 МиБ, UTF-8, BOM снимается |

Лимиты 128 МиБ, 512 МиБ, 20 000 файлов, 200 символов и степень сжатия 200 выбраны исполнителем спецификации: реальные расширения на порядки меньше, а лимиты защищают от бомб и опечаток.

### 5.7 Готовые расширения

Список `index/extensions.json` вкомпилирован в программу, как `index/engine-index.json`, и меняется только вместе с ней. Отдельно он не скачивается.

- **Запись:** `id`, `name`, `category` (`ads`, `passwords`, `cookies`, `appearance`, `tools`), `about` и `notice` на `en` и `ru`, `license` (SPDX), `home` и источник для каждого семейства браузеров: `chromium`, `firefox` или оба.
- **`package`:** релиз автора на GitHub: `version`, `url`, `size`, `sha256`, `browser_id`. Размер и хэш сверяются до распаковки. Не совпали: отказ `extension_signature`, на диск ничего не попадает.
- **`key`:** для пакета Chromium без своего ключа. Он один у всех пользователей, поэтому ID расширения не выделяет человека среди других. `store_id`: ID того же расширения в CWS.
- **`store`:** ID в CWS или slug в AMO. Дальше путь тот же, что в 5.3 и 5.4, со всеми их проверками.
- **Условия для списка:** свободная лицензия, пакет от автора или из магазина, нет известных уязвимостей, пакет запускается в нашем браузере. Если сайт может заметить расширение, об этом говорит `notice`. Чужих логотипов в программе нет, картинка берётся из пакета после добавления.
- **Одна карточка:** если то же расширение уже есть из магазина, оно остаётся, второе не появляется, и наоборот. Файл с компьютера под тем же ID заменяется проверенным пакетом: под чужим ID в файле может быть что угодно. Обратно нельзя: файл не занимает место расширения из магазина или списка (`extension_known`), а файл от агента не занимает и место другого файла. Повторное добавление с новыми правами ждёт согласия, как обновление.
- **Отказ одного браузера** не отменяет добавление для другого, ответ перечисляет и то и другое.
- **Обновления:** новую версию приносит новая версия программы. Обычная проверка обновлений (раздел 10) сравнивает карточку со списком и берёт пакет оттуда. Новые права ждут согласия, как у всех. Записи больше нет в списке: `not_found`, расширение продолжает работать.

## 6. Манифест и совместимость

### 6.1 Разбор

Манифест читается парсером JSON с комментариями и висящими запятыми (`jsonc-parser` 0.34.2), потому что оба браузера такие манифесты принимают. Если манифест приходится менять (вписать `key` или Gecko ID), он записывается обычным JSON через `serde_json`; комментарии при этом теряются, на работу это не влияет.

| Поле | Используем для |
|---|---|
| `manifest_version` | 2 или 3, иначе отказ |
| `name`, `description`, `default_locale` | показ; `__MSG_*__` разворачиваются из `_locales` |
| `version`, `version_name` | версия и подпись версии |
| `icons`, `action.default_icon`, `browser_action.default_icon`, `page_action.default_icon` | иконка |
| `permissions`, `optional_permissions`, `host_permissions`, `optional_host_permissions`, `content_scripts[].matches` | права (6.3) |
| `background.service_worker`, `background.scripts`, `background.page` | совместимость (6.4) |
| `minimum_chrome_version` | совместимость с версией AliasMode |
| `browser_specific_settings.gecko.{id, strict_min_version, strict_max_version}`, `applications.gecko.*` | Gecko ID и совместимость с версией Camoucat |
| `key` | Chrome ID локального пакета |
| `update_url` | не используется: обновляет только приложение |

Проверка целостности пакета при импорте (ошибка `IncompletePackage` с именем файла): существуют все файлы, на которые ссылаются `icons`, `background.*`, `content_scripts[].js/css`, `action.default_popup`, `options_page`, `options_ui.page`, `side_panel.default_path`; если есть `default_locale`, есть `_locales/<default_locale>/messages.json`; все `__MSG_*__` в имени разрешаются. Эти проверки нужны, чтобы браузер при запуске профиля не показал собственный диалог ошибки загрузки.

Только для Chromium дополнительно: `version` из 1–4 целых чисел 0–65535 через точку; в корне нет файлов и папок, имя которых начинается с `_`, кроме `_locales` и `_metadata` (Chromium отказывается загружать такие расширения).

### 6.2 Локализация и иконка

- Имя и описание: язык интерфейса (`ru` или `en`), затем `default_locale`, затем первый найденный. Ключ сообщения ищется без учёта регистра. В базе хранятся варианты для `ru`, `en` и `default_locale`.
- Иконка: из `icons` берётся наименьший размер не меньше 32 px, иначе наибольший; затем `action.default_icon`. Поддерживаются PNG, JPEG и WebP, вид определяется по первым байтам. SVG не рисуем: такой рисунок открывает любой файл и адрес, который в нём назван. Файл, который не удалось разобрать, считается отсутствующим. Что показывается без иконки, задаёт 07-ui (§3.9.6: слот иконки пуст); кружка с буквой нет никогда (правила 08).

### 6.3 Права

`PermissionSet` состоит из четырёх частей: обязательные API-права, обязательные шаблоны сайтов, необязательные API-права, необязательные шаблоны сайтов. Шаблоны сайтов собираются из `host_permissions`, из записей `permissions` в MV2, похожих на шаблон адреса, и из `content_scripts[].matches`. `<all_urls>`, `*://*/*`, а также пара `http://*/*` и `https://*/*` нормализуются в `AllSites`.

Описания прав для пользователя пишем сами (тексты Chrome не копируем):

| Право | Текст в интерфейсе | Предупреждение |
|---|---|---|
| `AllSites` | Читать и изменять данные на всех сайтах | да |
| шаблон сайта | Читать и изменять данные на `<хост>` | да |
| `tabs` | Видеть адреса и заголовки вкладок | да |
| `history` | Читать и изменять историю | да |
| `bookmarks` | Читать и изменять закладки | да |
| `cookies` | Читать и изменять cookies сайтов, к которым есть доступ | да |
| `webRequest`, `webRequestBlocking` | Видеть и блокировать сетевые запросы | да |
| `declarativeNetRequest`, `declarativeNetRequestWithHostAccess` | Блокировать и менять запросы по правилам | да |
| `scripting` | Встраивать скрипты в страницы | да |
| `downloads` | Управлять загрузками | да |
| `clipboardRead` | Читать буфер обмена | да |
| `geolocation` | Узнавать местоположение | да |
| `management` | Управлять другими расширениями | да |
| `debugger` | Подключаться к вкладкам как отладчик | да |
| `nativeMessaging` | Обмениваться данными с программой на компьютере | да, особый риск (6.5) |
| `privacy` | Менять настройки приватности браузера | да, особый риск (6.5) |
| `proxy` | Менять прокси браузера | не ставится (6.5) |
| `storage`, `unlimitedStorage`, `alarms`, `contextMenus`, `notifications`, `activeTab`, `sidePanel`, `offscreen`, `clipboardWrite`, `idle`, `i18n` | Прочие права | нет |
| неизвестное право | имя права как есть | да |

**Сравнение прав при обновлении.** Обновление требует подтверждения, если в новой версии есть:
- обязательное API-право с предупреждением, которого не было;
- обязательный шаблон сайта, который не покрыт старым набором.

Шаблон `p` покрыт старым набором, если там есть `AllSites` или шаблон `q`, у которого схема покрывает схему `p` (`*` покрывает `http` и `https`), хост покрывает хост `p` (`*` покрывает любой; `*.a.com` покрывает `a.com` и любые поддомены; иначе точное совпадение) и путь `q` равен `/*` или совпадает с путём `p`. Ошибка в сторону «не покрыт» только лишний раз спросит пользователя.

Необязательные права подтверждения при обновлении не требуют: браузер спрашивает о них сам, когда расширение их запросит. Исключение: правила особого риска из 6.5 действуют и на необязательные права. Удалённые права подтверждения не требуют.

### 6.4 Совместимость с движком

Совместимость считается в два шага: семейство движков при импорте и конкретная версия движка профиля при сборке набора.

**Шаг 1. Семейства (`targets`) при импорте:**

| Признак | Chromium | Firefox |
|---|---|---|
| Источник CWS, файл `.crx` | да | нет |
| Источник AMO, файл `.xpi` | нет | да |
| `.zip` или папка, MV3 с `background.service_worker` и без `background.scripts` | да | нет |
| `.zip` или папка, MV3 с `background.scripts` и без `service_worker` | нет | да |
| `.zip` или папка, MV3 с обоими ключами или без фона | да | да |
| `.zip` или папка, MV2 с `minimum_chrome_version`, `key` или `update_url` и без `gecko` | да (см. ниже) | нет |
| `.zip` или папка, другое MV2 | нет | да |

Для `.zip` и папки пользователь видит вычисленный набор в превью и может сузить его до одного движка. Расширить набор сверх вычисленного нельзя.

**MV2 на Chromium.** Chromium 159 сам не принимает расширения Manifest V2 (`ManifestV2Handler`), но умеет всё, что им нужно, в том числе останавливать запросы через `webRequest`. Запрет не касается приложений (`"app": { "launch": … }`), поэтому в папку профиля такое расширение попадает приложением (`hp-extensions`, модуль `second`), а в библиотеке лежит без изменений. Приложению нельзя иметь кнопку на панели и сочетания клавиш: их держит маленькое расширение Manifest V3 рядом, оба говорят только друг с другом. Страницы, которые показывает кнопка, доступны под случайными именами, чтобы сайт не узнал о расширении. Рядом с обоими лежит версия программы, которая их собрала (`made-by`): другая версия собирает их заново, если расширение ещё есть в библиотеке. Проверка: `real_browsers::aliasmode_lets_an_old_extension_stop_requests`.

**Шаг 2. Версия движка профиля (при сборке набора, раздел 8.2):**

| Движок | Условие несовместимости | Текст причины |
|---|---|---|
| AliasMode | `minimum_chrome_version` больше major-версии Chromium закреплённой за профилем сборки | Нужен Chromium `<N>` или новее, у профиля `<M>` |
| Camoucat | `strict_min_version` больше версии Firefox сборки (`159.0` для `v159.0-beta.43`) | Нужен Firefox `<N>` или новее |
| Camoucat | `strict_max_version` меньше версии Firefox (с учётом `*`, например `158.*`) | Работает только до Firefox `<N>` |
| Любой | `targets` не содержит семейство движка профиля | Только для Chromium / Только для Firefox |
| Любой | Особый риск «не ставится» (6.5) | см. 6.5 |

Версии Firefox сравниваются по правилам toolkit-версий Mozilla (части из числа и строки), версии Chromium как кортежи целых.

### 6.5 Особые риски и известные ошибки движков

**Право `proxy` (обязательное или необязательное): расширение не ставится ни на один движок.** Причина: расширение с этим правом может поменять прокси браузера. В Chromium настройки из расширений стоят выше настроек из командной строки (порядок хранилищ настроек: политика, расширения, командная строка, пользователь), значит, расширение может перекрыть `--proxy-server` и вывести трафик профиля мимо маршрута. В Firefox `proxy.onRequest` может вернуть прямое соединение для любого запроса. Это прямое нарушение первой анти-цели главного документа. Решение главного документа (§11, §18, §19 п. 19); на спайке M0 подтвердить обход на обоих движках (раздел 16 п. 10). Текст: «Не устанавливается: расширение может менять прокси браузера и отправить трафик мимо маршрута профиля».

**Расширение с правом `proxy`, которое пользователь поставил сам внутри браузера.** Оболочка не передаёт `--disable-extensions-except` (9.2), поэтому такое расширение из магазина обошло бы блок выше. Перед каждым запуском `hp-extensions::scan_foreign_extensions(paths, engine)` читает файлы профиля только для чтения: у AliasMode `Default\Secure Preferences` и `Default\Preferences` (`extensions.settings.<id>`, выданные права и манифест), у Camoucat `browser\extensions.json` (права аддона). Расширения из `ext-state.json` (наши) пропускаются. Если у чужого расширения есть право `proxy`, запуск останавливается с ошибкой `PROXY_EXTENSION_IN_PROFILE` (раздел 11) до запуска браузера. Тот же разбор после запуска (9.2, 9.4) добавляет предупреждение, если расширение поставили во время сеанса: в этом сеансе оно уже действует, остановить его оболочка не может, следующий запуск будет заблокирован. Решение исполнителя спецификации: без этого правило главного документа §11 обходилось бы одной кнопкой «Установить» в магазине. Формат прав в этих файлах проверить на спайке M0 (раздел 16 п. 10).

**Право `privacy`: предупреждение.** Расширение может менять политику WebRTC (`privacy.network.webRTCIPHandlingPolicy`). Ослабит ли это нашу настройку WebRTC на AliasMode и Camoucat, не проверено; проверить на спайке M0. Если подтвердится, правило станет «не ставится». Пока текст: «Может менять настройки WebRTC профиля. Проверьте утечки после установки». Блокировать сразу не стали, потому что `privacy` запрашивают многие блокировщики рекламы, и обычно чтобы ужесточить политику.

**Право `nativeMessaging`: предупреждение.** «Расширение работает вместе с программой на компьютере. Эта программа общая для всех профилей и выходит в сеть мимо маршрута».

**Ошибка AliasMode: расширение не получает `runtime.onStartup`** (aliasmode-chromium#8, отчёт 02 §8). Расширения, которые готовятся к работе по этому событию (кошельки, менеджеры паролей), могут вести себя неправильно. Обойти это со стороны оболочки нельзя. Главный документ §18: проверить на спайке M0 и пометить затронутые расширения в библиотеке, пока движок не исправит ошибку. Решение исполнителя спецификации, как найти затронутые: при импорте ищем подстроку `onStartup` во всех `.js`-файлах пакета. Если нашли и в `targets` есть Chromium, у версии появляется признак `uses_on_startup` (заметка в `notes`). Пометка «На AliasMode может работать неправильно: движок не сообщает расширению о запуске браузера (известная ошибка движка)» показывается, пока ошибка есть в движке:
- в библиотеке и в группе: если хотя бы у одной установленной версии AliasMode в подписанном индексе есть известная проблема `ext_no_runtime_on_startup` (02-engines §5.3, §6.10);
- в разделе «Расширения» панели профиля: если она есть у версии AliasMode, закреплённой за профилем.

Когда движок исправит ошибку, запись новой версии в индексе выйдет без этого id, и пометка пропадёт у профилей на новой версии без обновления приложения. Установку пометка не блокирует. Что именно ломается, проверить на спайке M0 на реальных кошельке и менеджере паролей (раздел 16 п. 5; 02-engines §6.10: MetaMask и Bitwarden); по итогам уточнить текст пометки.

**Набор расширений сам по себе признак.** Сайты проверяют наличие известных расширений через `web_accessible_resources` по ID из CWS. С ключом разработчика профиль выглядит как обычный пользователь расширения. Но одинаковый редкий набор расширений в сотне профилей связывает их. Об этом говорит одна строка подсказки в редакторе группы (раздел 12), без запретов.

## 7. Импорт

### 7.1 Двухфазный конвейер

Интерфейс сначала показывает превью и только потом добавляет. Поэтому импорт состоит из двух команд: `PrepareImport` и `CommitImport`.

```
PrepareImport(input, targets?)
  Resolving ─► Downloading ─► Verifying ─► Unpacking ─► Analyzing ─► Preview(token)
      │             │              │             │             │
      └─────────────┴──────────────┴─────────────┴─────────────┴──► Failed(ErrorKind)

Preview(token) ─CommitImport(token, groups[])─► Committing ─► Done(ExtensionId)
Preview(token) ─CancelImport / TTL 30 мин──────► Cancelled (tmp удалён)
```

- Каждый переход публикует событие прогресса (`stage`, `bytes_done`, `bytes_total`), интерфейс показывает его в панели добавления.
- `Preview` содержит: имя, иконку, версию, источник, ID браузера, проверку подписи, `targets`, права с текстами, предупреждения из 6.5, размер.
- Если запись с таким `chrome_id` или `gecko_id` уже есть:
  - версия новее текущей и источник тот же: превью предлагает «Добавить как новую версию»;
  - версия уже есть с тем же `package_sha256`: «Уже в библиотеке», кнопка «Открыть»;
  - версия есть, а содержимое другое: ошибка «Версия `<v>` уже есть, но содержимое отличается. Поднимите `version` в manifest.json»;
  - источник другой: ошибка «Расширение с этим ID уже есть в библиотеке (`<источник>`). Удалите его или уберите `key` из manifest.json».
- `CommitImport` переносит папку из `tmp` в `store` (4.2), пишет строки в одной транзакции и, если выбраны группы, добавляет расширение в них.
- Команда MCP `extension_add` выполняет обе фазы подряд. Для локального пути подтверждение человека нужно всегда, для магазина — по классу `danger` (раздел 13, 06-mcp-automation §5.1).

### 7.2 Обновить из папки

Для источника `LocalFolder` действие «Обновить из папки» запускает тот же конвейер по сохранённому пути. Если папки нет: «Папка `<путь>` не найдена. Выберите новое место» с выбором папки. Если версия не изменилась, а содержимое изменилось, срабатывает то же правило, что при импорте.

## 8. Группы и набор профиля

### 8.1 Семантика

- Группа расширений: упорядоченный список расширений библиотеки. Одна группа может содержать расширения обоих семейств: профиль получит только совместимые со своим движком, остальные в группе видны с пометкой и не ставятся (главный документ §11).
- У профиля: упорядоченный список групп, отдельные добавления (с необязательным закреплением версии) и исключения.
- Исключение сильнее всего: исключённое расширение не попадёт в профиль ни из группы, ни из добавлений. Одно расширение не может одновременно быть в добавлениях и в исключениях: интерфейс переносит его из одного списка в другой, MCP получает ошибку валидации.
- В интерфейсе всегда пишем «группа расширений», чтобы не путать с группами профилей.

### 8.2 Порядок разрешения

Функция `resolve(profile, library, engine) -> ResolvedSet` чистая, без ввода-вывода, живёт в `hp-extensions::resolve`. Ей пользуются запуск, панель профиля, фильтр `ext:`, счётчики и MCP.

1. **Кандидаты.** Пройти группы профиля в его порядке, внутри группы элементы в её порядке; добавить расширение, если его ещё нет в списке. Затем так же добавить отдельные добавления. Для каждого кандидата запомнить происхождение: «группа `<имя>`» (первая, где встретилось) или «добавлено отдельно».
2. **Исключения.** Убрать исключённые. Причина «исключено в профиле» видна в панели, но в набор не идёт.
3. **Закрепление версии.** Приоритет: закрепление в добавлении профиля; иначе закрепление в первой по порядку профиля группе, где оно задано; иначе текущая версия библиотеки. Если две группы закрепляют разные версии, берётся версия из первой группы, а в панели профиля появляется предупреждение «Группы `<A>` и `<B>` закрепляют разные версии `<имя>`; используется `<v>` из `<A>`».
4. **Совместимость** с семейством и версией движка профиля (6.4).
   - Несовместима закреплённая версия: расширение пропускается с причиной.
   - Несовместима незакреплённая текущая версия: берётся самая новая хранимая совместимая версия, с пометкой «используется `<v>`, новая версия требует `<условие>`». Если такой нет, расширение пропускается с причиной.
5. **Состояние версии.** Версия `corrupted` и восстановить её не вышло (раздел 11): то же правило отката к другой хранимой версии, иначе пропуск с причиной «файлы расширения повреждены».

Результат:

```rust
pub struct ResolvedSet {
    pub install: Vec<ResolvedExtension>,   // в порядке кандидатов
    pub skipped: Vec<SkippedExtension>,    // extension_id, причина, происхождение
    pub notes: Vec<ResolveNote>,           // конфликты закреплений, откат к старой версии
    pub fingerprint: [u8; 32],             // sha256 списка (browser_id, version_id) для сравнения
}
pub struct ResolvedExtension {
    pub extension_id: ExtensionId, pub version_id: ExtensionVersionId,
    pub browser_id: BrowserExtId,          // Chrome ID или Gecko ID
    pub origin: Origin,                    // Group(id) | Addition
}
```

Лимит: не больше 100 расширений в наборе. Сверх лимита запуск блокируется с ошибкой «В профиле `<N>` расширений, допустимо не больше 100». Решение исполнителя спецификации: длина командной строки Windows ограничена 32 767 символами, а AliasMode передаёт в ней и свои длинные параметры.

### 8.3 Изменения, пока профиль запущен

Запущенный браузер не трогаем:
- AliasMode читает файлы расширений лениво всё время работы, поэтому staging запущенного профиля не меняется до остановки.
- Camoucat держит XPI загруженными, папку `extensions` при работе браузера не меняем.

При запуске профиля `hp-core` пишет в запись сеанса файла состояния (главный документ §6.1, формат 01-architecture §8.1) `applied_extensions`: список `items` из `(extension_id, version_id, browser_id)` и `fingerprint`. Любое изменение групп, назначений, закреплений, текущих версий или удаление записи пересчитывает `resolve` для затронутых запущенных профилей. Если `fingerprint` отличается от применённого, профиль получает состояние «расширения изменятся при перезапуске»:
- в строке таблицы профилей значок `refresh-cw` с подсказкой;
- в панели профиля разница: что добавится, что уберётся, что обновится, и кнопка «Перезапустить»;
- MCP `profile_extensions_set` возвращает `applies_on_restart: true` для таких профилей;
- массовое изменение для выделенных профилей показывает итог «Применится сразу: 18. При перезапуске: 6» и кнопку «Перезапустить 6».

Если интерфейс упал и запустился снова, а браузеры живы, `applied_extensions` читается из файла состояния, поэтому и пометка, и защита файлов от сборщика (4.3) работают.

### 8.4 Удаление группы, расширения, версии

| Действие | Что видит пользователь | Что происходит |
|---|---|---|
| Удалить группу расширений | «Удалить группу «`<имя>`»? Она назначена `<N>` профилям. Её расширения пропадут из этих профилей при следующем запуске, их данные в профилях будут удалены» | Группа и её назначения удаляются одной транзакцией |
| Удалить расширение из библиотеки | «Удалить «`<имя>`»? Оно входит в `<G>` групп и используется в `<P>` профилях. Данные расширения в этих профилях будут удалены при следующем запуске каждого профиля» | `deleted_at`, строки групп и назначений удаляются, файлы удалит сборщик |
| Удалить версию | Нельзя удалить текущую. Закреплённую нельзя: «Версия закреплена в: `<список>`. Сначала снимите закрепление» | Папка версии удаляется сразу, если её не использует запущенный профиль |
| Убрать расширение из группы или исключить из профиля | Подсказка у действия: «Данные расширения в `<N>` профилях будут удалены при следующем запуске» | Изменение назначения |

Почему «данные будут удалены»: см. 9.6. Отмены (корзины) для этих действий нет, поэтому диалог называет количество (главный документ §14). Вид и окончательные тексты диалогов задаёт 07-ui (§5.1, §5.2); тексты в таблицах этого раздела задают обязательное содержание: количество групп и профилей и что станет с данными расширений.

**Если есть заблокированные зашифрованные профили.** Их назначения приложению неизвестны (8.5), поэтому `<N>` и `<P>` выше считают только известные профили, а в диалоги добавляется строка `text.secondary` с иконкой `lock`. Какие из заблокированных профилей затронуты, не показывается: это раскрыло бы их настройки.

| Действие | Добавочная строка |
|---|---|
| Удалить группу расширений | «Заблокированные профили (`<L>`) тоже могут её использовать. Группа уйдёт из их настроек при разблокировке, данные её расширений будут удалены при их следующем запуске» |
| Удалить расширение из библиотеки | «Заблокированные профили (`<L>`) тоже могут его использовать. Оно уйдёт из их настроек при разблокировке, его данные будут удалены при их следующем запуске» |
| Удалить версию, «Удалить неиспользуемые версии» | «Заблокированные профили (`<L>`) могут закреплять эту версию (эти версии). Такой профиль после разблокировки запустится без этого расширения, пока вы не снимете закрепление или не выберете другую версию; данные расширения при этом могут быть удалены» |
| Убрать расширение из группы | «Заблокированные профили (`<L>`) с этой группой получат изменение при следующем запуске» |

### 8.5 Зашифрованные профили

Детали шифрования задаёт 09-profile-encryption. Здесь то, что меняется для расширений.

**Что шифруется.** Назначения профиля (группы расширений, отдельные добавления, исключения, закрепления) лежат в зашифрованном блоке настроек (09 §5.2, часть «группы расширений, точечные добавления и исключения» задаёт этот документ). Библиотека, группы расширений и их состав общие и лежат открыто (3.2). Значит, шифрование профиля скрывает, какие расширения у профиля, но не то, что расширение есть на компьютере. Данные расширений (`Local Extension Settings`, `storage\default\moz-extension+++*` и т. п., 9.6) лежат в папке браузера и шифруются вместе с ней в архиве (09 §4.1).

**Форма в блоке настроек** (поле `extensions` в `ProfileSettings`, JSON):

```json
"extensions": {
  "groups": [ { "id": "6f1e…", "name_at_lock": "Кошельки" } ],
  "additions": [
    { "id": "1f0c…", "browser_id": "nkbihfbeogaeaoehlefnkodbefgpgknn", "name_at_lock": "MetaMask",
      "pinned": { "version_id": "7a2d…", "version": "12.9.1", "package_sha256": "c41e…" } }
  ],
  "exclusions": [ { "id": "9b33…", "browser_id": "uBlock0@raymondhill.net", "name_at_lock": "uBlock Origin" } ]
}
```

- `id` — `ExtensionGroupId` или `ExtensionId` этой установки. `browser_id`, `version` и `package_sha256` дублируются, чтобы ссылку можно было найти после импорта на другой компьютер, где у тех же расширений другие наши ID (карта `import_id_map` из 09 §10.8 переназначает только маршруты и группы). `name_at_lock` — имя на момент последней записи блока, только для сообщений, если группу или запись удалят (так же, как `route_name_at_lock` у маршрута, 09 §5.2).
- Тип этой формы — `SealedProfileExtensions` в `hp-domain`, часть `ProfileSettings` (09 §14.4); проверку ссылок делает `hp-extensions::sealed`. После проверки ссылок (ниже) он переводится в обычный `ProfileExtensions` (3.1), поэтому `resolve` (8.2) работает одинаково для обычного и разблокированного зашифрованного профиля. При записи блока `hp-core` заполняет `browser_id`, `name_at_lock`, `version` и `package_sha256` заново из библиотеки. Изменения назначений разблокированного профиля `hp-core` пишет в блок через сервис шифрования (09 §14.4), а не в таблицы 3.2.
- Блок проверяет `hp-domain` (09 §5.2): те же инварианты, что у `ProfileExtensions`, плюс `browser_id` проходит правило `ChromeExtId` или `GeckoId`.

**Пока профиль заблокирован.** Приложение его назначений не знает (09 §5.3):
- изменения состава групп, текущих версий, обновления и откаты применяются при следующем запуске после разблокировки: `resolve` считает набор по библиотеке на момент запуска;
- счётчики «Профилей» у расширений и групп считают только известные профили, рядом иконка `lock` с подсказкой «Ещё `<L>` заблокированных профилей: их расширения станут видны после разблокировки» (как у маршрутов, 09 §5.3);
- фильтры `ext:` и `extgroup:` проверяют только известные профили, заблокированные не совпадают никогда (09 §5.3, «Поиск и фильтры»);
- массовое действие «Расширения» с заблокированным профилем в выделении не предлагается, а MCP получает на весь вызов `PROFILE_LOCKED` (09 §5.3, раздел 13);
- уборка версий не удаляет то, что они могли закрепить (4.3).

**Проверка ссылок при разблокировке.** После расшифровки блока и замены ID по `import_id_map` (09 §10.2 шаг 4) `hp-core` сверяет ссылки с библиотекой. Всё, что изменилось, записывается в блок той же перезаписью и показывается в разделе «Расширения» инспектора строкой `text.secondary` до следующего запуска. Молча ничего не меняется.

| Ссылка | Что найдено в базе | Действие | Строка в инспекторе |
|---|---|---|---|
| Группа | нет ни группы, ни пары в карте импорта | убрать из блока (09 §5.3) | «Группа «`<name_at_lock>`» удалена, профиль её больше не использует.» |
| Добавление | запись есть, `deleted_at` задан (удалена здесь) | убрать из блока | «Расширение «`<name_at_lock>`» удалено из библиотеки, профиль его больше не использует.» |
| Исключение | запись есть, `deleted_at` задан | убрать из блока | ничего: исключение без записи ничего не меняет |
| Добавление или исключение | записи с таким `id` нет вовсе (профиль пришёл импортом или база восстановлена из старой копии) | найти живую запись по `browser_id`; нашлась — заменить `id` | ничего |
| Добавление | по `browser_id` тоже не нашлась | ссылку оставить; `resolve` пропускает её с причиной «Нет в библиотеке» | «Расширение «`<name_at_lock>`» не найдено в библиотеке.» `[Добавить в библиотеку]` (запускает 7.1 с `browser_id` как вводом; после добавления ссылка находится по `browser_id`) |
| Исключение | по `browser_id` тоже не нашлась | ссылку оставить: если расширение добавят, исключение снова подействует | ничего |
| Закрепление | версии с `version_id` нет | найти версию этой записи с тем же `version` и `package_sha256`; нашлась — заменить `version_id` | ничего |
| То же | не нашлась (версию удалили, пока профиль был заблокирован, 8.4) | закрепление оставить; `resolve` пропускает расширение с причиной «Закреплённая версия `<v>` удалена из библиотеки» | «Закреплённая версия `<v>` расширения «`<name_at_lock>`» удалена из библиотеки. Профиль запустится без него.» `[Снять закрепление]` `[Закрепить другую версию…]` |

**Запущенный и при этом заблокированный профиль** (подхвачен после сбоя с живым `memfs`, 09 §7.5). Его назначения неизвестны, поэтому пометка «изменится при перезапуске» (8.3) у него не считается и появляется после разблокировки. `applied_extensions` для него есть в файле состояния, и сборщик (4.3) защищает его файлы как у любого запущенного профиля.

**Журналы.** Запись сеанса в файле состояния с `applied_extensions` у зашифрованного профиля допустима, пока он работает: рабочая копия в это время всё равно открыта, а после остановки запись удаляется (09 §5.5). В логах приложения у зашифрованного профиля только ID профиля, действие и код результата: без `extension_id`, версий, имён и путей (09 §5.5). Подробности подготовки и проверки расширений (что заменено, что не загрузилось) пишутся в журнал движка, а он у зашифрованного профиля лежит в `work\logs\` и уходит в архив (09 §4.2). Предупреждения последнего запуска (раздел 12 п. 2) у зашифрованного профиля хранятся только в памяти до конца сеанса; после блокировки строка профиля показывает только то, что разрешает 09 §12.1.

## 9. Установка в профиль

### 9.1 Контракт с адаптером движка

`hp-extensions` не зависит от `hp-engines` (оба под `hp-core`). Поэтому `hp-extensions` раскладывает файлы, которыми владеет (staging и XPI), и возвращает данные, а флаги и файлы настроек движка пишет адаптер из `hp-engines`:

```rust
pub struct ExtensionLaunchPlan {
    pub resolved: ResolvedSet,
    pub engine_inputs: EngineExtensionInputs,
    pub warnings: Vec<LaunchWarning>,           // показываются после запуска, запуск не останавливают
}
pub enum EngineExtensionInputs {
    Chromium {
        load_extension_dirs: Vec<PathBuf>,      // адаптер собирает --load-extension
        preferences_patch: ChromiumPrefsPatch,  // safebrowsing.enhanced = false
    },
    Firefox {
        user_prefs: Vec<(&'static str, PrefValue)>, // адаптер дописывает в user.js
    },
}
```

Место в порядке запуска профиля (главный документ §6.1): подготовка расширений (`prepare_extensions`) идёт параллельно с запуском воркера маршрута и проверкой выхода и должна закончиться до шага «запись конфигурации движка». Ошибки, которые останавливают запуск, перечислены в разделе 11.

Подготовка всегда работает только с остановленным профилем (это гарантирует супервизор: профиль в состоянии `Starting`). У зашифрованного профиля к этому моменту рабочая копия уже открыта (`Unsealing` идёт до `Queued`, 09 §7.2), и `prepare_extensions` работает внутри неё по путям из `ProfilePaths` (4.1). Перезапуск без запечатывания (`profile_restart`, в том числе переход между обычным и управляемым режимом, 09 §7.2) снова вызывает подготовку на той же копии: штампы совпадают, файлы не трогаются, а изменения, отложенные до перезапуска (8.3), применяются.

**Временный экземпляр самопроверки** (главный документ §10, 04-fingerprints §11.1) получает копии расширений профиля. Подготовка для него идёт с отдельными `ProfilePaths` временного экземпляра: у зашифрованного профиля это `work.selfcheck-<8 hex>\` (09 §6.4), в режиме «в памяти» — пустой том `memfs`. `ext-state.json` и staging профиля при этом не читаются и не меняются; в пустой папке всё собирается заново (на томе `memfs` копиями, 9.2). Предупреждения проверки после запуска (9.2, 9.4) у временного экземпляра в статус профиля не попадают, только в отчёт самопроверки.

### 9.2 AliasMode

**Staging.** Каталог `ext\` в корне `ProfilePaths` (`<profiles_root>\<dir_name>\ext\`, у зашифрованного профиля `work\ext\`), внутри по папке на расширение с именем `<chrome_id>`. Алгоритм `materialize_chromium(paths, resolved)`:

1. Прочитать `ext-state.json` (формат и проверка путей в 9.4). Нет, не разбирается или не прошёл проверку: считать, что staging пуст, и удалить `ext\` целиком.
2. Для каждого расширения посчитать штамп `sha256(version_id ‖ tree_sha256 ‖ public_key ‖ STAGING_FORMAT)`. Если папка есть и штамп в `ext-state.json` совпадает, папку не трогать.
3. Иначе удалить папку и собрать заново:
   - для каждого файла из `store\...\unpacked\` кроме `manifest.json` создать жёсткую ссылку (`std::fs::hard_link`); если ссылка не создалась (другой том, файловая система без ссылок, отказ в доступе), скопировать файл. Переход на копирование логируется один раз на профиль;
   - записать `manifest.json`: исходный манифест, в котором `key` заменён на base64 (стандартный алфавит, с выравниванием) от SPKI DER ключа разработчика (`public_key` записи). Остальные поля не меняются.
4. Удалить из `ext\` папки, которых нет в наборе.
5. Записать `ext-state.json` атомарно (временный файл и `rename`).
6. Вернуть `load_extension_dirs` в порядке набора.

Жёсткие ссылки экономят место при тысячах профилей. Хранилище от записи через ссылку защищает то, что браузер в каталог распакованного расширения не пишет; проверить на спайке M0 (хэш дерева в хранилище после сеанса не меняется). Если спайк покажет запись, переходим на копирование всегда.

**Рабочая копия зашифрованного профиля** (09 §4.2, §6.4). `work\ext\` в архив не идёт: после открытия он пуст, а `ext-state.json` пришёл из архива со старыми штампами. Шаг 2 видит, что папок нет, и собирает staging заново; отдельной логики для этого нет. Другие отличия:
- Жёсткая ссылка возможна только на том же томе. Если корень `ProfilePaths` на другом томе, чем `<data>\extensions\store\` (папка профилей перенесена, 08 §1.6), или это том `memfs` (режим «в памяти», в том числе запасная точка `<local root>\mnt\<profile_id>\`, 09 §8.3), `hp-extensions` сразу копирует, без попытки `hard_link` на каждый файл. Том определяется сравнением томов источника и цели (`hp-platform::fs::volume_caps`, 09 §14.4).
- На томе `memfs` копии staging живут в оперативной памяти и занимают запас тома (09 §8.6). Чистая функция `hp_extensions::staging_bytes(&ResolvedSet, &LibraryView)` (сумма `unpacked_size` версий набора AliasMode) считается до открытия по блоку настроек в памяти, чтобы проверка памяти перед открытием (09 §8.6) могла его учесть.
- После остановки `work\` удаляется целиком (09 §7.4); удаление жёсткой ссылки не трогает файл хранилища.
- Проверка запятой в пути (раздел 11, `COMMA_IN_PATH`) идёт по настоящему пути staging, в том числе по запасной точке монтирования.

**Флаг.** Адаптер передаёт один аргумент `--load-extension=<dir1>,<dir2>,…` через `Command::arg` (кавычки для пробелов ставит std). Запятая внутри пути ломает список (Chromium делит его по запятым без экранирования), поэтому перед запуском проверяется, что ни один путь не содержит `,` (ошибка `CommaInPath`, раздел 11). Пустой набор: флаг не передаётся.

`--disable-extensions-except` не передаётся. Расширения, которые пользователь сам поставил внутри браузера из магазина, продолжают работать. Решение исполнителя спецификации: оболочка управляет только своими расширениями. Исключения: чужое расширение с правом `proxy` останавливает запуск (6.5), и только по кнопке из этой ошибки флаг передаётся на один запуск (раздел 11, `PROXY_EXTENSION_IN_PROFILE`).

**Настройки профиля.** `preferences_patch`: в `<user-data-dir>\Default\Preferences` значение `safebrowsing.enhanced` = `false`. Без этого Chromium молча игнорирует `--load-extension`, когда включена усиленная защита Safe Browsing (06 A1, проверено по коду Chromium). Адаптер:
- применяет патч перед каждым запуском профиля с непустым набором для Chromium, потому что пользователь мог включить защиту в настройках браузера;
- меняет только этот ключ, остальное содержимое JSON сохраняет, пишет атомарно;
- отсутствующий файл (первый запуск) и файл, который не разбирается как JSON, обрабатывает общая запись `Preferences` адаптером (02-engines §6.4): новый минимальный файл со всеми ключами адаптера, в том числе с этим и с папкой загрузок; битый файл сохраняется рядом копией (`CorruptPolicy::BackupAndReset`);
- если значение было `true`, добавляет предупреждение «Усиленная защита Safe Browsing выключена: с ней Chromium не загружает расширения».

Проверить на спайке M0, что записанное до запуска значение не сбрасывается проверкой целостности настроек Chromium.

**Политика организации.** Если машина управляется организацией, политика `ExtensionInstallTypeBlocklist` со значением `command_line` тоже выключает `--load-extension` (06 A1). Перед запуском `hp-platform` читает `HKLM\SOFTWARE\Policies\Chromium\ExtensionInstallTypeBlocklist` и `HKCU\...` (на Linux `/etc/chromium/policies/managed/*.json`, на macOS managed preferences). Если там есть `command_line`, запуск идёт без флага, а в предупреждениях: «Политика организации на этом компьютере запрещает расширения из командной строки. Расширения в профиле не загружены». Какой путь политик читает AliasMode (`Chromium` или свой), проверить на спайке M0.

**Проверка после запуска.** Через 15 с после старта браузера (или раньше, если CDP уже подключён):
- профиль в управляемом режиме (CDP подключён): `hp-core` спрашивает у `hp-automation` список загруженных расширений (`Extensions.getExtensions` на browser target) и сверяет ID;
- обычный режим: `hp-extensions::verify_chromium(user_data_dir, expected_ids)` читает `Default\Secure Preferences` и `Default\Preferences` только для чтения и ищет `extensions.settings.<chrome_id>`.

Расхождение даёт предупреждение «Не загружены: `<имена>`» с вероятной причиной (усиленная защита, политика, ошибка в пакете). Запуск не прерывается. Формат записи в настройках и доступность `Extensions.getExtensions` на AliasMode 159 проверить на спайке M0. Там же проверить, показывает ли Chromium собственный модальный диалог при ошибке загрузки расширения из командной строки: проверки пакета из 6.1 нужны, чтобы его не было.

### 9.3 Резерв: CDP `Extensions.loadUnpacked`

Метод ставит распакованное расширение по пути, нужна сессия на browser target. С Chromium M149 он работает по любому транспорту CDP, флаг `--enable-unsafe-extension-debugging` удалён (06, проверено по коммитам `dddf05b0e6` и `3e47d0a28a`).

**Когда используется:** только если одновременно:
1. профиль запущен в управляемом режиме и наш CDP-клиент уже подключён по pipe;
2. проверка после запуска показала, что `--load-extension` не сработал;
3. причина не в расширении (пакет проверен), а в флаге: политика, усиленная защита, неизвестная причина.

Тогда `hp-core` через `hp-automation` вызывает `Extensions.loadUnpacked { path: <staging dir> }` для каждого незагруженного расширения и сверяет возвращённый ID с `chrome_id`. В профиле появляется предупреждение «Расширения загружены резервным способом. Их данные не сохранятся после перезапуска профиля».

**Почему это не основной путь:**
- Chromium удаляет расширения, поставленные через CDP, при следующем запуске браузера (коммит `0333892185`, 2026-04-15). Ставить их приходится на каждом запуске, а при удалении браузер, скорее всего, стирает и данные расширения (проверить на спайке M0). Для кошельков и менеджеров паролей это неприемлемо, та же проблема, что у временных аддонов Firefox.
- Нужна CDP-сессия на каждом запуске. Главный документ держит управляемый режим только по запросу, потому что CDP сам по себе поверхность для детекта (§18).
- Расширение появляется уже после старта: открытые при восстановлении сессии вкладки остаются без его content scripts.
- Поведение метода менялось в M149 и может меняться дальше.

Внешним клиентам CDP домен `Extensions.*` закрыт в нашем прокси (главный документ §12). Резерв доступен только нашему клиенту.

### 9.4 Camoucat

**XPI.** Папка `browser\extensions\` в корне `ProfilePaths` (`<profiles_root>\<dir_name>\browser\extensions\`, у зашифрованного профиля `work\browser\extensions\`). Алгоритм `materialize_firefox(paths, resolved)`:

1. Прочитать `ext-state.json` (проверка путей ниже). Нет, не разбирается или не прошёл проверку: своих файлов не знаем, поэтому на шаге 3 ничего не удаляем.
2. Для каждого расширения набора целевой файл `extensions\<gecko_id>.xpi`. Имя файла обязано совпадать с Gecko ID (03 §3.8). Если файл есть и штамп совпадает, не трогать. Иначе записать: жёсткая ссылка на `package.xpi` (или `package.zip` для локальной папки и zip), при неудаче копия. Существующий файл с тем же именем, который поставили не мы, заменяется: источник правды библиотека; событие пишется в лог профиля.
3. Удалить файлы, которые по `ext-state.json` раскладывали мы, но которых нет в наборе. Чужие файлы в `extensions\` (аддоны, которые пользователь поставил внутри браузера) не трогаются.
4. Записать `ext-state.json`.

Замена файла новой версией работает как обновление: при старте Firefox замечает изменение файла и обновляет аддон на месте с сохранением данных (проверить на спайке M0 вместе с откатом на старую версию).

**Зашифрованный профиль.** XPI лежат в `browser\` и уходят в архив вместе с ним (09 §4.1): после открытия это обычные файлы, уже не жёсткие ссылки, и архив растёт на их размер. Время изменения каждого файла архив хранит с точностью 100 нс (09 §4.5), поэтому Firefox после открытия не считает XPI изменёнными и не пересканирует их, а шаг 2 видит совпавший штамп и файл не трогает (проверить на спайке M0, 09 §15 п. 9). Если после разблокировки версия поменялась (обновление, пока профиль был заблокирован), шаг 2 заменяет файл, и Firefox обновляет аддон, как у обычного профиля. На томе `memfs` вместо жёсткой ссылки сразу копия (9.2).

**`user.js`.** `user_prefs` возвращается для **каждого** профиля Camoucat, даже с пустым набором: иначе Firefox не заметит, что мы убрали XPI.

| Pref | Значение | Зачем |
|---|---|---|
| `xpinstall.signatures.required` | `false` | ставить неподписанные XPI (сборка с пустым `MOZ_REQUIRE_SIGNING`, pref действует; 03 §3.8, 06 A2) |
| `extensions.startupScanScopes` | `1` | сканировать папку профиля при каждом старте, иначе новые и удалённые XPI не замечаются (по умолчанию 0; 03, проверка фактов) |
| `extensions.enabledScopes` | `5` | профиль и приложение; совпадает с умолчанием Camoucat |
| `extensions.autoDisableScopes` | `0` | аддоны из папки профиля включаются без вопроса; совпадает с умолчанием Camoucat |
| `extensions.update.enabled` | `false` | обновляет приложение, а не браузер; совпадает с умолчанием Camoucat |

Последние три уже стоят в `camoufox.cfg` через `defaultPref`. Решение исполнителя спецификации: дублируем их в `user.js`, чтобы смена умолчаний в будущей сборке Camoucat не выключила расширения молча.

**`CAMOU_CONFIG` без `addons`.** Ключ `addons` (временная установка при каждом старте) в конфиге не появляется никогда. Сборщик конфига (02-engines, 04-fingerprints) проверяет это юнит-тестом. Встроенный в дистрибутив Camoucat uBlock Origin (`addons/UBO`) ставит лаунчер camoucore, а не браузер, поэтому без ключа `addons` он не ставится. Это правильно: установленное расширение само по себе признак (07), а встроенный uBO грузит процессор (#1109). Нужен uBO: пользователь добавляет его из AMO как любое расширение. Проверить на спайке M0, что без ключа `addons` браузер ничего не ставит сам.

**Проверка после запуска.** Через 15 с `verify_firefox(profile_dir, expected_ids)` читает `browser\extensions.json` и для каждого Gecko ID проверяет: запись есть, `location` = `app-profile`, `active` = `true`. Если `appDisabled` = `true`, причина «Camoucat отключил расширение: несовместимо или повреждено»; если `userDisabled` = `true`, причина «Выключено в браузере пользователем» (это не ошибка, только пометка). Поля `extensions.json` на сборке `v159.0-beta.43` проверить на спайке M0.

**Права MV3 на Camoucat.** Проверить на спайке M0, что расширение MV3, поставленное из папки профиля, сразу получает обязательные права на сайты, без запроса в браузере.

**Формат `ext-state.json`** (общий для обоих движков):

```json
{
  "format": 1,
  "engine": "chromium",
  "entries": [
    { "browser_id": "ddkjiahejlhfcafbddmgiahcphecmpfh",
      "extension_id": "1f0c…", "version_id": "7a2d…",
      "stamp": "c41e…", "path": "ext/ddkjiahejlhfcafbddmgiahcphecmpfh" }
  ]
}
```

Для Firefox `"engine": "firefox"`, `path` вида `browser/extensions/<gecko_id>.xpi`. Пути относительно корня `ProfilePaths` (у зашифрованного профиля — `work\`), поэтому перенос папки профилей, шифрование и снятие шифрования (файл переезжает вместе с `browser\`, 09 §10.1, §10.4) ничего не ломают.

**Проверка `ext-state.json`.** Файл может прийти из чужого архива: из импорта `.hpz` зашифрованного профиля (09 §10.8) или из архива профиля, у автора которого есть ключ. Его содержимое считается враждебным (09 §4.5). Файл принимается, только если:
- `format` = 1, `engine` равен семейству движка профиля;
- у каждой записи `browser_id` проходит правило `ChromeExtId` (для `chromium`) или `GeckoId` (для `firefox`), а `path` в точности равен `ext/<browser_id>` или `browser/extensions/<browser_id>.xpi` соответственно;
- `browser_id` не повторяется, записей не больше 100 (лимит 8.2), файл не больше 1 МиБ.

Иначе файл считается отсутствующим целиком (шаг 1 в 9.2 и 9.4), в журнал движка пишется причина. Так `hp-extensions` ничего не удаляет и не перезаписывает вне `ext\` и `browser\extensions\`, даже если в файле `../x`, `C:\x` или `browser/prefs.js`.

### 9.5 Почему не временные аддоны Firefox

Главный документ запрещает механизм временных аддонов (ключ `addons` в `CAMOU_CONFIG`). Основания из исследования 03 §3.8:
- при выходе Firefox удаляет временные аддоны с причиной `ADDON_UNINSTALL`;
- кэш, сервис-воркеры, сохранённые меню, динамические content scripts, user scripts и правила DNR стираются при этом **всегда**, даже с `extensions.webextensions.keepStorageOnUninstall=true`;
- `storage.local`, IndexedDB и UUID без этих prefs стираются тоже;
- аддон виден как временный в `about:debugging`, это отличие от обычного браузера.

Кошельки, менеджеры паролей и блокировщики на DNR так теряют состояние при каждом перезапуске. Одноразовые профили используют тот же механизм установки, что и постоянные: их данные исчезают вместе со всей папкой профиля после сеанса, отдельный путь им не нужен. Этим снимается последний пункт 00-gaps C17.

### 9.6 Данные расширений

| Где | AliasMode | Camoucat |
|---|---|---|
| Файлы данных | `browser\Default\Local Extension Settings\<id>`, `Sync Extension Settings`, `IndexedDB\chrome-extension_<id>_0.*`, `Extension State` | `browser\storage\default\moz-extension+++<uuid>*`, `extensions.json`, `prefs.js` (`extensions.webextensions.uuids`) |
| К чему привязаны | к Chrome ID; он постоянный благодаря `key` в манифесте | к внутреннему UUID профиля, а он к Gecko ID |

| Событие | AliasMode | Camoucat |
|---|---|---|
| Перезапуск профиля | сохраняются | сохраняются (проверить на спайке M0, 00-gaps раздел 4 п.1) |
| Новая версия расширения | сохраняются (тот же ID) | сохраняются (обновление файла на месте) |
| Откат на старую версию | файлы остаются; старая версия может не понять данные, которые новая уже перевела в другой формат | то же |
| Исключение из профиля, удаление из группы или библиотеки | Chromium данных не удаляет; после удаления из библиотеки их удаляет программа (ниже) | Firefox данных тоже не удаляет: он чистит их, только когда расширение удаляют в нём самом (проверено 28.12.2026 на настоящем Camoucat); после удаления из библиотеки их удаляет программа |
| Удаление расширения пользователем внутри браузера | удаляется с данными; при следующем запуске оболочка поставит его заново, уже без данных | то же |
| Выключение внутри браузера | состояние хранит браузер, оболочка его не меняет | то же |
| Удаление профиля | вместе с папкой профиля | вместе с папкой профиля |
| Одноразовый профиль | живут до конца сеанса | живут до конца сеанса |
| Шифрование, запечатывание и открытие профиля (09 §7, §10.1) | сохраняются: они в `browser\` и идут в архив; staging `ext\` собирается заново, ID тот же | сохраняются вместе с XPI, `extensions.json` и `prefs.js` |

Ни один из браузеров не удаляет данные расширения, которое получил от программы: Chromium такие при старте пропускает, а Firefox чистит только то, что удалили в нём самом. Поэтому с 28.12.2026 их удаляет программа: `ExtensionDelete` запоминает идентификатор (`deleted_extension`), и каждый профиль при следующем открытии теряет то, что сохранило это расширение: в AliasMode `Local Extension Settings`, `Sync Extension Settings` и `IndexedDB`, в Camoucat `storage/default/moz-extension+++…`, `browser-extension-data` и его строку в `storage-sync-v2.sqlite`. Исключение из профиля и расхождение с версией браузера данных не трогают. Расширение, которое человек поставил сам внутри браузера, сохраняет своё. Данные в общем `Local Storage` Chromium остаются.

### 9.7 Клонирование и экспорт профиля

Сам экспорт и клонирование описаны в 08-storage-packaging. От этой области нужно следующее:

- **Описание расширений для архива.** `hp-extensions::portable_refs(profile)` возвращает назначения профиля в переносимом виде: группы по имени и составу, добавления и исключения как `{source, chrome_id | gecko_id, version, package_sha256}`. Пакеты локальных расширений кладутся в архив по выбору пользователя (CWS и AMO можно скачать заново). При импорте архива расширение ищется в библиотеке по ID браузера; если его нет, скачивается из магазина или берётся из архива; если не вышло, профиль импортируется, а расширение попадает в список «не восстановлено» с причиной.
- **Данные браузера в архиве** переносят и данные расширений. На AliasMode ID совпадает на любой машине (ключ разработчика), на Camoucat UUID переезжают вместе с `prefs.js`.
- **Клонирование с данными на Camoucat.** У двух профилей окажутся одинаковые внутренние UUID расширений. Ресурсы расширения, которые оно встраивает в страницы (`moz-extension://<uuid>/...`), тогда связывают профили. Решение исполнителя спецификации: при клонировании с данными по умолчанию UUID сбрасываются (`hp-extensions::reset_firefox_extension_uuids` удаляет `extensions.webextensions.uuids` из `prefs.js` и папки `storage\default\moz-extension+++*`), данные расширений в клон не переносятся. Переключатель «Сохранить данные расширений» с подсказкой «Сайты смогут связать два профиля по внутренним адресам расширений». Поведение проверить на спайке M0.
- **Клонирование с данными на AliasMode.** ID одинаковые у всех пользователей расширения, связи по ID нет. Подсказка в диалоге клонирования: «Данные расширений скопируются. Один и тот же кошелёк в двух профилях связывает их».
- **Клонирование зашифрованного профиля** (09 §10.7). Данные браузера копируются потоком из архива в архив копии, открытая копия на диск не пишется. Поэтому сброс UUID на Camoucat работает как фильтр записей tar-потока, а не как правка файлов на диске: `hp-extensions::firefox_clone_filter()` отдаёт правило для каждой записи — пропустить (`browser/storage/default/moz-extension+++*`) или переписать в памяти (`browser/prefs.js` без строки `extensions.webextensions.uuids`). `reset_firefox_extension_uuids` для обычного профиля использует те же правила, поэтому итог одинаков; это проверяет тест. Переключатель «Сохранить данные расширений» выключает фильтр. `ext-state.json` копируется как есть (пути относительные), `ext\` в архиве нет, у копии он собирается при первом запуске. Назначения расширений переходят в блок настроек копии как есть.
- **Экспорт зашифрованного профиля** (09 §10.8). Функции `portable_refs` нужен расшифрованный блок настроек, поэтому описание расширений и пакеты локальных расширений попадают в `.hpz` только у разблокированного профиля и только если весь `.hpz` защищён паролем экспорта (09 §10.8: иначе открытый список рядом с зашифрованным профилем раскрыл бы его настройки). Без этого в `.hpz` идут только конверт, блок настроек и архив; после импорта ссылки находятся по `browser_id` при разблокировке (8.5), а расширения, которых нет в библиотеке, человек добавляет кнопкой из инспектора.

## 10. Обновления

### 10.1 Расписание

- Первая проверка через 2 минуты после старта приложения, дальше по интервалу из настроек: «Выключено», 6 ч, 12 ч (по умолчанию), 24 ч. Время следующей проверки хранится в настройках, поэтому пропущенная проверка выполняется после старта.
- Кнопка «Проверить обновления» запускает проверку сразу, для всех записей или для выделенных.
- Проверяются записи CWS и AMO с политикой не `Off`. Локальные записи не проверяются (кроме связанных с магазином по 5.5).
- Проверки и загрузки идут в фоне и не влияют на запуск профилей: `resolve` видит только версии, уже записанные в базу.

### 10.2 CWS: update check

```
https://clients2.google.com/service/update2/crx?response=updatecheck&acceptformat=crx3&prodversion=<chromium>&x=id%3D<ID1>%26v%3D<ver1>%26uc&x=id%3D<ID2>%26v%3D<ver2>%26uc…
```

- До 20 ID на запрос (решение исполнителя спецификации, чтобы адрес оставался коротким). `prodversion` как в 5.3. `v` = текущая версия записи.
- Ответ: XML `gupdate`, разбор через `quick-xml` 0.42.0. Для каждого `<app appid="…">`:
  - `<updatecheck status="noupdate"/>`: обновлений нет;
  - `<updatecheck status="ok" version="…" codebase="…" hash_sha256="…" size="…"/>`: есть версия;
  - `status` у `app` или `updatecheck` с префиксом `error-` (например, `error-unknownApplication`): расширения больше нет в магазине.
- Новая версия скачивается с `codebase` (только разрешённые хосты из 5.2), проверяется по 5.3 целиком, включая совпадение `hash_sha256`.

### 10.3 AMO

Для каждой записи `GET /api/v5/addons/addon/<addon_id>/`, не больше 4 запросов одновременно. Если `current_version.version` отличается от текущей и от `declined_version`, скачиваем и проверяем по 5.4. Версия ниже текущей по сравнению toolkit-версий считается откатом в магазине и требует подтверждения. 404 и 401/403 означают «нет в магазине».

### 10.4 Состояния обновления

```
UpToDate ─проверка─► Checking ─нет новой──────────► UpToDate
                        ├─ ошибка сети/сервера ──► CheckFailed(причина)   повтор по расписанию
                        ├─ нет в магазине ───────► Gone                   версии продолжают работать
                        └─ есть новая ───────────► Downloading ─► Verifying ─► Analyzing
Downloading/Verifying ─ошибка─► CheckFailed(причина), пакет удалён
Analyzing ─┬─ несовместима со всеми установленными версиями движка ─► Blocked(Incompatible)
           ├─ ниже текущей ────────────────────────────────────────► NeedsApproval(Downgrade)
           ├─ новые права с предупреждением (6.3) ─────────────────► NeedsApproval(Permissions)
           ├─ особый риск «не ставится» (6.5) ─────────────────────► Blocked(Risk)
           ├─ политика Ask ────────────────────────────────────────► Ready
           └─ политика Auto ───────────────────────────────────────► Applied ─► UpToDate
NeedsApproval | Ready ─принять─► Applied ─► UpToDate
NeedsApproval | Ready ─«Пропустить эту версию»─► Declined(version)   до выхода следующей версии не напоминаем
NeedsApproval | Ready ─«Не сейчас»─► остаётся как есть
```

- Скачанная версия до применения лежит в хранилище как обычная версия и записана в `extension_update.candidate_version_id`. Она не текущая и в `resolve` не попадает, но её права уже известны.
- «Применить» = сделать версию текущей. Незакреплённые назначения получат её при следующем запуске профилей; у запущенных профилей появится пометка из 8.3. Заблокированные зашифрованные профили получат её при первом запуске после разблокировки (8.5); отдельного действия для них нет.
- `Blocked(Incompatible)`: «Версия `<v>` требует Chromium `<N>`, установлен `<M>`. Обновите движок AliasMode». После установки подходящего движка состояние пересчитывается.

### 10.5 Подтверждение прав

Диалог подтверждения (модальное окно допустимо, это подтверждение). Вид и окончательные тексты задаёт 07-ui §5.1; ниже обязательное содержание, в том числе все три выбора из 10.4:

```
«<имя>» <старая> → <новая> просит новые права:
  • Читать и изменять данные на всех сайтах
  • Видеть адреса и заголовки вкладок
Расширение используется в <N> профилях.
Заблокированные профили (<L>) тоже могут его использовать.
[Обновить]  [Не сейчас]  [Пропустить эту версию]
```

- Строка о заблокированных профилях появляется, только если такие есть (8.5).
- «Обновить все» в тулбаре применяет только обновления без новых прав. Обновления, ждущие подтверждения, показываются отдельным списком «Нужны права: `<N>`», каждое подтверждается своим диалогом.
- Через MCP новые права подтверждает только человек в окне приложения, всегда, независимо от прав токена (раздел 13).

### 10.6 Откат

- В панели расширения список версий: версия, дата, проверка подписи, где закреплена. Действие «Сделать текущей» переключает текущую версию на любую хранимую. Если версия ниже текущей, диалог предупреждает: «Новая версия могла изменить формат своих данных. Старая версия может работать с ними неправильно».
- Откат ставит политику `Ask`, чтобы автообновление сразу не вернуло новую версию. Подсказка об этом в диалоге.
- Откат профиля целиком (все расширения как при прошлом запуске) не делаем: хватает закрепления.

### 10.7 Закрепление

| Уровень | Как | Действие |
|---|---|---|
| Библиотека | политика `Off` и выбор текущей версии | версия не меняется ни для кого, проверка не выполняется |
| Элемент группы | «Закрепить версию…» в группе | все профили с этой группой получают эту версию, если профиль сам не закрепил другую |
| Добавление в профиле | «Закрепить версию…» в панели профиля | только этот профиль |

Закреплённая версия не удаляется сборщиком (4.3). Проверка обновлений идёт и для закреплённых (политика не `Off`): пользователь видит «есть новее», но закреплённые назначения не меняются.

## 11. Ошибки и восстановление

У каждой ошибки есть код для MCP и журнала, текст и подсказка для человека. Код в MCP пишется как `SNAKE_CASE`, вариант `ExtensionError` в Rust как `CamelCase` того же имени (`STORE_UNREACHABLE` ↔ `StoreUnreachable`; `BadManifestKey` из 5.5 отдаётся как `BAD_MANIFEST`). Тексты ниже на русском, английские в файлах i18n.

| Ситуация | Как обнаруживаем | Что видит пользователь | Восстановление |
|---|---|---|---|
| Ввод не распознан или ссылка на другой сайт | 5.1 | `UNRECOGNIZED_INPUT` / `UNSUPPORTED_URL`: «Не похоже на ссылку или ID расширения. Вставьте ссылку на страницу Chrome Web Store или addons.mozilla.org, ID или slug» / «Поддерживаются только ссылки на Chrome Web Store и addons.mozilla.org. Файл скачайте и добавьте через «Выбрать файл»» | исправить ввод |
| Нет сети, таймаут, ошибка TLS, 5xx, 429 у CWS или AMO | ошибка `reqwest` или статус после 3 попыток | `STORE_UNREACHABLE`: «Не удалось связаться с `<Chrome Web Store / addons.mozilla.org>`: `<причина>`. Проверьте сеть. Если магазин заблокирован, пустите трафик приложения через маршрут: Настройки → Сеть» | при добавлении кнопка «Повторить»; при обновлении состояние `CheckFailed` и повтор по расписанию |
| CWS не отдал пакет | 204, пустое тело, 404, не CRX | `CWS_NOT_AVAILABLE`: «Chrome Web Store не отдал расширение `<ID>`. Его нет в магазине или оно недоступно для Chromium `<версия>`» | проверить ID; для MV2 см. ниже |
| Расширение исчезло из магазина | `error-*` в update check, 404 в AMO | в списке статус «Нет в магазине» с иконкой предупреждения | хранимые версии продолжают работать; проверки идут дальше |
| Редирект на чужой хост, HTTP вместо HTTPS | проверка хоста | `UNEXPECTED_REDIRECT`: «Магазин перенаправил загрузку на `<хост>`. Загрузка остановлена» | повтор позже; в журнал |
| Пакет больше лимита | `Content-Length` или счётчик байт | `TOO_LARGE`: «Пакет больше 128 МиБ. Такие пакеты не принимаются» | нет |
| Не хватает места | проверка перед загрузкой; ошибка записи «нет места» | `DISK_FULL`: «Недостаточно места на диске `<том>`: нужно около `<N>` МБ» | `tmp` очищается; кнопка «Повторить» |
| CRX2 или не CRX | магия, версия | `BAD_PACKAGE`: «Это не пакет CRX3. CRX2 устарел, Chromium его не загружает» | нет |
| Подпись не сходится | шаг 4 проверки CRX3 | `SIGNATURE_INVALID`: «Подпись пакета не сходится. Пакет мог быть повреждён или подменён по дороге и не сохранён» | для CWS одна автоматическая повторная загрузка, потом ошибка; в журнале хэш файла |
| Нет подписи магазина | шаг 7 | `NOT_SIGNED_BY_STORE`: «Пакет не подписан Chrome Web Store» | нет |
| ID не совпадает | шаг 6 CRX3; `guid` у AMO | `ID_MISMATCH`: «ID в пакете (`<a>`) не совпадает с запрошенным (`<b>`)» | нет |
| Хэш не совпадает | `hash_sha256` CWS, `file.hash` AMO | `HASH_MISMATCH`: «Контрольная сумма файла не совпала с данными магазина. Файл удалён» | одна повторная загрузка; при обновлении повтор при следующей проверке |
| Небезопасный архив | 5.6 | `UNSAFE_ARCHIVE`: «Архив отклонён: `<причина>`» | нет |
| Ошибка в манифесте или неполный пакет | 6.1 | `BAD_MANIFEST` / `INCOMPLETE_PACKAGE`: «В manifest.json ошибка: `<что>`» / «В пакете нет файла `<путь>`, на который ссылается манифест» | исправить пакет |
| Тип AMO не расширение | `type` | `AMO_UNSUPPORTED_TYPE`: «Это `<тема / словарь / языковой пакет>`. Поддерживаются только расширения» | нет |
| Несовместимо с движком | 6.4 | в группе и в панели профиля строка с иконкой `ban` и причиной; в MCP `ENGINE_INCOMPATIBLE` | не ставится, запуск идёт |
| Право `proxy` | 6.5 | «Не устанавливается: расширение может менять прокси браузера и отправить трафик мимо маршрута профиля» | не ставится; превью импорта показывает это до добавления |
| Повреждены файлы версии | при запуске: нет `.complete` или папки; при проверке целостности: `tree_sha256` не совпал; ошибка чтения при сборке staging | в библиотеке статус «Файлы повреждены»; в журнале путь | 1) заново распаковать из `package.*` после проверки его `package_sha256`; 2) если пакет тоже повреждён и это текущая версия CWS или AMO, скачать заново; 3) иначе `status = corrupted`, `resolve` откатывается к другой хранимой версии с пометкой; 4) если других нет, расширение пропускается при запуске с причиной «файлы расширения повреждены, добавьте его заново» |
| В пути профиля запятая | проверка перед запуском | `COMMA_IN_PATH`: «Путь к папке профилей содержит запятую, а Chromium не может загрузить расширения из такого пути. Перенесите папку профилей: Настройки → Хранение». Кнопки «Запустить без расширений» и «Отмена» | запуск без флага только по кнопке |
| Слишком много расширений | 8.2 | «В профиле `<N>` расширений, допустимо не больше 100» | убрать лишние |
| Ошибка записи staging или XPI (доступ, файл занят антивирусом) | ошибка ФС; до 3 попыток с паузой 500 мс | `PREPARE_FAILED`: «Не удалось подготовить расширения профиля: `<путь>`, `<ошибка ОС>`». Кнопки «Повторить», «Запустить с прежними расширениями», «Отмена» | «с прежними» = файлы не трогаем: для AliasMode передаём папки из `ext-state.json`, которые ещё целы; для Camoucat папку `extensions` оставляем как есть. Если целых папок AliasMode нет (у зашифрованного профиля после открытия `ext\` пуст, 9.2), кнопка называется «Запустить без расширений», подсказка: «AliasMode может удалить данные расширений, которые не загружены (раздел 9.6)» |
| Жёсткая ссылка не создалась | ошибка `hard_link` | ничего, только журнал | копирование |
| Включена усиленная защита Safe Browsing | значение в `Preferences` | предупреждение после запуска (9.2) | выключаем перед запуском автоматически |
| `Preferences` не разбирается | ошибка JSON | «Настройки браузера профиля были повреждены и сброшены. Копия сохранена рядом» (02-engines §6.4) | адаптер сохраняет копию и пишет новый минимальный файл (`BackupAndReset`) |
| Политика организации запрещает | реестр, 9.2 | предупреждение (9.2) | запуск без флага; резерв CDP только в управляемом режиме (9.3) |
| Расширение не загрузилось (AliasMode) | проверка после запуска | всплывающее уведомление «Профиль «`<имя>`»: `<N>` расширений не загружено» со ссылкой на раздел «Расширения» панели; запись в журнале профиля | при управляемом режиме резерв 9.3; иначе исправить причину и перезапустить |
| Расширение отключено Camoucat | `appDisabled` в `extensions.json` | то же уведомление с причиной | исправить совместимость |
| Изменения во время работы профиля | 8.3 | пометка «изменится при перезапуске» | перезапуск |
| Приложение упало посреди импорта | старт | ничего | очистка из 4.2 |
| Конфликт ID с записью библиотеки | уникальный индекс, 7.1 | тексты из 7.1 | по подсказке |
| Папка локального источника пропала | «Обновить из папки» | «Папка `<путь>` не найдена. Выберите новое место» | выбрать папку |
| AliasMode не установлен при добавлении из CWS | нет установленных версий | ничего | `prodversion` из индекса движков (5.3) |
| В профиле есть расширение с правом `proxy`, поставленное внутри браузера | `scan_foreign_extensions` перед запуском (6.5) | `PROXY_EXTENSION_IN_PROFILE`: «В профиле установлено расширение «`<имя>`», которое может менять прокси браузера и отправить трафик мимо маршрута. Запуск остановлен». AliasMode: кнопки «Запустить без расширений из браузера» и «Отмена», подсказка «Удалите его на странице расширений браузера». Camoucat: кнопки «Удалить его и запустить» (подтверждение «Данные расширения в этом профиле будут удалены») и «Отмена» | AliasMode: `--disable-extensions-except=<наш staging>` (при пустом наборе `--disable-extensions`) только на этот запуск, расширение пользователь удаляет сам; что флаг выключает и расширения из магазина, проверить на спайке M0 (раздел 16 п. 10). Camoucat: удалить файл XPI этого расширения из `browser\extensions\` (это удаление аддона). Через MCP только ошибка, обхода нет |
| То же расширение поставили во время сеанса | проверка после запуска (9.2, 9.4) | предупреждение в профиле: «Расширение «`<имя>`» может менять прокси браузера. Пока профиль запущен, трафик может идти мимо маршрута. Остановите профиль» | следующий запуск блокируется строкой выше |
| Закреплённая версия удалена, пока профиль был заблокирован | 8.5, при разблокировке | строка в инспекторе (8.5); в «Итоге» раздела «Расширения» «Не ставится: закреплённая версия `<v>` удалена из библиотеки» | снять закрепление или выбрать другую версию |
| Расширения зашифрованного профиля нет в библиотеке (импорт) | 8.5, при разблокировке | строка в инспекторе с кнопкой «Добавить в библиотеку»; в «Итоге» «Не ставится: нет в библиотеке» | добавить расширение (7.1) |
| `ext-state.json` не прошёл проверку | 9.4 | ничего; причина в журнале движка | staging собирается заново, чужие файлы не трогаются |
| Профиль заблокирован | команда к профилю без разблокировки (8.5) | `PROFILE_LOCKED` (09 §13.1): в интерфейсе сначала окно разблокировки | разблокировать |

## 12. Интерфейс

Правила вида и состояний: главный документ §14 и 08-ui-design-rules. Раскладку, колонки, иконки, окончательные тексты и клавиши задаёт 07-ui: экран «Расширения» — 07 §5.1 (библиотека, панель добавления, инспектор расширения, диалог новых прав), §5.2 (группы расширений) и §5.3 (состояния экрана, клавиши); раздел «Расширения» панели профиля — 07 §3.9.6; логотипы — 07 §18. Здесь только правила поведения, которые интерфейс обязан выполнить, и все места, где появляются расширения.

**1. Экран «Расширения»** (пункт навигации слева; раскладка 07 §5.1, §5.2).

Библиотека:
- Состояние в строке показывается, только если что-то не так. Какие бывают: есть обновление, нужны права (10.4, 10.5), закреплено (10.7), файлы повреждены, проверка не удалась, нет в магазине (раздел 11), и две пометки из 6.5: «Не устанавливается» (право `proxy`) и ошибка AliasMode `runtime.onStartup`. Статус всегда передаётся иконкой, текстом и цветом вместе (главный документ §14).
- Число профилей считает профили, в чей набор (8.2) расширение входит. Заблокированные зашифрованные профили не посчитаны: если они есть, рядом с числом иконка `lock` с подсказкой из 8.5.
- «Обновить все» применяет только обновления без новых прав; обновления, ждущие подтверждения, видны отдельно как «Нужны права: N» (10.5).
- Delete удаляет запись с подтверждением из 8.4.

Инспектор расширения обязан показать:
- ID браузера с копированием; источник и переход на страницу в магазине (открывает системный браузер); вид проверки (`Verification`: подпись Chrome Web Store, подпись разработчика, хэш AMO, не проверено) и пометку, что пакет изменён при импорте, если `modified_by_import`;
- права с текстами из 6.3: права с предупреждением первыми, особые риски из 6.5 выделены иконкой и текстом;
- совместимость с каждой установленной версией AliasMode и Camoucat: работает или причина (6.4);
- заметки версии, например про `runtime.onStartup` (6.5);
- политику обновлений (`UpdatePolicy`), состояние обновления (10.4), проверку и обновление;
- хранимые версии с действиями «Сделать текущей» (10.6) и «Удалить версию» (8.4);
- группы расширений и число профилей с кнопкой, которая открывает экран профилей с фильтром `ext:"<имя>"`; при заблокированных профилях строку `text.secondary` из 8.5;
- у локальной папки «Обновить из папки» (7.2);
- «Удалить из библиотеки» (разрушительное действие, подтверждение с количеством, 8.4).

Панель «Добавить расширение» (боковая, не модальная):
- одно поле принимает всё из 5.1; выбор файла, выбор папки и перетаскивание файла или папки на экран открывают панель с локальным источником без разбора строки (5.1);
- прогресс стадий 7.1 показывается текстом по шагам (скачивание с объёмом, проверка подписи, распаковка, разбор манифеста), без спиннера посреди панели;
- превью показывает всё из 7.1; у `.zip` и папки выбор движков только сужает вычисленный набор (6.4); группы расширений, в которые добавить, выбираются сразу (`CommitImport { groups }`);
- ошибка показывается под полем текстом из раздела 11 с подсказкой, фокус остаётся в поле;
- Esc и отмена закрывают панель и отменяют импорт (`CancelImport`, 7.1).

Группы расширений:
- у групп есть порядок (`position`), его меняют перетаскиванием и с клавиатуры (`ReorderExtensionGroups`; перетаскивание строк в GPUI входит в спайк M0, 00-gaps G24);
- в группе меняются имя (правило 3.1), цвет из палитры групп профилей, состав и его порядок; есть «Убрать из группы» (подсказка о данных из 8.4), «Закрепить версию…» (10.7) и «Назначить профилям…» (экран профилей в режиме выбора);
- у каждого расширения группы видно семейство движка и пометки 6.4, 6.5. Если в группе есть расширения разных семейств, редактор поясняет, что профиль получит только расширения своего движка (8.1);
- строка подсказки: одинаковый набор расширений во многих профилях сайты могут заметить как общий признак (6.5), без запретов;
- число профилей у группы считает только известные профили, при заблокированных с иконкой `lock`, как в библиотеке (8.5);
- удаление группы — диалог из 8.4.

**2. Панель профиля, раздел «Расширения»** (главный документ §14; раскладка и подписи 07 §3.9.6). Тот же раздел в панели создания профиля.
- «Группы расширений»: список выбранных групп с порядком (меняется перетаскиванием и без мыши, 07 §3.9.6), кнопка «Добавить группу» (комбобокс с поиском), у строки кнопка «Убрать».
- «Добавлено отдельно»: список с закреплением версии и кнопкой «Убрать»; «Добавить расширение» (комбобокс по библиотеке; несовместимые с движком профиля видны, но недоступны, с причиной в подсказке).
- «Исключено»: список; «Исключить расширение» предлагает расширения из групп профиля.
- «Итог»: таблица набора: иконка, имя, версия, откуда («`<группа>`» или «отдельно»), состояние: «Будет установлено», «Установлено» (профиль запущен и набор применён), «Изменится при перезапуске», «Не ставится: `<причина>`», «Используется `<v>`: `<причина>`». Под таблицей предупреждения последнего запуска.
- Если профиль запущен и набор отличается: строка «Изменения применятся при перезапуске» и кнопка «Перезапустить».
- Пометка про `runtime.onStartup` у строки расширения в «Итоге», если её даёт версия AliasMode профиля (6.5).
- Зашифрованный профиль: у заблокированного раздел скрыт вместе с остальными (09 §12.7). У разблокированного раздел такой же, плюс строки проверки ссылок после разблокировки (8.5) над «Итогом».

**3. Экран профилей.**
- Необязательная колонка «Расширения» (число в наборе), по умолчанию скрыта. У заблокированного профиля ячейка пустая, как у других скрытых колонок (09 §12.1).
- Синтаксис поиска: `ext:<подстрока имени или ID>` (профили, в чьём наборе есть такое расширение) и `extgroup:<имя>` (профили с назначенной группой).
- Пометка `refresh-cw` «Расширения изменятся при перезапуске» в строке запущенного профиля. Проблема загрузки расширений при последнем запуске показывается в статусе профиля иконкой, текстом и цветом предупреждения.
- Массовые действия при выделении, подменю «Расширения»: «Назначить группу…», «Снять группу…», «Добавить расширение…», «Исключить расширение…». Подтверждение называет количество и последствия: «Назначить группу «Кошельки» 24 профилям? У 3 профилей на Camoucat в группе нет совместимых расширений». Итог действия: «Применится сразу: 18. При перезапуске: 6» и кнопка «Перезапустить 6».
- Фильтры `ext:` и `extgroup:` проверяют только известные профили; при заблокированных под тулбаром строка из 09 §5.3 («Заблокированные профили (`<L>`) не проверяются по …»). Массовые действия подменю «Расширения» пропускают заблокированные: «Изменено 9 профилей. 3 заблокированных пропущены.» и `[Разблокировать и применить…]` (09 §5.3).

**4. Уведомления.** Проблемы при запуске: всплывающее уведомление с именем профиля и ссылкой на раздел «Расширения» его панели, плюс запись в журнале профиля. Обновления, ждущие прав: текстовая кнопка «Нужны права: N» в тулбаре библиотеки и тост после проверки обновлений. Счётчика на пункте навигации нет: бейджи на навигации запрещены правилами интерфейса (07-ui §1.2, §5.1).

**5. Палитра команд (`Ctrl+K`).** «Добавить расширение», «Проверить обновления расширений», «Открыть группы расширений», «Создать группу расширений».

**6. Настройки → Расширения.** Интервал проверки обновлений; «Применять обновления без новых прав автоматически» (вкл. по умолчанию; выключение ставит новым записям политику `Ask`); место на диске под расширениями; «Удалить неиспользуемые версии» с числом и объёмом (при заблокированных профилях отдельной строкой «Ждут разблокировки профилей: `<N>` версий, `<X>` МБ», подтверждение с текстом из 8.4); «Проверить целостность» (пересчёт `tree_sha256` всех версий с прогрессом). Маршрут для загрузок настраивается в общем разделе «Сеть» (главный документ §9), здесь на него ссылка.

**7. Логотипы** (главный документ §14; таблица и устройство в коде — 07-ui §18). У источника addons.mozilla.org показывается логотип Firefox: файл без изменений, строка об авторстве и оговорка «HiddenPool не связан с …» в «О программе» и `THIRD_PARTY_NOTICES`. Логотип Chrome Web Store только с письменного разрешения Google; пока его нет, показывается название и наш нейтральный знак типа в едином стиле. Файлы логотипов лежат отдельно в `assets/logos/` вместе с лицензиями. Никогда кружок с буквой.

**8. Доступность и клавиатура.** У каждой кнопки-иконки подсказка и доступное имя. Все действия раздела доступны с клавиатуры. После закрытия диалога фокус возвращается на кнопку, которая его открыла.

## 13. Команды ядра и MCP

Все действия идут через шину команд `hp-core` (главный документ §6.2). Интерфейс и MCP вызывают одни и те же команды.

| Команда | Что делает | Событие |
|---|---|---|
| `PrepareImport { input, targets? }` | 7.1, возвращает `ImportPreview { token, … }` | `ImportProgress` |
| `CommitImport { token, groups }` / `CancelImport { token }` | | `ExtensionAdded` |
| `ReimportFromFolder { extension_id }` | 7.2 | `ExtensionVersionAdded` |
| `RemoveExtension { extension_id }` | 8.4 | `ExtensionRemoved` |
| `RemoveExtensionVersion { version_id }` | 8.4 | |
| `SetUpdatePolicy { extension_id, policy }` | | |
| `SetCurrentVersion { extension_id, version_id }` | откат, 10.6 | `ExtensionCurrentChanged` |
| `CheckUpdates { extension_ids? }` | 10.1–10.4 | `UpdateStateChanged`, `UpdateNeedsApproval` |
| `ApplyUpdate { extension_id, accept_new_permissions }` | 10.4 | `ExtensionCurrentChanged` |
| `DeclineUpdate { extension_id, skip_version }` | | |
| `CreateExtensionGroup`, `RenameExtensionGroup`, `SetExtensionGroupColor`, `ReorderExtensionGroups`, `DeleteExtensionGroup` | | `ExtensionGroupsChanged` |
| `SetExtensionGroupItems { group_id, items }` | состав, порядок, закрепления | `ExtensionGroupsChanged` |
| `UpdateProfileExtensions { profile_ids, op }` | `op`: `AssignGroup`, `UnassignGroup`, `Add { pinned? }`, `Exclude`, `RemoveAddition`, `RemoveExclusion`, `Pin`, `Unpin`, `ReorderGroups` | `ProfileExtensionsChanged { applies_on_restart: [profile_id] }` |
| `GetResolvedExtensions { profile_id }` | `ResolvedSet` с причинами | |
| `VerifyExtensionStore` / `PruneExtensionVersions` | проверка целостности, сборщик | |

Инструменты MCP в формате `область_действие` (главный документ §12). Окончательный реестр, аннотации и классы подтверждения задаёт 06-mcp-automation (§4.2, §5.1, §7.6); имена ниже взяты оттуда, смысл действий задаёт этот документ.

| Инструмент | Команды | Аннотации | Подтверждение человеком (06-mcp-automation) |
|---|---|---|---|
| `extension_list`, `extension_get` | чтение библиотеки, версий, прав, использования | readOnly | нет |
| `extension_add` | `PrepareImport` + `CommitImport` | | из магазина: класс `danger` (подтверждение при стандартном пресете); из локального файла или папки: всегда (агент указывает путь на диске) |
| `extension_catalogue` | готовые расширения (5.7) и какие из них уже в библиотеке | readOnly | нет |
| `extension_catalogue_add` | добавление готового расширения | | как `extension_add` из магазина |
| `extension_remove` | `RemoveExtension` | destructive | да (удаление) |
| `extension_update_check` | `CheckUpdates` | openWorld | нет |
| `extension_update` | `ApplyUpdate` | | если есть новые права или откат версии в магазине: всегда, даже для токена с полным доступом. Решение исполнителя спецификации: агент не должен расширять доступ расширения к сайтам без человека |
| `extension_set_version`, `extension_set_update_policy` | `SetCurrentVersion`, `SetUpdatePolicy` | idempotent | нет |
| `extension_group_list` | | readOnly | нет |
| `extension_group_create`, `extension_group_update` | | | нет |
| `extension_group_delete` | `DeleteExtensionGroup` | destructive | да |
| `profile_extensions_set` | `UpdateProfileExtensions` | idempotent | нет; ответ содержит `applies_on_restart` |
| `profile_extensions_get` | `GetResolvedExtensions` | readOnly | нет |

Машинные коды ошибок совпадают с кодами из раздела 11 и дополнены `EXTENSION_NOT_FOUND`, `GROUP_NOT_FOUND`, `VALIDATION_ERROR`, `NEEDS_APPROVAL`.

**Зашифрованные профили** (8.5, 09 §10.10):
- `GetResolvedExtensions` и `profile_extensions_get` у заблокированного профиля отвечают `PROFILE_LOCKED`.
- `UpdateProfileExtensions` и `profile_extensions_set` применяются к обычным и разблокированным профилям; с заблокированным в списке отказывают целиком: `PROFILE_LOCKED` с его `profile_id` (09 §5.3). У разблокированного зашифрованного профиля изменение пишется в его блок настроек.
- `RemoveExtension`, `DeleteExtensionGroup` и инструменты `extension_remove`, `extension_group_delete` возвращают `profiles_affected` по известным профилям и `locked_profiles` — число заблокированных, чьи ссылки неизвестны; их ссылки уберутся при разблокировке (8.5).
- `ProfileExtensionsChanged.applies_on_restart` не включает запущенные заблокированные профили (8.5).

## 14. Структура кода

Крейт `hp-extensions`. Правила главного документа §16: без `unwrap`/`expect`/`panic!` в рабочем коде, `thiserror`, никакого глобального состояния, зависимости передаются явно, `unsafe` нет (жёсткие ссылки через `std::fs`, реестр через `hp-platform`).

```
hp-extensions/src/
  lib.rs
  error.rs        ExtensionError (thiserror): вариант на каждую строку раздела 11,
                  методы code() -> &'static str и user_message() -> MessageKey (+ аргументы)
  input.rs        разбор строки ввода в SourceRef (5.1), чистые функции
  http.rs         обёртка над reqwest::Client: ручные редиректы с allowlist, повторы, лимиты, прогресс
  cws.rs          URL скачивания и update check, разбор gupdate XML
  amo.rs          клиент API v5
  crx3.rs         разбор и проверка CRX3, без ввода-вывода
  archive.rs      безопасная распаковка, хэш дерева, сборка детерминированного zip
  manifest/       разбор, локализация, права (permissions.rs), совместимость (compat.rs), заметки (notes.rs)
  library.rs      файлы хранилища: атомарная запись, восстановление, сборщик
  import.rs       конвейер 7.1 (машина состояний), токены превью
  resolve.rs      чистая функция resolve (8.2)
  sealed.rs       чистая проверка ссылок блока настроек при разблокировке, перевод в ProfileExtensions (8.5)
  materialize/
    chromium.rs   staging, ext-state.json, ChromiumPrefsPatch
    firefox.rs    XPI, ext-state.json, user_prefs
    state.rs      чтение и проверка ext-state.json (9.4)
    verify.rs     проверки после запуска по файлам браузера
    foreign.rs    scan_foreign_extensions: чужие расширения с правом proxy (6.5)
  updates.rs      проверка CWS пачками и AMO, сравнение прав, переходы 10.4
  portable.rs     переносимые описания для экспорта и импорта, сброс UUID Firefox на диске и фильтр tar-потока (9.7)
```

- Проверку ссылок при разблокировке вызывает `hp-core::seal` (09 §10.2 шаг 4) как функцию `hp_extensions::sealed::check_refs(&mut SealedProfileExtensions, &LibraryView) -> Vec<RefNote>`; отдельной команды шины нет. `hp-extensions` блок не расшифровывает и в базу не пишет: блок перезаписывает сервис шифрования.
- Пути профиля `materialize_*`, `verify_*` и `scan_foreign_extensions` получают только из `ProfilePaths` (09 §14.4).

- Тип `Clock` и базовые URL магазинов (`StoreEndpoints { cws_update: Url, amo_api: Url }`) передаются в конструкторы: тесты подставляют фейковые серверы и время.
- `hp-extensions` не пишет в SQLite. Он возвращает доменные значения, `hp-core` пишет их через актор хранилища. Порядок «сначала файлы, потом строка» из 4.2.
- Таймер проверок обновлений и оркестровка запуска живут в `hp-core` (`ExtensionsService`). `hp-extensions` предоставляет функции, а не фоновые задачи.
- Логи через `tracing` с полями `extension_id`, `version`, `profile_id`, `stage`. Секретов в этой области нет; URL магазинов логировать можно. Для зашифрованного профиля строка лога приложения с `profile_id` не несёт `extension_id`, версий, имён и путей (8.5, 09 §5.5): подробности идут в журнал движка в рабочей копии.

Зависимости (версии на 2026-12-13; кроме `p256`, `quick-xml`, `jsonc-parser` все из исследований 02 и 06; эти три сверены с crates.io 2026-12-13):

| Крейт | Версия | Зачем |
|---|---|---|
| `reqwest` | 0.13.5 (rustls) | HTTP |
| `prost` | 0.14.6 | заголовок CRX3 |
| `rsa` | 0.10.0 | RSA PKCS#1 v1.5, генерация ключа для локальных пакетов |
| `p256` | 0.14.0 | ECDSA P-256 |
| `sha2` | 0.11.3 | SHA-256 |
| `zip` | 9.9.0 | распаковка и сборка XPI/zip |
| `quick-xml` | 0.42.0 | ответ update check |
| `jsonc-parser` | 0.34.2 | манифест с комментариями |
| `serde`, `serde_json`, `base64` (0.23.1), `uuid` | последние стабильные | данные |

## 15. Решения исполнителя спецификации

Собраны здесь, чтобы владельцу было удобно проверить.

1. Прямые ссылки на `.crx`/`.xpi` с произвольных сайтов не поддерживаются: произвольный хост нельзя проверить, как магазин.
2. Для пакетов из CWS обязательна подпись магазина (`kPublisherKeyHash`): пакет из магазина без неё подозрителен.
3. Свой разбор CRX3 вместо крейта `crx3` 2.0.1: крейт молодой и почти без пользователей.
4. Локальная папка копируется в хранилище, а не читается на месте: хранилище и staging опираются на неизменные файлы.
5. Локальному пакету Chromium без `key` генерируется ключ RSA-2048, Firefox без ID генерируется `{UUID}`: ID постоянный между профилями и машинами.
6. Лимиты пакета: 128 МиБ, 512 МиБ распакованного, 20 000 файлов, путь до 200 символов, степень сжатия 200: защита от бомб, реальные расширения намного меньше.
7. MV2 на Chromium работает приложением с кнопкой рядом (§6.4); когда AliasMode сам начнёт принимать MV2, модуль `second` убирается.
8. Право `proxy` блокирует установку на обоих движках: расширение может увести трафик мимо маршрута (анти-цель №1). Теперь это решение главного документа (§11, §19 п. 19).
9. Право `privacy` и `nativeMessaging` дают предупреждение, а не блок: первое нужно многим блокировщикам, второе осознанный выбор пользователя.
10. Поиск `onStartup` в коде пакета, чтобы найти расширения для пометки об ошибке AliasMode #8 (сама пометка — решение главного документа §18; показывается, пока у версии движка есть `ext_no_runtime_on_startup`): дёшево и честно предупреждает.
11. `--disable-extensions-except` не передаётся: расширения, поставленные пользователем внутри браузера, не ломаем.
12. `user.js` Camoucat дублирует `enabledScopes`, `autoDisableScopes`, `update.enabled`: защита от смены умолчаний в будущих сборках.
13. Резерв CDP только в управляемом режиме и только после неудачи флага.
14. При клонировании Camoucat с данными UUID расширений по умолчанию сбрасываются: иначе профили связываются по `moz-extension://<uuid>`.
15. `User-Agent` без имени приложения: магазину незачем знать про оболочку.
16. До 20 ID в одном update check, до 4 параллельных загрузок, проверка раз в 12 ч: короткие URL и умеренная нагрузка.
17. Лимит 100 расширений на профиль: длина командной строки Windows.
18. Подтверждение новых прав через MCP всегда делает человек.
19. Откат версии переводит политику в `Ask`: иначе автообновление сразу вернёт новую версию.
20. Пока есть заблокированные зашифрованные профили, автоматическая уборка не удаляет версии живых записей (4.3): их закрепления не видны, а открытый список раскрыл бы настройки профиля.
21. В блоке настроек ссылки на расширения хранят ещё `browser_id`, версию и хэш пакета (8.5): после импорта на другой компьютер ссылки находятся без отдельной карты ID.
22. Перед запуском проверяются расширения, поставленные пользователем внутри браузера; расширение с правом `proxy` останавливает запуск (6.5): иначе правило главного документа §11 обходилось бы установкой из магазина в самом браузере.

## 16. Что проверить на спайке M0

Главный документ §17 ставит на M0 из этой области постоянство XPI в Camoucat, `--load-extension` в AliasMode и ошибку `runtime.onStartup` (пункты 1, 5, 11 ниже); остальное проверяется там же. Расширения в рабочей копии и на томе «в памяти» зашифрованного профиля проверяет спайк 09 §15 (пп. 2, 9, 25).

1. AliasMode 159: `--load-extension` со staging и вписанным `key` грузит расширение, ID равен ID в CWS; данные сохраняются после перезапуска и после замены версии в staging.
2. AliasMode: браузер ничего не пишет в каталог распакованного расширения (хэш дерева в хранилище после сеанса не меняется), значит, жёсткие ссылки безопасны.
3. AliasMode: `safebrowsing.enhanced=false`, записанное в `Default\Preferences` до запуска, не сбрасывается.
4. AliasMode: какой путь политик читает движок (`Software\Policies\Chromium` или свой), действует ли `ExtensionInstallTypeBlocklist=command_line`.
5. AliasMode: ошибка `runtime.onStartup` (#8) на реальных кошельке и менеджере паролей (MetaMask, Bitwarden, 02-engines §6.10); срабатывает ли `runtime.onInstalled` на каждом запуске. По итогу уточнить текст пометки (6.5) и подтвердить, что `ext_no_runtime_on_startup` стоит в индексе у версии 159.
6. AliasMode: MV2-расширение само не грузится, приложением работает целиком (проверено на Windows, Mac и Linux).
7. AliasMode: что происходит с данными расширения, если его больше не передают в `--load-extension`.
8. AliasMode: формат `extensions.settings.<id>` в `Secure Preferences`/`Preferences` для проверки после запуска; показывает ли Chromium модальный диалог при ошибке загрузки из командной строки.
9. AliasMode: `Extensions.loadUnpacked` и `Extensions.getExtensions` по pipe на 159; удаление при следующем запуске; теряются ли данные.
10. Оба движка: расширение с правом `proxy` может перекрыть прокси профиля (ожидаем «да», тогда блок оправдан); может ли `privacy` ослабить WebRTC. Для проверки чужих расширений (6.5): где AliasMode хранит выданные права расширения из магазина (`Secure Preferences`, `active_permissions`) и Camoucat — права аддона в `extensions.json`; выключает ли `--disable-extensions-except` расширения, поставленные из магазина, и можно ли при этом удалить их на странице расширений.
11. Camoucat `v159.0-beta.43`: неподписанный и подписанный XPI в `extensions\` с `extensions.startupScanScopes=1` ставятся постоянно, `storage.local` и IndexedDB переживают перезапуск (00-gaps, раздел 4 п.1).
12. Camoucat: замена XPI новой и старой версией обновляет и откатывает аддон с сохранением данных; удаление XPI удаляет аддон и его данные.
13. Camoucat: MV3-расширение из папки профиля сразу получает обязательные права на сайты.
14. Camoucat: поля `extensions.json` (`location`, `active`, `appDisabled`, `userDisabled`) на этой сборке.
15. Camoucat: без ключа `addons` в `CAMOU_CONFIG` браузер не ставит встроенный uBO сам.
16. Camoucat: сброс `extensions.webextensions.uuids` при клонировании даёт новые UUID и не ломает запуск.
17. CWS: реальные пакеты содержат подпись магазина и проходят проверку с `kPublisherKeyHash`; update check с 20 ID работает; ответ для несуществующего ID (204 или другое).
18. GPUI: перетаскивание файлов на окно и строк в списке групп (вместе со спайком GPUI, 00-gaps G24).

## Вопросы к главному документу

1. **Термин «ключ издателя».** Решено в главном документе §11: в `manifest.json` вписывается открытый ключ разработчика из CRX (из него считается ID), не ключ магазина. Термин в разделе 2 и тексте приведён к этому.
2. **Спайки по расширениям в M0.** Решено в главном документе §17: в M0 входят постоянство XPI в Camoucat, `--load-extension` в AliasMode и ошибка `runtime.onStartup` (раздел 16).
3. **Расширения и kill-switch.** Решено в главном документе §11 (расширения с правом `proxy` не ставятся), §18 и §19 п. 19.
4. **Ошибка AliasMode `runtime.onStartup` (#8) в рисках.** Решено в главном документе §18: отдельный риск, спайк M0 и пометка у затронутых расширений в библиотеке, пока движок не исправит (6.5).

## Тесты

Пишутся до кода (главный документ §16). Сеть в юнит- и интеграционных тестах не используется, кроме отдельно помеченных.

**Юнит-тесты (чистые функции)**
- `input`: таблица 5.1 построчно, включая граничные случаи (32 символа `a–p` против slug, GUID в фигурных скобках, ссылки с языком и без, `http://`, пробелы).
- `ChromeExtId`: из ключа и в строку; известная пара «ключ → ID» с реального расширения.
- `crx3`: свои тестовые CRX3, собранные в тесте тестовыми ключами RSA и ECDSA: верный пакет; испорченная подпись; испорченный ZIP после заголовка; `crx_id` не от ключа; две подписи, одна неверная; CRX2; заголовок длиннее файла; обрезанный файл. Плюс проверка `NotSignedByStore` для пакета без подписи магазина. Пакет с подписью разработчика и подписью «магазина» (тестовый ключ на месте `kPublisherKeyHash`): `public_key` записи — ключ разработчика, `manifest.json` в staging получает его, а не ключ магазина; ID совпадает с `crx_id`.
- `sealed::check_refs`: каждая строка таблицы 8.5 (удалённая группа, удалённое расширение в добавлении и в исключении, запись из другой установки найдена и не найдена по `browser_id`, закрепление найдено по `version` и `package_sha256`, закрепление удалено); изменения возвращаются списком заметок, без изменений блок не помечается к перезаписи.
- `ext-state.json`: принимаются только пути `ext/<chrome_id>` и `browser/extensions/<gecko_id>.xpi` по `browser_id` записи; `../x`, `C:\x`, `browser/prefs.js`, путь не от своего `browser_id`, чужой `engine`, повтор `browser_id`, больше 100 записей, файл больше 1 МиБ — файл считается отсутствующим.
- Пометка `onStartup`: показывается при `ext_no_runtime_on_startup` у версии AliasMode и пропадает у версии без него.
- `archive`: zip-slip (`../`, абсолютный путь, диск `C:`), символическая ссылка, одинаковые имена в разном регистре, `CON.txt`, бомба по степени сжатия, превышение числа файлов и объёма, снятие единственной корневой папки, детерминированный zip (дважды одна папка даёт одинаковый `sha256`).
- `manifest`: золотые тесты разбора на наборе манифестов (MV2, MV3, с комментариями, с BOM, `__MSG_*__`, отсутствующие файлы, `_`-папки, неверная `version`), локализация и выбор иконки.
- `permissions`: нормализация `AllSites`; таблица покрытия шаблонов; классификация «нужно подтверждение» для добавленных, удалённых, необязательных и тихих прав; блок `proxy` в обязательных и необязательных.
- `compat`: таблицы 6.4 для обоих шагов, сравнение версий Chromium и toolkit-версий Firefox.
- `resolve`: порядок групп и элементов, дубли между группами, исключение сильнее добавления, приоритет закреплений и конфликт закреплений, откат к совместимой версии, `corrupted`, удалённая запись, лимит 100, стабильность `fingerprint`.
- `updates`: все переходы 10.4 на фейковых ответах и фейковом времени; `Declined` не напоминает до следующей версии; откат ставит `Ask`.
- `gupdate`: разбор `ok`, `noupdate`, `error-unknownApplication`, нескольких `app` в одном ответе.

**Интеграционные тесты (временные каталоги, локальные фейковые серверы на `127.0.0.1`)**
- Фейковый CWS: редирект на разрешённый и на чужой хост, 204, 429 с `Retry-After`, 5xx с успехом на третьей попытке, обрыв посреди тела, неверный `hash_sha256`.
- Фейковый AMO: 404, 403, неверный `file.hash`, `guid` не совпадает с манифестом, `type: statictheme`.
- Атомарность хранилища: прерывание после каждого шага 4.2 (через внедрённую ошибку) и проверка уборки при следующем старте.
- `materialize_chromium`: золотое дерево staging и `manifest.json` с `key`; повторный вызов ничего не меняет; смена версии пересобирает только одну папку; удаление лишних; запятая в пути; падение `hard_link` переводит на копирование (через внедрённую реализацию функции связывания).
- `materialize_firefox`: золотые имена XPI и `user_prefs` для пустого и непустого набора; чужой XPI в `extensions\` не удаляется; наш удаляется; файл с нашим ID от пользователя заменяется.
- Патч `Preferences`: сохраняет остальные ключи; отсутствующий и битый файл — по 02-engines §6.4 (новый минимальный файл с этим ключом и папкой загрузок, копия битого рядом).
- `verify_firefox` на образцах `extensions.json`, `verify_chromium` на образцах `Preferences` (образцы снимаются на спайке M0).
- Сборщик версий: правила хранения из 4.3, включая версии из `applied_extensions`.
- Изменение группы при «запущенном» профиле (фейковый файл состояния) даёт `applies_on_restart`.

**Зашифрованные профили (вместе с тестами 09)**
- `materialize_*` с `ProfilePaths` от `work\`: после открытия `ext\` пуст, а `ext-state.json` из архива; staging собирается заново, XPI с совпавшим штампом не переписываются; вне `work\` не появляется ни одного файла.
- Корень `ProfilePaths` на другом томе или на томе `memfs` (внедрённая функция определения тома): сразу копирование, `hard_link` не вызывается; `staging_bytes` равен сумме `unpacked_size` набора AliasMode.
- Враждебный `ext-state.json` в архиве (09 тесты §4.5): `hp-extensions` ничего не удаляет вне `ext\` и `browser\extensions\`.
- Сборщик версий: при заблокированном зашифрованном профиле версии живых записей вне набора хранения не удаляются, файлы удалённых записей удаляются; после разблокировки всех профилей версия, закреплённая в блоке, остаётся, остальные удаляются. «Удалить неиспользуемые версии» при заблокированных профилях требует подтверждения.
- Удаление группы и расширения при заблокированном профиле: при разблокировке ссылки уходят из блока, в инспекторе строки из 8.5; удалённая версия закрепления даёт пропуск с причиной, а не тихую замену версии.
- Импорт `.hpz` с заблокированным профилем на «другую установку» (новая база): после разблокировки добавления находятся по `browser_id`, ненайденные дают кнопку «Добавить в библиотеку».
- Клонирование зашифрованного Camoucat-профиля с данными: фильтр tar-потока даёт тот же результат, что `reset_firefox_extension_uuids` на диске (нет `moz-extension+++*`, нет `extensions.webextensions.uuids`); с переключателем «Сохранить данные расширений» записи на месте.
- Логи: в логах приложения нет `extension_id`, версий и имён расширений рядом с ID зашифрованного профиля (поиск по тестовым значениям в файлах логов после запуска, остановки, ошибки подготовки).
- Временный экземпляр самопроверки: staging собирается в своей папке, `ext-state.json` профиля не меняется.

**Чужие расширения с правом `proxy`**
- `scan_foreign_extensions` на образцах `Secure Preferences` и `extensions.json` (снимаются на спайке M0): наше расширение из `ext-state.json` пропускается, чужое с `proxy` даёт `PROXY_EXTENSION_IN_PROFILE`, чужое без `proxy` не мешает.
- «Запустить без расширений из браузера»: AliasMode получает `--disable-extensions-except` с нашим staging (при пустом наборе `--disable-extensions`) только на этот запуск; Camoucat «Удалить его и запустить» удаляет только этот XPI.

**Сетевые тесты (помечены `#[ignore]`, ночной CI)**
- Скачать из CWS публичное расширение (uBlock Origin Lite, `ddkjiahejlhfcafbddmgiahcphecmpfh`), пройти полную проверку, включая подпись магазина; update check с текущей версией.
- AMO: `ublock-origin`, проверка `file.hash` и `guid`.

**Смоук-тесты с настоящими движками на Windows в CI**
- Свои тестовые расширения (наш код, MIT): MV3 для Chromium и MV3 для Firefox. На установке пишут значение в `storage.local`, отдают его странице через content script.
- AliasMode: профиль с группой из тестового расширения стартует, расширение загружено (по CDP или по `Preferences`), значение `storage.local` сохраняется после перезапуска и после обновления версии.
- Camoucat: то же через XPI в папке профиля, включая перезапуск, обновление, откат и удаление.
- Одна группа с расширениями обоих семейств назначена профилю на каждом движке: каждый получил своё, несовместимые помечены. Это критерий готовности M6 из главного документа.
- Расширение с правом `proxy` не попадает ни в staging, ни в `extensions\`.
- Зашифрованный профиль на каждом движке в режимах «на диске» и «в памяти» (на M7): расширение из группы работает после остановки, запечатывания и открытия, значение `storage.local` на месте (общий смоук 09, «Совместимость движков»).

**MCP**: каждый инструмент из раздела 13 через шину команд; подтверждение для локального пути, удаления, удаления группы и новых прав; `applies_on_restart` в ответе. Заблокированный профиль: `profile_extensions_get` отвечает `PROFILE_LOCKED`, `profile_extensions_set` по смешанному списку тоже и не меняет никого; `extension_remove` и `extension_group_delete` возвращают `locked_profiles`.

**Интерфейс**: модели представления экранов (библиотека, группы, раздел профиля) тестируются без окна на фейковых событиях ядра. Перед сдачей M6 ручная проверка по правилу владельца: тёмная и светлая темы, ширина окна около 1000 px, библиотека на 200 расширений, группа на 30 расширений, массовое назначение на 1000 профилей, все состояния строки и все ошибки раздела 11 вызваны и просмотрены. Отдельно с заблокированными зашифрованными профилями: счётчики с иконкой `lock`, строки в диалогах удаления (8.4), пропуски в массовых действиях, строки проверки ссылок в инспекторе после разблокировки (8.5).

## Открытые вопросы

1. **Режим «уникальный ID на профиль» для Chromium.** Исследование 06 предлагало его как опцию: ID расширения разный в разных профилях, сайт не видит одинаковый ID. Главный документ требует ID как в магазине, и в v1 режима нет. Нужен ли он владельцу позже? Моё мнение: нет, ID, которого нет в магазине, сам выглядит странно.
2. **Пользователи, которым нужно прокси-расширение.** Решено в главном документе §11 и §19 п. 19: жёсткий блок, переключателя нет.
3. **Логотипы Chrome Web Store и addons.mozilla.org.** Решено в главном документе §14: логотип Firefox у источника addons.mozilla.org можно сразу, логотип Chrome Web Store только с письменного разрешения Google, до него название и наш нейтральный знак типа (раздел 12 п. 7).
