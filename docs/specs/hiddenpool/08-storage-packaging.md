# 08. Хранение, секреты, экспорт, поставка и обновления

Дата: 2026-12-13. Главный документ: [../2026-12-13-hiddenpool-design.md](../2026-12-13-hiddenpool-design.md), разделы 2 (цель 10), 3, 7, 12, 13, 13.1, 15, 16 и 18. Если этот документ расходится с главным, верен главный.

## Зачем этот документ

Здесь описано, где HiddenPool держит данные на диске и как устроена база, как шифруются секреты, как профили и маршруты переезжают между машинами, что лежит в корзине и когда оттуда исчезает. Вторая половина документа про поставку: установщик для Windows x64, портативная сборка, обновления приложения, наш подписанный индекс движков, сайдкаров и баз, лицензии, экран «О программе» и релизный CI. Цель: инженер планирует и пишет эти части, не задавая вопросов.

Соседние спецификации: [01-architecture](01-architecture.md) (процессы, файл состояния, шина команд), [02-engines](02-engines.md) (скачивание и распаковка движков, раскладка папки профиля), [03-network](03-network.md) (параметры маршрутов и какие из них секретны), [04-fingerprints](04-fingerprints.md) (содержимое идентичности), [05-extensions](05-extensions.md) (таблицы и файлы расширений), [06-mcp-automation](06-mcp-automation.md) (токены, права, журнал), [07-ui](07-ui.md) (экраны), [09-profile-encryption](09-profile-encryption.md) (шифрование профилей паролем). Этот документ задаёт физическое хранение их данных и общие правила, а форму данных своих областей задают они. Видимые тексты интерфейса ведёт 07-ui: тексты в этом документе — черновики ключей i18n (раздел 12), и если они расходятся с 07-ui, верен 07-ui.

Шифрование профилей целиком описывает 09-profile-encryption, она единственный владелец его подробностей. Здесь только то, что из него касается этого документа: открытые колонки профиля и таблицы шифрования (2.4, 2.5), резервные копии без сеансовых обёрток (2.2, 2.11), смена ключа и сброс секретов (3.6, 3.7), правило пароля (3.4), экспорт и импорт зашифрованных профилей (4), корзина (5), папка облачной синхронизации и перенос папки профилей (1.3, 1.6), обновление, которое ждёт шифрования (7.5), WinFsp в поставке и лицензиях (6, 10). Подробности — по ссылкам на разделы 09.

Обозначения:
- **решение исполнителя спецификации** — ни главный документ, ни исследования вопрос не закрывают; рядом одна строка с причиной;
- **проверить на спайке M0** — до реализации нужен прототип; полный список в разделе 14.

---

## 1. Каталоги данных

### 1.1 Один корень на Windows

Все данные приложения лежат в одном корне данных `%LOCALAPPDATA%\HiddenPool`: база, `settings.toml`, профили, движки, внешние программы, расширения и гео-базы (главный документ §13). Корня в `%APPDATA%` (Roaming) нет: база с перемещаемым профилем Windows уехала бы на другой компьютер без данных браузеров и движков. В других спецификациях встречаются имена «config root» и «local root»: оба означают этот корень данных.

Две папки внутри корня данных можно перенести на другой диск (1.6): корень профилей и корень компонентов (папки `engines\` и `sidecars\`, движки и внешние программы). Одна версия Camoucat занимает около 2,6 ГБ, поэтому на маленьком системном диске нужен перенос и движков, а не только профилей.

Программа ставится отдельно, в `%LOCALAPPDATA%\Programs\HiddenPool` (раздел 6.3). Папка программы никогда не совпадает с корнем данных и не лежит внутри него.

```
%LOCALAPPDATA%\HiddenPool\      корень данных
  hiddenpool.db                 база SQLite (WAL)
  hiddenpool.db-wal
  hiddenpool.db-shm
  settings.toml                 то, что нужно до открытия базы или относится к этой машине (01-architecture §13)
  instance.lock                 замок экземпляра (1.5)
  restore-pending.json          есть, только пока ждёт восстановление копии (2.11)
  folder-move.json              есть, только пока идёт перенос папки (1.6)
  profiles\                     корень профилей; его можно перенести (1.6)
    <dir_name>\                 папка профиля (`profile.dir_name`, по умолчанию = id)
      browser\                  незашифрованный профиль: user-data-dir AliasMode или каталог профиля Camoucat; подпапки задают 02-engines и 05-extensions
      downloads\                незашифрованный профиль, постоянный и одноразовый: папка загрузок браузера (`ProfilePaths.downloads`; её выставляет адаптер, 02-engines; читает `download_list`, 06 §8.5)
      sealed\  work\            зашифрованный профиль: архив с копиями конверта и настроек, рабочая копия (загрузки в `work\downloads\`); раскладка в 09 §4.2
    .purge\<profile-uuid>\      папки, ожидающие окончательного удаления (раздел 5)
    .import-<job-id>\           временные папки импорта (4.7)
  engines\<engine-id>\<version>\       корень компонентов, движки; раскладку внутри задаёт 02-engines §5.4; переносится вместе с sidecars\ (1.6)
  sidecars\<sidecar-id>\<version>\     корень компонентов, программы сети (03-network §12)
  mnt\                          запасные точки монтирования тома «в памяти» и пробы WinFsp, только пустые каталоги (09 §8.3, §8.8)
  extensions\                   библиотека расширений (05-extensions, раздел 4)
  geo\                          базы DB-IP Lite (раздел 8)
  fpdata\<version>\             пакет данных отпечатков, три последние версии (04-fingerprints §5.2)
  cache\hostprobe\              кэш пробы движка Camoucat (04-fingerprints §4.2)
  net\tor\<route_id>\           state\ и cache\ клиента Tor маршрута (03-network §5.7)
  index\                        engine-index.json и его подписи (8.4)
  exchange\in\  exchange\out\     папка обмена файлами с агентами MCP (06-mcp-automation §1)
  downloads\                    недокачанные файлы, докачка по Range
  updates\                      пакеты обновлений, update-state.json, rollback\ (раздел 7)
  backups\daily\
  backups\pre-migrate\
  backups\pre-update\
  backups\pre-restore\
  audit.db  audit.db-wal  audit.db-shm    журнал аудита (2.10)
  run\                          файл состояния процессов (формат в 01-architecture); только в запасном варианте — одноразовый конфиг hysteria `hy-*.yaml`, удаляется сразу после чтения (главный документ §9, 03-network §5.8)
  logs\                         логи приложения и воркеров; logs\memfs\ — логи процессов memfs (09 §5.5)
```

Логи пишет `tracing-appender` 0.2.5 с суточной ротацией; имена файлов и сколько их хранится, задаёт 01-architecture §12.1 (приложение 7 файлов, воркер 3 файла на маршрут). Что в логи нельзя писать (секреты, адреса страниц), задаёт главный документ §13 и 01-architecture §12.2. Журнал движка зашифрованного профиля лежит не в `logs\`, а в его рабочей копии и уходит в архив (09 §4.2, §5.5).

Папку профиля создаёт адаптер движка при первом запуске (02-engines). База не требует, чтобы папка существовала: так пакетное создание тысячи профилей не трогает диск. У зашифрованного профиля вне `sealed\` и `work*\` файлов нет (09 §4.2).

### 1.2 macOS (есть) и Linux (второй этап)

| | macOS | Linux |
|---|---|---|
| Корень данных | `~/Library/Application Support/HiddenPool/` | `$XDG_DATA_HOME/hiddenpool/` (по умолчанию `~/.local/share/hiddenpool/`) |
| Движки | `engines.noindex\…` внутри корня компонентов: суффикс прячет копии браузеров от Spotlight | `engines/…` |
| Копии браузеров для Dock | `open.noindex/<id профиля>/<имя>.app` рядом с движками: клон APFS с именем и значком профиля. Живёт, пока профиль открыт, места почти не занимает и не попадает в Time Machine. Из Dock и Finder браузер в клоне не запустится: программой в `Info.plist` названа `nothing`, которая ничего не делает, а браузер внутри запускает сам HiddenPool. У профилей с паролем и одноразовых клона нет (09 §6.5), на macOS 13 и 14 его нет ни у кого: там не проверено, работает ли браузер из клона, у которого самый большой файл общий с оригиналом | нет |
| Загрузки | `downloads/` внутри корня, как на Windows | `$XDG_CACHE_HOME/hiddenpool/downloads/` |
| Логи | `logs/` внутри корня, как на Windows | `$XDG_STATE_HOME/hiddenpool/logs/` |
| Секреты | Связка ключей «Вход», своя запись на каждый корень данных | Secret Service; без него режим пароля (3.4) |

Как и на Windows, корень данных один: всё своё программа держит в нём, и удаление стирает одну папку. На Linux база лежит в `XDG_DATA_HOME`, а не в `XDG_CONFIG_HOME`: это данные, а не настройки (решение исполнителя спецификации). Маленький `settings.toml` для того, что нужно до открытия базы (01-architecture §13), лежит в том же корне данных.

Все пути вычисляет только `hp-platform::paths`. Остальные крейты получают готовую структуру `DataRoots { data, profiles, components, mode }` и сами путей не строят. Системная папка берётся из `directories` 6.0.0 через `BaseDirs::data_local_dir()`: Local AppData на Windows, `~/Library/Application Support` на macOS, `$XDG_DATA_HOME` на Linux. `ProjectDirs` не подходит: на Windows он добавляет к пути подпапки `config` и `data`.

### 1.3 Как выбираются корни при запуске

Первое подходящее правило побеждает:

| # | Условие | Корень данных | Режим секретов при создании хранилища |
|---|---|---|---|
| 1 | аргумент `--data-dir <dir>` | `<dir>` | системное хранилище ключей |
| 2 | переменная окружения `HIDDENPOOL_DATA_DIR=<dir>` | `<dir>` | системное хранилище ключей |
| 3 | рядом с exe лежит файл `portable.flag` | `<exe dir>\data` | пароль (3.4) |
| 4 | иначе | `%LOCALAPPDATA%\HiddenPool` | системное хранилище ключей |

- Режим секретов фиксируется в базе при создании хранилища секретов (`vault_meta.mode`) и дальше не зависит от способа запуска. Портативную папку можно открыть через `--data-dir`, она всё равно попросит пароль.
- Корень профилей по умолчанию `<корень данных>\profiles`, после переноса — значение ключа `paths.profiles_dir` в `settings.toml`. Корень компонентов по умолчанию сам корень данных (в нём папки `engines\` и `sidecars\`), после переноса — значение `paths.components_dir`. Оба ключа относятся к этой машине, поэтому лежат в `settings.toml` (правило размещения 01-architecture §13; 1.6).
- Подкоманды, которые запускает само приложение (`net-worker`, `memfs`), получают пути явно: аргументами или через stdin (09 §8.7). Мост `hiddenpool mcp` запускает MCP-клиент без аргументов, поэтому мост вычисляет корень данных по тем же правилам. Так же поступает `hiddenpool cli`: по корню данных он находит канал `-ctl` своего экземпляра (01-architecture §7.8). Если приложение работает с `--data-dir`, сниппеты конфигов MCP-клиентов (06-mcp-automation §11; автоматической записи в конфиги в v1 нет) содержат тот же `--data-dir` в команде моста.
- Режим приложения (установка, портативный, свой каталог), корень данных, корень профилей и корень компонентов показаны в «О программе» (10.5).

Проверки при старте, до открытия базы:

| Проверка | Как | Что видит пользователь |
|---|---|---|
| Корень данных создаётся и в нём можно писать | создать и удалить временный файл | «Нет доступа на запись в папку `<path>`. Проверьте права или запустите HiddenPool из другой папки.» Выход |
| Корень данных не на сетевом диске | `GetDriveTypeW` (`DRIVE_REMOTE`) и пути `\\server\…` | «База не может лежать на сетевом диске `<path>`: SQLite в режиме WAL там работает ненадёжно. Укажите локальную папку.» Выход |
| Портативная сборка не запущена из временной папки | путь exe внутри `%TEMP%` | «Похоже, HiddenPool запущен прямо из zip-архива. Распакуйте архив целиком в постоянную папку и запустите оттуда, иначе данные пропадут.» Выход |
| Перенесённый корень профилей или компонентов доступен | путь существует и в нём можно писать | не выход: в сводке danger «Папка `<path>` недоступна: диск `<X:>` не подключён или нет прав. Профили не запустятся, пока папка недоступна.» `[Открыть настройки хранилища]`. Запуск профилей (а при недоступном корне компонентов и проверки маршрутов) отвечает тем же текстом; уборка корзины и восстановление после сбоя (09 §7.5) этой папки не трогают |
| Корень данных или корень профилей в папке облачной синхронизации (портативная папка или `--data-dir` внутри OneDrive и подобных; 1.6) | `hp-platform::fs::cloud_sync_root` | не выход: одно предупреждение за запуск «Папка `<path>` лежит в `<OneDrive>`. Облачная синхронизация меняет файлы базы и браузеров во время работы и может их испортить; зашифрованные профили там работают только в режиме «в памяти». Перенесите папку вне `<OneDrive>`.» Запуск зашифрованных профилей «на диске» в такой папке запрещён (09 §7.1) |
| Свободное место в корне данных | `fs4::available_space` (`fs4` 1.1.1) | меньше 1 ГБ: предупреждение в сводке «На диске `<X:>` осталось `<N>` МБ. Скачивание движков и резервные копии отключены.» |

### 1.4 Портативный режим

- Портативный zip (6.5) содержит `hiddenpool.exe` и пустой файл `portable.flag`. Всё, что пишет приложение, лежит в `data\` рядом с exe, включая движки (около 2,6 ГБ на версию Camoucat).
- Секреты защищены паролем (3.4), а не Диспетчером учётных данных Windows: так папку можно унести на другой компьютер и открыть там. Правило этого пароля то же, что у пароля профиля и пароля экспорта: не короче 15 символов (главный документ §13.1, 3.4).
- Приложение не пишет в реестр: нет автозапуска (переключатель скрыт), нет записи об удалении, нет ярлыков. Системные уведомления Windows для неупакованных приложений требуют зарегистрированного AppUserModelID; в портативном режиме мы его не регистрируем и показываем уведомления всплывающей подсказкой трея (решение исполнителя спецификации: портативная сборка не должна оставлять следов в реестре).
- Две копии портативной папки работают независимо: у каждой свой замок и свой `instance-id` (1.5).
- При первом запуске, если на диске меньше 6 ГБ свободно, показывается: «На диске `<X:>` свободно `<N>` ГБ. Одна версия движка Camoucat занимает около 2,6 ГБ.»

### 1.5 Один экземпляр на корень данных

- Замок: файл `instance.lock` в корне данных, эксклюзивная блокировка `std::fs::File::try_lock()` (стабильна в std с Rust 1.89) на всё время жизни процесса интерфейса. ОС снимает её при смерти процесса, поэтому «зависших» замков не бывает.
- `instance-id` (в 01-architecture он называется `inst`): первые 16 шестнадцатеричных символов SHA-256 от строки `<SID пользователя>|<канонический путь корня данных в нижнем регистре>` (01-architecture §7.1). Им же пользуются другие области для имён каналов (01-architecture §7.1, 06-mcp-automation §3.4).
- Если замок занят, второй процесс подключается к каналу управления `\\.\pipe\hiddenpool-<instance-id>-ctl` (01-architecture §7.8; доступ только текущему пользователю, DACL выставляет `hp-platform`), вызывает `app.activate { argv }` и ждёт ответ до 3 секунд. Первый экземпляр показывает окно. Второй выходит с кодом 0.
- Нет ответа за 3 секунды: системное окно сообщения (`hp-platform::msgbox`, `MessageBoxW`) «HiddenPool уже запущен, но не отвечает. Завершите его в диспетчере задач и запустите снова.» и выход с кодом 1.
- Подкоманды `net-worker`, `memfs`, `mcp` и `cli` замок не берут. Служебные подкоманды разделов 6 и 7 (`instance-status`, `uninstall-cleanup`, `rollback-apply`) пробуют взять замок: первые две при занятом замке выходят с кодом 3, `rollback-apply` ждёт его до 30 с и иначе выходит с кодом 2 (7.7).

Коды выхода служебных подкоманд: 0 успех, 1 ошибка, 2 истекло ожидание, 3 приложение запущено, 4 работают процессы HiddenPool из файла состояния (только `uninstall-cleanup`, 6.4).

### 1.6 Перенос папки профилей и папки движков

Главный документ §13 разрешает перенести на другой диск две папки: корень профилей и корень компонентов (движки и внешние программы, папки `engines\` и `sidecars\`). Остальное в корне данных не переносится: база, настройки, расширения, гео-базы, индекс, резервные копии и логи занимают немного. Перенос выполняет `hp-core::storage_move`, одновременно идёт только один перенос. Кнопки `[Перенести…]` у обеих папок и `[Вернуть в папку по умолчанию]` у перенесённой — в Настройках → Хранилище (07-ui §8.2). В портативном режиме перенос недоступен и кнопок нет: всё лежит рядом с exe (1.4), а абсолютный путь в `settings.toml` сломал бы папку, унесённую на другой компьютер (решение исполнителя спецификации; так же в 02-engines §5.14 и 07-ui §8.2).

| | Корень профилей | Корень компонентов |
|---|---|---|
| Что переносится | папка профилей целиком, вместе с `.purge\` | папки `engines\` и `sidecars\` |
| Ключ в `settings.toml` | `paths.profiles_dir` (пусто: `<корень данных>\profiles`) | `paths.components_dir` (пусто: корень данных) |
| Условия начала | ни один профиль не запущен; не идут экспорт, импорт, очистка корзины, шифрование и снятие шифрования; у зашифрованных профилей нет открытых рабочих копий и живых `memfs` (список состояний и текст — 09 §7.7) | ни один процесс не запущен из `engines\` и `sidecars\`: ни один профиль, ни один воркер с внешними программами (Xray, hysteria, lyrebird), в том числе для проверки маршрута; не идут скачивание, установка и удаление движков и внешних программ; полный список проверок и тексты — 02-engines §5.14 |
| Что заблокировано на время переноса | запуск профилей, экспорт, импорт, очистка корзины, шифрование; подпись «Идёт перенос папки профилей» | запуск профилей, запуск и проверки маршрутов с внешними программами, скачивание, установка и удаление компонентов; подпись «Идёт перенос папки движков» |
| Почему переключение — один ключ | пути профилей в базе относительные (`profile.dir_name`) | `component_install.rel_path` считается от корня компонентов (2.5), квитанция `install.json` хранит пути внутри своего каталога (02-engines §5.4) |

**Проверка цели:**

| Условие | Что видит пользователь |
|---|---|
| Папка не существует или пуста. У корня компонентов целью может быть и корень данных (возврат на место по умолчанию): тогда в нём не должно быть `engines\` и `sidecars\` | «Выберите пустую папку: в `<path>` уже есть файлы.» |
| Локальный диск (`DRIVE_FIXED` или `DRIVE_REMOVABLE`) | «Папку нельзя перенести на сетевой диск.» |
| Цель не внутри текущей папки, не внутри папки программы и не внутри другой переносимой папки (корня профилей, `engines\`, `sidecars\`); текущая папка не внутри цели | «Новая папка не может лежать внутри `<path>`.» |
| Свободно не меньше размера папки × 1,1 + 1 ГБ | «На диске `<X:>` нужно `<N>` ГБ, свободно `<M>` ГБ.» |
| Папка облачной синхронизации: префиксы из переменных `OneDrive`, `OneDriveConsumer`, `OneDriveCommercial`, папка `Dropbox` в профиле пользователя и Cloud Files API (`hp-platform::fs::cloud_sync_root`, 09 §7.1) | Корень профилей, есть зашифрованные профили в режиме «на диске»: перенос не начинается, код `CLOUD_SYNC_FOLDER`, текст 09 §7.7 (главный документ §13.1: в такой папке режим «на диске» недоступен). Корень профилей без таких профилей: предупреждение «Облачная синхронизация меняет файлы браузеров во время работы и портит их. Лучше выбрать папку вне OneDrive.» Корень компонентов: перенос не начинается, текст 02-engines §5.14 («Папку движков нельзя держать в `<OneDrive>`…»): клиент синхронизации может оставить вместо файлов движков заглушки, которые без сети не откроются |
| Том без прав доступа (FAT32, exFAT; `hp-platform::fs::volume_caps`) | Только корень профилей и только если есть зашифрованные профили в режиме «на диске»: перенос разрешён, в диалоге предупреждение 09 §7.7 |

**Зашифрованные профили.** Пароль для переноса не нужен: в их папках лежат только шифротексты `sealed\` (09 §7.7). Файлы `seal.lock` не копируются: это пустые файлы блокировки, их создаёт тот, кто берёт блокировку. При переносе на другой том приложение держит `seal.lock` каждого зашифрованного профиля в старой папке во время копирования и проверки и отпускает перед переключением. При переносе на тот же том блокировки только проверяются и отпускаются перед `rename`: Windows не переименует каталог, в котором открыт файл. Запуск и уборка в это время и так заблокированы переносом. Запасная точка монтирования `mnt\` (09 §8.3) остаётся в корне данных.

**Состояния:**

| Состояние | Что происходит | Журнал `folder-move.json` |
|---|---|---|
| Copying | Тот же том (`method: "rename"`): `std::fs::rename` переносимых папок; у корня компонентов их две, `engines\` и `sidecars\`, и если вторая не переименовалась, первая возвращается. Другой том (`method: "copy"`): копирование дерева с прогрессом (байты и файлы), можно отменить | `{"v":1,"folder":"profiles","method":"copy","from":…,"to":…,"phase":"copying"}`; `folder`: `profiles` или `components` |
| Verifying | Сравнение числа файлов и суммы размеров | то же |
| Switching | Атомарная запись `settings.toml`: `paths.profiles_dir` или `paths.components_dir` = `<to>` (01-architecture §13); при возврате на место по умолчанию ключ очищается | `"phase":"switched"` |
| CleaningOld | Удаление старых папок (после rename нечего удалять) | `"phase":"cleaning"` |
| Done | Журнал удаляется | — |

Журнал пишется с `fsync` перед каждой сменой фазы.

**Сбои:**

| Сбой | Обнаружение | Что видит пользователь | Восстановление |
|---|---|---|---|
| Ошибка копирования (нет доступа, нет места, путь слишком длинный) | ошибка ввода-вывода | «Не удалось скопировать `<path>`: `<причина>`. Файлы остались в старой папке.» | частичная копия в цели удаляется, настройка не меняется |
| Отмена | кнопка | «Перенос отменён. Файлы остались в старой папке.» | то же |
| Падение приложения в фазе copying или verifying | при старте найден журнал | «Перенос папки прервался. Файлы остались в `<from>`.» | `method: "copy"`: скопированное в цель удаляется. `method: "rename"`: то, что уже переименовано, переименовывается обратно, ничего не удаляется (исправлено: раньше при сбое сразу после `rename` уборка удалила бы содержимое цели, то есть все профили). Журнал удаляется |
| Падение в фазе switched или cleaning | при старте найден журнал | «Перенос завершён, старая папка удаляется.» | удаление старых папок продолжается в фоне |
| Часть старых файлов не удаляется (заняты) | ошибка удаления | «Старая папка удалена не полностью: `<N>` файлов заняты другой программой. Удалите `<from>` вручную.» | журнал удаляется, остаток не трогаем |

Длинные пути (у Chromium вложенные папки Service Worker легко превышают 260 символов) работают, потому что `std::fs` на Windows сам переводит длинные пути в форму `\\?\`. Тест с путём длиннее 260 символов обязателен (раздел «Тесты»).

---

## 2. База SQLite

### 2.1 Крейты и версии

| Крейт | Версия | Зачем |
|---|---|---|
| `rusqlite` | `=0.42.0`, фича `bundled` | доступ к SQLite |
| `rusqlite_migration` | `=2.8.0` | миграции по `PRAGMA user_version` |

Почему не последняя `rusqlite` 0.44.0: `arti-client` 0.49 (Tor в `net-worker`) тянет `tor-dirmgr` 0.49, а тот требует `rusqlite >=0.36, <0.43`. `net-worker` живёт в том же `hiddenpool.exe`, а Cargo допускает в одном бинарнике только одну версию `libsqlite3-sys` (у неё `links = "sqlite3"`). `rusqlite_migration` 2.9.0 требует `rusqlite ^0.43`, поэтому берём 2.8.0, которая требует `^0.42`. `rusqlite` обновляется только вместе с `arti-client`. Сборку проверить на спайке M0. Если версии разойдутся, воркер выносится в отдельный бинарник `hiddenpool-net.exe` (главный документ §9), и ограничение снимается: Cargo проверяет `links` в пределах одного графа разрешения, поэтому `hiddenpool-net.exe` собирается из отдельного workspace со своим `Cargo.lock` (01-architecture §2.2), и у каждого бинарника своя `libsqlite3-sys`. Релизный CI (11.3) тогда собирает оба workspace, а `cargo deny` и `cargo about` проходят по обоим.

### 2.2 Файл, PRAGMA и порядок открытия

На каждом соединении:

| PRAGMA | Значение | Зачем |
|---|---|---|
| `journal_mode` | `WAL` (ставится один раз, сохраняется в файле) | читатели не мешают писателю |
| `synchronous` | `FULL` | после сбоя питания не теряется подтверждённая транзакция; цену fsync гасит групповая фиксация (2.7). Решение исполнителя спецификации: в базе секреты и настройки, надёжность важнее скорости |
| `foreign_keys` | `ON` | внешние ключи |
| `busy_timeout` | `5000` | антивирус или чужая программа ненадолго держит файл |
| `temp_store` | `MEMORY` | |
| `trusted_schema` | `OFF` | функции из схемы не исполняются |
| `cache_size` | `-16384` (16 МиБ) | |
| `wal_autocheckpoint` | `1000` | |
| `journal_size_limit` | `67108864` | WAL не растёт бесконечно |
| `secure_delete` | `ON` (соединение писателя) | удалённые строки затираются нулями в файле базы: сеансовые обёртки ключей зашифрованных профилей (09 §3.7), секреты удалённых маршрутов, настройки удалённых профилей. В кадрах WAL прежнее остаётся до перезаписи, поэтому вслед за тем, что не должно уцелеть, журнал опустошается целиком (`Store::wipe_journal`). Решение исполнителя спецификации: одно правило для всех удалений вместо включения по заданию |

`application_id` = `0x48504442` (`HPDB`) записывается при создании файла. `user_version` ведёт `rusqlite_migration`.

Порядок открытия:
1. Если есть `restore-pending.json`, применить восстановление (2.11).
2. Открыть соединение писателя.
3. Проверить `application_id`: не ноль и не наш, значит файл чужой.
4. `PRAGMA quick_check`: на базе в 100 МБ это меньше секунды.
5. Сравнить `user_version` с последней известной миграцией: больше, значит база новее приложения; меньше, значит сделать копию `backups\pre-migrate\` и применить миграции.
6. Открыть пул читателей, запустить актор (2.7).

Контрольная точка WAL: после 30 секунд без записи `PRAGMA wal_checkpoint(PASSIVE)`, при обычном выходе и при завершении сеанса Windows `wal_checkpoint(TRUNCATE)`. Тогда после выхода остаётся один файл базы, и копия папки данных, снятая вручную, цельная.

### 2.3 Соглашения схемы (для всех областей)

Эти правила обязательны и для таблиц, которые описывают другие спецификации.

- Все таблицы `STRICT`.
- Имена таблиц в единственном числе (`profile`, `route`), как уже сделано в 05-extensions.
- Идентификаторы сущностей, которые видит пользователь или которые попадают в экспорт: UUID v4 строкой в нижнем регистре (`uuid` 1.29.3, фича `v4`), `CHECK (length(id) = 36)`. Внутренние таблицы могут иметь `INTEGER PRIMARY KEY`.
- Время: `INTEGER`, миллисекунды от Unix epoch в UTC, имена `*_at`.
- Логические значения: `INTEGER CHECK (x IN (0,1))`.
- JSON: `TEXT CHECK (json_valid(x))` и рядом целое `*_schema` с версией формы. Форму задаёт спецификация области, `hp-domain` проверяет значение до записи.
- Уникальность имён без учёта регистра: колонка `name_key` = имя после нормализации NFC и `str::to_lowercase()`, на ней `UNIQUE`. `COLLATE NOCASE` не годится: SQLite сравнивает без регистра только ASCII, «Группа» и «группа» для него разные.
- Расширяемые перечисления (движок, тип маршрута) без `CHECK`: их проверяет `hp-domain`. Иначе каждое новое значение (Fury, TUIC) потребует перестройки таблицы. Закрытые наборы (режим, источник, да или нет) с `CHECK`.
- Каждая колонка `profile_id` ссылается на `profile(id) ON DELETE CASCADE`.
- Секреты никогда не лежат в обычных колонках, только в таблице `secret` (3.5).
- Каждая миграция одной области в своём файле (2.6).

### 2.4 Таблицы, которыми владеет этот документ

Миграция `0001_core.sql`:

```sql
CREATE TABLE setting (
  key        TEXT PRIMARY KEY,
  value      TEXT NOT NULL CHECK (json_valid(value)),
  updated_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE profile_group (
  id         TEXT PRIMARY KEY CHECK (length(id) = 36),
  name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
  name_key   TEXT NOT NULL UNIQUE,
  color      TEXT NOT NULL,                 -- токен палитры из 07-ui
  position   INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE profile_stage (                -- этапы профилей (07-ui §3.17)
  id         TEXT PRIMARY KEY CHECK (length(id) = 36),
  name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 40),
  name_key   TEXT NOT NULL UNIQUE,
  color      TEXT NOT NULL,                 -- токен палитры меток из 07-ui §16.5
  position   INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE profile (
  id             TEXT PRIMARY KEY CHECK (length(id) = 36),
  name           TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
  name_key       TEXT NOT NULL,             -- сортировка и поиск, не уникально
  group_id       TEXT REFERENCES profile_group(id) ON DELETE SET NULL,
  stage_id       TEXT REFERENCES profile_stage(id) ON DELETE SET NULL,   -- NULL: без этапа; у зашифрованного всегда NULL (значение в блоке настроек)
  pinned         INTEGER CHECK (pinned IN (0,1)),                       -- закреплён (07-ui §3.17); у зашифрованного NULL
  sealed         INTEGER NOT NULL DEFAULT 0 CHECK (sealed IN (0,1)),   -- 1: зашифрованный профиль (09 §5.1)
  note           TEXT DEFAULT '' CHECK (length(note) <= 20000),
  engine         TEXT,                      -- 'aliasmode' | 'camoucat'; проверяет hp-domain
  engine_version TEXT,                      -- закреплённая версия из индекса (раздел 8)
  route_id       TEXT REFERENCES route(id) ON DELETE RESTRICT,   -- «без маршрута» = встроенный Direct с фиксированным id (03-network §5.1, §13)
  kind           TEXT CHECK (kind IN ('persistent','disposable')),   -- тип: постоянный или одноразовый (главный документ §7)
  launch_mode    TEXT CHECK (launch_mode IN ('normal','managed')),   -- режим запуска: обычный или управляемый (главный документ §6.1, 06 §8.1)
  skip_direct_prompt INTEGER CHECK (skip_direct_prompt IN (0,1)),    -- «Не спрашивать для этого профиля» при launch.direct_policy = ask (2.9)
  launch         TEXT CHECK (json_valid(launch)),      -- окно, стартовые URL; форма в 02-engines
  launch_schema  INTEGER,
  dir_name       TEXT NOT NULL UNIQUE,      -- имя папки в корне профилей, по умолчанию = id
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  last_launch_at INTEGER,
  last_stop_at   INTEGER,
  last_exit      TEXT CHECK (last_exit IS NULL OR json_valid(last_exit)),  -- причина последней остановки
  deleted_at     INTEGER,                   -- не NULL: профиль в корзине (раздел 5)
  CHECK (sealed = 1 OR (engine IS NOT NULL AND engine_version IS NOT NULL AND route_id IS NOT NULL
                        AND pinned IS NOT NULL AND kind IS NOT NULL AND launch_mode IS NOT NULL AND skip_direct_prompt IS NOT NULL
                        AND launch IS NOT NULL AND launch_schema IS NOT NULL
                        AND note IS NOT NULL))   -- 09 §5.1
) STRICT;
CREATE INDEX profile_by_group  ON profile(group_id) WHERE deleted_at IS NULL;
CREATE INDEX profile_by_stage  ON profile(stage_id) WHERE deleted_at IS NULL;
CREATE INDEX profile_by_route  ON profile(route_id);
CREATE INDEX profile_by_engine ON profile(engine, engine_version);
CREATE INDEX profile_by_name   ON profile(name_key);
CREATE INDEX profile_in_trash  ON profile(deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE identity (
  profile_id   TEXT PRIMARY KEY REFERENCES profile(id) ON DELETE CASCADE,
  seed         TEXT NOT NULL,
  data_version TEXT NOT NULL,
  schema       INTEGER NOT NULL,
  payload      TEXT NOT NULL CHECK (json_valid(payload)),   -- форма в 04-fingerprints
  -- ключи поиска (04-fingerprints §3.5): пишутся вместе с payload, значения даёт hp_fingerprint::search::search_keys
  fp_os_family  TEXT NOT NULL,              -- windows | macos | linux; проверяет hp-domain
  fp_foreign_os INTEGER NOT NULL CHECK (fp_foreign_os IN (0,1)),
  fp_time_zone  TEXT NOT NULL,              -- IANA, например Europe/Berlin
  fp_language   TEXT NOT NULL,              -- BCP 47, например de-DE
  fp_country    TEXT,                       -- ISO 3166-1 alpha-2; NULL, если страна не задана
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX identity_by_seed ON identity(seed);

CREATE TABLE identity_history (             -- 5 последних заменённых идентичностей (04-fingerprints §3.5)
  id          TEXT PRIMARY KEY CHECK (length(id) = 36),   -- history_id в MCP (06-mcp-automation fingerprint_restore)
  profile_id  TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  schema      INTEGER NOT NULL,
  payload     TEXT NOT NULL CHECK (json_valid(payload)),  -- как в identity: сид и data_version внутри
  reason      TEXT NOT NULL,              -- regenerate | restore | align | expert_edit | host_changed | import; проверяет hp-domain
  replaced_at INTEGER NOT NULL
) STRICT;
CREATE INDEX identity_history_by_profile ON identity_history(profile_id, replaced_at DESC);

CREATE TABLE selfcheck_report (             -- 10 последних отчётов самопроверки (04-fingerprints §11.5)
  id          INTEGER PRIMARY KEY,
  profile_id  TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  run_at      INTEGER NOT NULL,
  report      TEXT NOT NULL CHECK (json_valid(report)),   -- SelfCheckReport, форма в 04-fingerprints §11.5
  report_schema INTEGER NOT NULL
) STRICT;
CREATE INDEX selfcheck_report_by_profile ON selfcheck_report(profile_id, run_at DESC);

CREATE TABLE tag (
  id       INTEGER PRIMARY KEY,
  name     TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
  name_key TEXT NOT NULL UNIQUE
) STRICT;

CREATE TABLE profile_tag (
  profile_id TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  tag_id     INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
  PRIMARY KEY (profile_id, tag_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX profile_tag_by_tag ON profile_tag(tag_id);

CREATE TABLE secret (
  owner_kind  TEXT NOT NULL CHECK (owner_kind IN ('route','subscription','app')),
  owner_id    TEXT NOT NULL,
  field       TEXT NOT NULL,
  key_version INTEGER NOT NULL,
  nonce       BLOB NOT NULL CHECK (length(nonce) = 12),
  ciphertext  BLOB NOT NULL CHECK (length(ciphertext) BETWEEN 16 AND 65552),
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (owner_kind, owner_id, field)
) STRICT, WITHOUT ROWID;

CREATE TABLE vault_meta (
  id               INTEGER PRIMARY KEY CHECK (id = 1),
  mode             TEXT NOT NULL CHECK (mode IN ('os_keychain','passphrase')),
  key_version      INTEGER NOT NULL CHECK (key_version >= 1),
  check_nonce      BLOB NOT NULL CHECK (length(check_nonce) = 12),
  check_ciphertext BLOB NOT NULL,
  kdf_m_kib        INTEGER,
  kdf_t            INTEGER,
  kdf_p            INTEGER,
  kdf_salt         BLOB,
  wrap_nonce       BLOB,
  wrapped_dek      BLOB,
  created_at       INTEGER NOT NULL,
  rotated_at       INTEGER,
  CHECK (
    (mode = 'os_keychain' AND kdf_salt IS NULL AND wrap_nonce IS NULL AND wrapped_dek IS NULL)
    OR
    (mode = 'passphrase' AND kdf_m_kib IS NOT NULL AND kdf_t IS NOT NULL AND kdf_p IS NOT NULL
     AND length(kdf_salt) = 16 AND length(wrap_nonce) = 12 AND length(wrapped_dek) = 48)
  )
) STRICT;
```

Пояснения:
- `profile.route_id` ссылается на таблицу `route` из миграции `0002_network.sql` (2.5). Это допустимо: SQLite проверяет внешние ключи при изменении строк, а не при создании таблицы, а на новой базе обе миграции применяются вместе, до первой записи.
- **Зашифрованный профиль** (`sealed = 1`) хранит открыто только `id`, `name`, `name_key`, `group_id`, `dir_name`, `created_at`, `updated_at`, `deleted_at` (главный документ §7, 09 §5.1). Колонки `engine`, `engine_version`, `route_id`, `stage_id`, `pinned`, `kind`, `launch_mode`, `skip_direct_prompt`, `launch`, `launch_schema`, `note` и `last_*` у него `NULL`: их значения лежат в зашифрованном блоке настроек (09 §5.2). Этап и закрепление закрыты по решению владельца: без пароля видны только имя, группа, состояние и замок (главный документ §5). Флажок `skip_direct_prompt` закрыт вместе с маршрутом: открытый, он подсказывал бы, что профиль ходит в сеть без маршрута. Поэтому эти колонки без `NOT NULL`, а обязательность у незашифрованного профиля задаёт `CHECK` таблицы. `hp-domain` дополнительно проверяет обратное: у `sealed = 1` все эти колонки `NULL`, иначе открытые настройки попали бы в базу. Строк `identity`, `identity_history`, `selfcheck_report`, `profile_tag`, `profile_extension_group`, `profile_extension_item`, `traffic_daily` у зашифрованного профиля нет: история отпечатков и отчёты самопроверки лежат в блоке настроек (04-fingerprints §3.6), трафик тоже (03-network §3.8). Колонку и проверку вносит сама `0001_core.sql`: до первого публичного релиза миграции правятся (2.6), перестройка таблицы не нужна.
- `kind` и `launch_mode` — две независимые настройки (главный документ §7, §19 п. 4): тип «постоянный или одноразовый» и режим запуска «обычный или управляемый». Запуск из интерфейса следует `launch_mode`; запуск остановленного профиля через MCP по умолчанию управляемый и колонку не меняет (главный документ §6.1, 06 §8.1). Перевод одноразового профиля в постоянный меняет `kind`, обратного перевода нет (04-fingerprints §10.5).
- Состояние запуска профиля (запущен, запускается) в базе не хранится: оно живёт в памяти ядра и в файле состояния (01-architecture). В базе только `last_*` (у зашифрованного профиля — в блоке настроек).
- `profile.route_id` с `ON DELETE RESTRICT`: база не даст молча отвязать маршрут от рабочего профиля. Как удалять маршрут, которым пользуются только профили в корзине, описано в разделе 5. Профиль «без маршрута» ссылается на встроенный маршрут Direct: его строку с фиксированным `id` создаёт миграция `0002_network.sql`, удалить или изменить её нельзя (03-network §5.1).
- Тег без профилей удаляется в той же транзакции, которая сняла с профиля последнюю ссылку на него.
- `identity_history` и `selfcheck_report`: после вставки в той же записи удаляются строки профиля сверх 5 и 10 последних (04-fingerprints §3.5, §11.5). Колонки `fp_*` пишутся в той же записи, что `payload`, и в экспорт не попадают: при импорте их заново считает `search_keys`.
- Удаление группы переводит её профили в «Без группы» (`ON DELETE SET NULL`). Предложить заодно убрать профили в корзину может интерфейс (07-ui).
- **Этапы** (`profile_stage`). Если таблица пуста при первом открытии базы, хранилище создаёт пять этапов по умолчанию на языке интерфейса: «Новый» (`label.gray`), «Прогрев» (`label.orange`), «Готов» (`label.green`), «Проверить» (`label.yellow`), «Ограничен» (`label.red`); дальше список ведёт человек (07-ui §3.17), этапов не больше 20, это проверяет `hp-domain`. Удаление этапа одной транзакцией переводит его профили в выбранный этап (`UPDATE profile SET stage_id = ?`) и удаляет строку; `ON DELETE SET NULL` страхует остальные случаи. У зашифрованных профилей ссылка на этап лежит в блоке настроек: этап, удалённый, пока профиль был заблокирован, после разблокировки превращается в «без этапа» тем же механизмом, что пропавшая группа расширений (09 §5.3).
- **Закрепление** (`pinned`) — только флажок; порядок закреплённых в таблице и трее задаёт интерфейс (07-ui §3.17).

### 2.5 Таблицы других областей: требования хранилища и эталон

Форму этих таблиц задают владельцы. Ниже эталон, который соблюдает соглашения 2.3. Если спецификация области задаёт другую форму с теми же соглашениями, верна она.

Расширения (`extension`, `extension_version`, `extension_update`, `extension_group`, `extension_group_item`, `profile_extension_group`, `profile_extension_item`) уже описаны в 05-extensions, раздел 3.2, и следуют соглашениям 2.3.

**Маршруты и подписки (владелец 03-network), миграция `0002_network.sql`:**

```sql
CREATE TABLE subscription (
  id                  TEXT PRIMARY KEY CHECK (length(id) = 36),
  name                TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
  url_host            TEXT NOT NULL,          -- только хост для показа; полный URL в secret (field 'url')
  refresh_hours       INTEGER CHECK (refresh_hours IS NULL OR refresh_hours BETWEEN 1 AND 168),  -- NULL: из заголовка или 24 (03-network §9.7)
  fetch_via_route_id  TEXT REFERENCES route(id) ON DELETE SET NULL,  -- NULL: трафик приложения
  last_fetch_at       INTEGER,
  last_fetch_error    TEXT,
  traffic_used_bytes  INTEGER,
  traffic_total_bytes INTEGER,
  expires_at          INTEGER,
  created_at          INTEGER NOT NULL,
  updated_at          INTEGER NOT NULL
) STRICT;

CREATE TABLE route (
  id              TEXT PRIMARY KEY CHECK (length(id) = 36),
  name            TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),   -- 03-network §5
  kind            TEXT NOT NULL,               -- direct, proxy, chain, shadowsocks, vless, vmess, trojan, hysteria2, wireguard, amneziawg, tor
  params          TEXT NOT NULL CHECK (json_valid(params)),   -- только несекретные поля
  params_schema   INTEGER NOT NULL,
  fingerprint     TEXT NOT NULL,               -- hex SHA-256 нормализованных несекретных параметров; сопоставление при импорте архива (4.7)
  identity_hmac   TEXT,                        -- HMAC-SHA-256 ключа идентичности на ключе данных; поиск дублей (03-network §9.8); NULL у Tor и Direct
  signature       TEXT NOT NULL,               -- подпись маршрута для кэша проверки (03-network §8.6)
  secrets_version INTEGER NOT NULL DEFAULT 0,  -- растёт при каждой смене секрета (03-network §8.6)
  missing_in_subscription INTEGER NOT NULL DEFAULT 0 CHECK (missing_in_subscription IN (0,1)),  -- 03-network §9.7
  source          TEXT NOT NULL CHECK (source IN ('manual','import','subscription')),
  subscription_id TEXT REFERENCES subscription(id) ON DELETE SET NULL,
  note            TEXT NOT NULL DEFAULT '',
  created_at      INTEGER NOT NULL,
  updated_at      INTEGER NOT NULL
) STRICT;
CREATE INDEX route_by_kind ON route(kind);
CREATE INDEX route_by_subscription ON route(subscription_id);
CREATE INDEX route_by_fingerprint ON route(fingerprint);

CREATE TABLE route_hop (                       -- звенья цепочки
  chain_id TEXT NOT NULL REFERENCES route(id) ON DELETE CASCADE,
  position INTEGER NOT NULL CHECK (position >= 0),
  hop_id   TEXT NOT NULL REFERENCES route(id) ON DELETE RESTRICT,
  PRIMARY KEY (chain_id, position)
) STRICT, WITHOUT ROWID;
CREATE INDEX route_hop_by_hop ON route_hop(hop_id);

CREATE TABLE route_check (
  id         INTEGER PRIMARY KEY,
  route_id   TEXT NOT NULL REFERENCES route(id) ON DELETE CASCADE,
  checked_at INTEGER NOT NULL,
  ok         INTEGER NOT NULL CHECK (ok IN (0,1)),
  exit_ipv4  TEXT,
  exit_ipv6  TEXT,
  country    TEXT,
  city       TEXT,
  asn        INTEGER,
  as_org     TEXT,
  timezone   TEXT,
  latency_ms INTEGER,
  udp        TEXT NOT NULL CHECK (udp IN ('yes','no','unknown')),
  error_code TEXT,
  geo_source TEXT                              -- например dbip-city-lite-2026-12
) STRICT;
CREATE INDEX route_check_by_route ON route_check(route_id, checked_at DESC);

CREATE TABLE traffic_daily (
  profile_id TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  day        INTEGER NOT NULL,                 -- номер дня от 1970-01-01 по UTC
  bytes_up   INTEGER NOT NULL DEFAULT 0,
  bytes_down INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (profile_id, day)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER route_secret_cleanup AFTER DELETE ON route
BEGIN DELETE FROM secret WHERE owner_kind = 'route' AND owner_id = OLD.id; END;
CREATE TRIGGER subscription_secret_cleanup AFTER DELETE ON subscription
BEGIN DELETE FROM secret WHERE owner_kind = 'subscription' AND owner_id = OLD.id; END;
```

- `route_check`: после вставки в той же записи удаляются строки старше 20 последних для этого маршрута (03-network §8.6).
- `traffic_daily`: ядро добавляет счётчики раз в 5 минут и при остановке профиля (03-network §3.8; `INSERT … ON CONFLICT DO UPDATE`), строки старше 400 дней удаляет ежедневная уборка. Только у незашифрованных профилей: зашифрованный держит счётчики в блоке настроек (03-network §3.8, 09 §5.2). Работающий заблокированный профиль (подхвачен после сбоя без пароля) копит их в памяти приложения, и при запечатывании они вписываются в блок настроек ключом данных из сеансовой обёртки (в режиме «в памяти» через `sealed\traffic.bin` до разблокировки); выход приложения до разблокировки их не теряет (03-network §3.8, 09 §5.5).
- Встроенный маршрут Direct с фиксированным `id` вставляется этой миграцией; на него ссылаются профили «без маршрута» (2.4).
- Триггеры удаляют секреты владельца на уровне базы: строку `route` нельзя удалить так, чтобы её шифротексты остались.

**Установленные компоненты (владелец 02-engines), миграция `0003_components.sql`:** реализует сущность EngineInstall главного документа и заодно сайдкары и гео-базы.

```sql
CREATE TABLE component_install (
  component_id      TEXT NOT NULL,             -- id из индекса: aliasmode, camoucat, xray, hysteria, lyrebird, dbip-city-lite …
  version           TEXT NOT NULL,
  platform          TEXT NOT NULL,             -- windows-x64, macos-arm64, macos-x64, linux-x64, any
  kind              TEXT NOT NULL CHECK (kind IN ('engine','sidecar','data')),
  rel_path          TEXT NOT NULL,             -- engine и sidecar: от корня компонентов (engines\…, sidecars\…); data: от корня данных (geo\…); 1.6
  archive_sha256    TEXT NOT NULL,
  executable_sha256 TEXT,
  size_bytes        INTEGER NOT NULL,
  status            TEXT NOT NULL CHECK (status IN ('installing','installed','broken','removing')),
  index_sequence    INTEGER NOT NULL,          -- по какой версии индекса поставлен (раздел 8)
  installed_at      INTEGER,
  verified_at       INTEGER,
  PRIMARY KEY (component_id, version, platform)
) STRICT, WITHOUT ROWID;
```

Версии движков, на которые ссылаются зашифрованные профили, хранит отдельная таблица `sealed_engine_pin` без связи с профилями (ниже, 09 §5.3): пока профиль заблокирован, его версия движка лежит в зашифрованном блоке. Менеджер движков (02-engines §5.11) не удаляет версию из этого множества и пишет у неё «Нужна заблокированным профилям».

**Токены MCP (владелец 06-mcp-automation), миграция `0004_mcp.sql`:**

**Что есть в M8 (решения исполнителя).** Миграция называется `0008_agents.sql`, таблицы — `agent` (имя, уровень, SHA-256 ключа, последние знаки ключа), `agent_allowed` (запомненные разрешения) и `agent_journal` (что агенты делали). Описание ниже осталось от замысла; почему таблиц и полей меньше — 06-mcp-automation, «Что есть в M8».

```sql
CREATE TABLE mcp_token (
  id               TEXT PRIMARY KEY CHECK (length(id) = 36),
  name             TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
  client_kind      TEXT NOT NULL CHECK (client_kind IN ('claude_desktop','claude_code','cursor','vscode','codex','other')),
  transport        TEXT NOT NULL CHECK (transport IN ('http','stdio')),
  token_hash       BLOB NOT NULL UNIQUE CHECK (length(token_hash) = 32),   -- SHA-256 токена
  token_hint       TEXT NOT NULL CHECK (length(token_hint) = 4),          -- последние 4 символа, чтобы узнать токен в списке
  preset           TEXT NOT NULL CHECK (preset IN ('read_only','standard','full')),
  toolsets         TEXT CHECK (toolsets IS NULL OR json_valid(toolsets)),  -- NULL: все наборы
  created_at       INTEGER NOT NULL,
  rotated_at       INTEGER,
  last_used_at     INTEGER,                    -- обновляется не чаще раза в минуту на токен
  last_client_info TEXT,
  expires_at       INTEGER,
  revoked_at       INTEGER
) STRICT;
```

Поля и смысл — 06-mcp-automation §4.1. В той же миграции лежит таблица запомненных разрешений `mcp_approval_rule`; её DDL задаёт 06-mcp-automation §5.4 по соглашениям 2.3 (`STRICT`, `token_id` ссылается на `mcp_token(id) ON DELETE CASCADE`, `profile_id` — на `profile(id) ON DELETE CASCADE`), здесь он не повторяется.

Токен в базе есть только в виде хэша (главный документ §12, §13). В хранилище секретов (раздел 3) токены не попадают. Сравнение хэшей в постоянное время (`subtle` 2.6.1).

**Шифрование профилей (владелец 09-profile-encryption), миграция `NNNN_seal_tables.sql`:** полный DDL — 09 §5.1, здесь он не повторяется. Таблицы следуют соглашениям 2.3; что из них важно хранилищу:

| Таблица | Главное | Что делает хранилище |
|---|---|---|
| `profile_seal` | строка на зашифрованный профиль: `envelope` (конверт ключа, ровно 196 байт, 09 §3.3), `settings_blob` (зашифрованный блок настроек, не меньше 48 байт, 09 §5.2), `storage_mode` (`disk` или `memory`), `state` (`sealed`, `opening`, `open`, `sealing`, `needs_password`, `failed`), `state_detail` (код ошибки 09 §13.1), `current_gen`, `archive_bytes`, `unpacked_bytes`, `sealed_at`, `created_at`, `updated_at`; `profile_id` с `ON DELETE CASCADE` | входит в резервные копии как есть: открытого содержимого в ней нет (09 §5.5) |
| `profile_seal_session` | сеансовая обёртка ключей данных открытой копии: `dek_key_version`, `nonce`, `wrapped_keys` (48 или 80 байт), `created_at`; ключ обёртки выводится из DEK хранилища секретов (3.2, 09 §3.7) | удаляется при `secure_delete` (2.2); вычищается из каждой резервной копии (2.11); перешифровывается при смене DEK и удаляется при сбросе секретов (3.6, 3.7) |
| `sealed_engine_pin` | пары `(engine, engine_version)`, нужные зашифрованным профилям, без связи с профилями (09 §5.3) | менеджер движков их не удаляет (выше) |
| `import_id_map` | пары «старый ID → новый ID» импорта: `old_id`, `kind` (`route`, `extension_group`, `profile_group`), `new_id`, `created_at`, без связи с профилями (09 §10.8) | пишется импортом (4.7); строки, чей `new_id` удалён, удаляются вместе с ним |

Значение `memory` в `storage_mode` `hp-domain` не принимает, если режим «в памяти» не вошёл в v1 (главный документ §18, 09 §8).

### 2.6 Миграции

- Файлы `crates/hp-store/migrations/NNNN_<область>_<что>.sql`, номер выдаёт порядок слияния в `main`. Список собирается в `hp-store::migrations` через `include_str!` в `rusqlite_migration::Migrations::from_slice(&[M::up(…), …])`.
- Только вперёд: `M::down` не пишем. Откат версии приложения откатывает и базу из копии (7.7).
- Преобразования JSON-полезной нагрузки, которые нельзя выразить в SQL, делает `M::up_with_hook` с функцией из `hp-domain` (например, `launch_schema` 1 → 2).
- Перед применением ожидающих миграций делается копия `backups\pre-migrate\` (2.11). Миграции выполняются в транзакции: при ошибке база остаётся прежней.
- Изменение `CHECK` или типа колонки: 12-шаговая перестройка таблицы из документации SQLite (`PRAGMA foreign_keys=OFF` вне транзакции, новая таблица, копирование, `DROP`, `RENAME`, `PRAGMA foreign_key_check`, `foreign_keys=ON`). Для таких миграций `rusqlite_migration` даёт `M::up(…).foreign_key_check()`.
- **До первого публичного релиза** миграции можно править и сливать в одну. **После него** файл вышедшей миграции не меняется никогда. Это проверяет тест: `migrations.lock` хранит SHA-256 каждого вышедшего файла, а `cargo xtask release-check` (11.3) дописывает туда новые при релизе.
- База новее приложения (`user_version` больше последней известной миграции): открыть нельзя, сценарий в 2.12.
- В PATCH-релизах миграций нет (11.5). Поэтому откат внутри одной минорной линии не трогает базу.

### 2.7 Актор хранилища: один писатель

```
          ┌──────────────────────── hp-store::Store (Clone) ────────────────────────┐
UI, MCP,  │ async-методы с типами: store.profiles().trash(ids) и т. п.             │
ядро ───► │   запись: WriteJob в mpsc(1024) ───► поток "hp-store-writer" (std::thread)│
          │   чтение: ReadPool (4 соединения, SQLITE_OPEN_READ_ONLY, spawn_blocking)│
          └──────────────────────────────────────────────────────────────────────────┘
```

- **Писатель.** Отдельный поток ОС владеет единственным пишущим `rusqlite::Connection`. Получает задания из `tokio::sync::mpsc::Receiver` через `blocking_recv`. Задание содержит функцию над `&rusqlite::Transaction`, вид (одиночное или массовое) и `oneshot`-канал для ответа. Снаружи `hp-store` задания не видны: публичный API состоит из типизированных методов репозиториев.
- **Групповая фиксация.** Взяв одиночное задание, писатель забирает из очереди ещё до 63 уже готовых одиночных (`try_recv`), открывает `BEGIN IMMEDIATE`, выполняет каждое внутри `SAVEPOINT job` с `RELEASE` или `ROLLBACK TO`, затем `COMMIT`. Ошибка одного задания не трогает соседей. Если не удался `COMMIT` (нет места на диске), ошибку получают все задания группы.
- **Массовые задания** выполняются по одному, каждое в своей транзакции, без соседей (2.8).
- **Чтение.** Пул из 4 соединений только для чтения. Запрос берёт соединение через `tokio::sync::Semaphore` и выполняется в `spawn_blocking`. WAL даёт читателю снимок на начало транзакции; запись, на которую уже пришёл ответ, видна следующему чтению.
- **События.** Хранилище о записях не рассказывает: событие шлёт ядро, которое записало (01 §4.7).
- **Очередь полна.** `send().await` ждёт; поток интерфейса никогда не ждёт ввода-вывода, потому что отправка идёт из задач tokio (главный документ §6.3).
- **Остановка.** `Store::close()` отправляет `Shutdown`, писатель дорабатывает очередь, делает `wal_checkpoint(TRUNCATE)` и закрывает соединение.
- **Поток писателя завершился аварийно.** Канал закрыт, все записи возвращают `StoreError::WriterGone`. Интерфейс показывает постоянное сообщение «Хранилище данных остановилось. Перезапустите HiddenPool; последние изменения могли не сохраниться.» и пишет причину в лог.
- Внешние ключи и `json_valid` проверяет база, остальные инварианты проверяет `hp-domain` до постановки задания.

### 2.8 Массовые операции

Главный документ требует, чтобы массовая операция шла одной транзакцией. Правила:
1. Всё, что можно проверить без записи (существование ID, запущенность профилей, лимиты), проверяется до задания. Ошибка: «Ни один профиль не изменён: `<причина>`».
2. Само изменение выполняется одним массовым заданием, по принципу «всё или ничего».
3. Списки ID передаются одним параметром JSON: `WHERE id IN (SELECT value FROM json_each(?1))`. Так нет предела числа параметров SQLite, и 10 000 ID проходят одним запросом.
4. Действия с файлами (переименование папок в `.purge`, раскладка импорта) выполняются после `COMMIT`, а перед ним, если откатить их проще (импорт, 4.7).
5. Предел на одно задание 10 000 строк. Больше делит на части `hp-core` и сообщает об этом в итоге.

Массовыми заданиями делаются: перенос в группу, теги, назначение маршрута, распределение маршрутов, назначение групп расширений, перенос в корзину и восстановление, окончательное удаление, импорт архива, импорт списка прокси (сначала разбор и предпросмотр вне транзакции, затем вставка всех годных строк одним заданием).

Заблокированные зашифрованные профили массовые правки настроек (маршрут, теги, группы расширений, версия движка) пропускают, а в итоге называют их число (09 §5.3). Группа профилей, корзина и окончательное удаление действуют на них как на незашифрованные: эти поля открыты.

### 2.9 Настройки

Настройки лежат в таблице `setting`, кроме того, что нужно до открытия базы или относится к этой машине: это `settings.toml` в корне данных (правило размещения — 01-architecture §13; там же `paths.profiles_dir` и `paths.components_dir`, 1.6, и раздел `[profile_crypto]` с подбором Argon2id для этого компьютера, 09 §3.2). Ключи и умолчания описаны типом `Settings` в `hp-domain` (serde, `#[serde(default)]`), в базе хранятся только отличия от умолчаний. Ключи шифрования профилей в базе (`profile_crypto.default_storage_mode`, `profile_crypto.memory_headroom_mib`) задаёт 09 §12.9. Общий выключатель MCP-сервера — ключ `mcp.enabled` (bool, по умолчанию `false`): после установки сервер выключен и включается сам, когда пользователь создаёт первый токен клиента, дальше работает выключатель (главный документ §5, §12); поведение задаёт 06-mcp-automation. Ключи этого документа в базе:

| Ключ | Тип | По умолчанию | Раздел |
|---|---|---|---|
| `launch.direct_policy` | `allow`, `ask` или `deny`: запуск профиля с маршрутом Direct | `ask` | 01-architecture §4.3, §13 |
| `network.past_filters` | Без прокси идти мимо фильтров провайдера | `false` | 03-network §6.4 |
| `trash.retention_days` | 1, 7, 30, 90 или `null` (не удалять сам) | 30 | 5 |
| `backup.daily` | bool | `true` | 2.11 |
| `updates.auto_check` | bool | `true` | 7.1 |
| `updates.skipped_version` | строка или `null` | `null` | 7.5 |
| `profiles.saved_queries` | массив до 20 объектов `{ name, query, sort[] }`: сохранённые запросы профилей; `name` 1–60 символов, уникально без учёта регистра; `query` — текст запроса 07-ui §3.3; `sort` — до трёх пар `{ column, dir }` | `[]` | 07-ui §3.3 |

`launch.direct_policy` применяет `hp-core` одинаково для интерфейса, MCP и CLI (01-architecture §4.3, шаг 4): `allow` — запуск без вопроса; `ask` — запрос подтверждения в окне приложения (MCP получает обычный ответ ожидания подтверждения `NEEDS_APPROVAL` с `request_id`, 06-mcp-automation §5.1); `deny` — ошибка `DIRECT_ROUTE_DENIED`. Флажок профиля «Не спрашивать для этого профиля» — колонка `profile.skip_direct_prompt` (2.4): при `ask` такой профиль запускается без вопроса, при `deny` флажок не действует. Контролы — 07-ui §8.2.

### 2.10 Журнал аудита

- Отдельная база `audit.db` в корне данных со своим писателем (тот же код актора, второй экземпляр). Причина (решение исполнителя спецификации): журнал MCP пишет на каждый вызов, за 90 дней это сотни тысяч строк; в основной базе они раздували бы резервные копии.
- Пароли в журнал не попадают никогда: команды шины несут вместо пароля одноразовый билет `pwt_…`, и аудит пишет вместо него `"<ticket>"` (09 §3.6, §14.4).
- Схема (поля, их смысл, вырезание секретов и срок хранения задаёт 06-mcp-automation §6; здесь физическая форма по соглашениям 2.3):

```sql
CREATE TABLE audit_entry (
  id          INTEGER PRIMARY KEY,
  ts          INTEGER NOT NULL,
  actor       TEXT NOT NULL CHECK (actor IN ('ui','mcp','cli','system')),
  kind        TEXT NOT NULL,           -- tool_call, auth_failed, token_created … (06 §6)
  token_id    TEXT,                    -- id токена MCP
  client_name TEXT,
  transport   TEXT,                    -- http, stdio, ui
  tool        TEXT,                    -- имя инструмента или команды шины
  args        TEXT CHECK (args IS NULL OR json_valid(args)),       -- без секретов
  targets     TEXT CHECK (targets IS NULL OR json_valid(targets)),
  approval    TEXT,
  request_id  TEXT,
  result      TEXT NOT NULL,
  error_code  TEXT,
  duration_ms INTEGER
) STRICT;
CREATE INDEX audit_entry_by_time  ON audit_entry(ts);
CREATE INDEX audit_entry_by_token ON audit_entry(token_id, ts);
```

- Хранение по 06-mcp-automation §6: 90 дней по умолчанию (настройка от 7 до 365 дней), не больше 500 000 записей; уборка при старте и раз в сутки. Инструмента, который чистит или выключает журнал, нет (главный документ §12).
- Сбой записи в журнал не отменяет действие, но пишется в лог приложения и показывается в «ошибках фона» (07-ui). Исключение задаёт 06-mcp-automation §2.2 (шаг 9): MCP-вызов, который требовал подтверждения человека, без записи «начато» не выполняется и получает `AUDIT_UNAVAILABLE`. Решение исполнителя спецификации: отказ журнала не должен ломать работу человека.

### 2.11 Резервные копии и восстановление

**Что есть в M9 (решения исполнителя).** Копия делается через минуту после запуска, если прошлой больше суток, и потом раз в час проверяется, не пора ли. Из неё вычищается ключ, оставленный для открытого профиля (`left_key`). Возврат: имя копии пишется в `backups\restore.json`, программа перезапускается и подменяет базу до её открытия; прежняя база становится копией `pre-restore`. Схема копии обновляется до подмены; срок всего, что лежит в ней в корзине, начинается заново; снятый с тех пор пароль не возвращается (прокси такого профиля приходит вместе с ним, если в копии его нет), агенты с их ключами, правами и журналом и настройки доступа к ним (`mcp.*`) остаются нынешние: отключённый агент не возвращается. Если вернуть копию не вышло, программа открывается с прежней базой и говорит об этом. Журнала агентов в копиях нет, а профили, удалённые навсегда, убираются и из прежних копий (таблица `deleted_profile` помнит их до тех пор). Папка версии расширения удаляется, когда её не называет ни база, ни одна копия. Если база повреждена, программа не открывается без вопроса, а предлагает последнюю копию в системном окне. Раздел «Найдены папки без профиля» не сделан.

| Копия | Когда | Где | Сколько держим |
|---|---|---|---|
| Ежедневная | первый запуск за сутки и каждые 24 ч работы | `backups\daily\hiddenpool-<YYYYMMDD-HHMMSS>-s<schema>.db` | 7 |
| Перед миграцией | перед применением миграций | `backups\pre-migrate\…` | 3 |
| Перед обновлением | перед установкой новой версии (7.5) | `backups\pre-update\…` | 2 |
| Перед восстановлением | перед заменой базы копией | `backups\pre-restore\…` | 3 |

- Способ: `VACUUM INTO '<tmp>'` на соединении читателя. Затем приложение открывает временную копию отдельным соединением и выполняет `PRAGMA journal_mode = OFF; PRAGMA secure_delete = ON; DELETE FROM profile_seal_session;`, закрывает её, делает `fsync` и переименовывает в итоговое имя. Писатель при этом работает. Проверить на спайке M0, что `VACUUM INTO` не блокирует запись дольше секунды на базе в 100 МБ.
- Почему вычищается `profile_seal_session` (09 §3.7): сеансовая обёртка открывает ключ данных зашифрованного профиля ключом из Диспетчера учётных данных Windows, а ключ данных до смены пароля открывает и все будущие архивы. Копия, которая хранит обёртку неделями, дала бы тому, кто позже узнает пароль Windows, профиль без пароля профиля. Правило действует для каждой копии, которую делает `VACUUM INTO`; копия с такой строкой в итоговое имя не переименовывается. Копия `pre-restore` — обычная копия файла, и сеансовых обёрток в ней нет по условию шага 1 восстановления.
- Рядом с копией файл `<имя>.json`: `{"created_at":…,"schema":…,"app_version":…,"vault_mode":…,"key_version":…,"profiles":…}`.
- Копии содержат базу: профили, маршруты, настройки, шифротексты секретов, конверты и зашифрованные блоки настроек зашифрованных профилей (открытого содержимого в них нет, 09 §5.5). Данных браузеров, архивов зашифрованных профилей, сеансовых обёрток и журнала аудита в них нет. Экран копий говорит об этом прямо: «Резервные копии хранят профили, маршруты и настройки, но не данные браузеров. Чтобы перенести данные браузеров, используйте экспорт.»
- Если свободно меньше 200 МБ, ежедневная копия не делается, в логе предупреждение, пользователь видит один раз: «Резервная копия не создана: на диске `<X:>` мало места.»

**Восстановление** (Настройки, раздел «Хранилище», 07-ui §8.2):
1. Условие: ни один профиль не запущен, у зашифрованных профилей нет открытых рабочих копий и живых `memfs` (те же состояния, что в 09 §7.7). Иначе: «Остановите профили и дождитесь шифрования открытых копий перед восстановлением копии.» Поэтому в текущей базе нет сеансовых обёрток, и копия `pre-restore` (шаг 4) их не содержит.
2. Подтверждение: «Восстановить копию от `<дата>`? Изменения после этого времени пропадут. Текущая база сохранится в резервных копиях.»
3. Приложение пишет `restore-pending.json` (`{"v":1,"backup":"<путь>"}`) и перезапускается.
4. При старте, до открытия базы: текущая база копируется в `backups\pre-restore\`, удаляются `-wal` и `-shm`, копия встаёт на место, дальше обычное открытие (2.2), в том числе миграции, если копия старше.
5. Если в копии `key_version` хранилища секретов, чьего ключа больше нет (ключ сменили после копии, 3.7), хранилище переходит в состояние «Ключ не найден» (3.6): секреты из этой копии не расшифровать. Экран копий заранее помечает такие копии: «Секреты из этой копии не восстановятся: после неё ключ шифрования сменили.»
6. В режиме пароля восстановленная копия просит пароль, который действовал на момент копии.
7. Зашифрованные профили после восстановления сверяются с файлами, источник истины — файлы (09 §4.7, §7.5): `current_gen` подтягивается к самому большому проверенному поколению; конверт из базы и `sealed\envelope.bin` сравниваются по `seq`, и старый никогда не пишется поверх нового (09 §4.2); папка с `sealed\envelope.bin` без строки в базе подключается как заблокированный профиль. Поэтому восстановленная копия не теряет ключи архивов и не откатывает смену пароля профиля: старый пароль получает `PASSWORD_OUTDATED`.

### 2.12 Сбои базы

| Сбой | Как обнаруживается | Что видит пользователь | Что дальше |
|---|---|---|---|
| Файла нет | при открытии | ничего | создаётся пустая база |
| Чужой файл | `application_id` не наш | «Файл `<path>` не является базой HiddenPool.» | выход; файл не трогаем |
| База новее приложения | `user_version` больше известного | «База создана более новой версией HiddenPool (схема `<N>`). Установите HiddenPool `<версия>` или новее.» Если в `backups\pre-migrate\` есть копия с подходящей схемой: кнопка «Восстановить копию от `<дата>`» | выход или восстановление (2.11) |
| Повреждение | `quick_check` не `ok`, или `SQLITE_CORRUPT` в работе | «База данных повреждена. Можно восстановить последнюю резервную копию от `<дата>`.» Кнопки «Восстановить», «Открыть папку», «Выйти» | повреждённый файл переименовывается в `hiddenpool.db.corrupt-<время>`, копия восстанавливается |
| База занята чужой программой | `SQLITE_BUSY` дольше `busy_timeout` | «База занята другой программой. Закройте программы, которые открыли `<path>`, и повторите.» | запись не выполнена, можно повторить |
| Нет места, ошибка ввода-вывода | `SQLITE_FULL`, `SQLITE_IOERR` | «Изменения не сохранены: на диске `<X:>` закончилось место.» или «…: ошибка записи на диск (`<код>`).» | действие отменено, приложение продолжает работать |
| Миграция не удалась | ошибка внутри транзакции миграции | «Не удалось обновить базу до схемы `<N>`: `<ошибка>`. Данные не изменены.» Кнопки «Вернуться на `<прошлая версия>`» (7.7) и «Выйти» | база прежняя |
| Замок экземпляра занят | `try_lock` | раздел 1.5 | |

---

## 3. Хранилище секретов

**Что есть в M3 (решения исполнителя).** Ключ хранилища лежит в Credential Manager (через крейт `windows`, без `keyring`), секреты шифрует `aws-lc-rs`. Если ключ потерян, прокси остаются, а пароли можно забыть одной кнопкой и ввести заново. Режим с парольной фразой, `secret_audit` и выгрузка в файл появятся вместе с шифрованием профилей.

### 3.1 Что секрет

Правило: поле секретное, если тот, кто его знает, получает доступ к серверу, аккаунту или подписке. Точный список полей каждого типа маршрута задаёт 03-network: в описании параметров поле помечено `secret: true`, и `hp-domain::RouteParams::split()` делит параметры на несекретный JSON (в `route.params`) и список секретных полей (в `secret`).

| Секрет | Владелец (`owner_kind`, `field`) |
|---|---|
| Пароль HTTP, HTTPS, SOCKS-прокси | `route`, `password` |
| Пароль Shadowsocks | `route`, `password` |
| UUID VLESS и VMess (это учётные данные) | `route`, `uuid` |
| Пароль Trojan | `route`, `password` |
| `auth` и `obfs-password` Hysteria2 | `route`, `auth`, `obfs_password` |
| `PrivateKey`, `PresharedKey` WireGuard и AmneziaWG, `HeaderProtectionKey` AmneziaWG 3.x | `route`, `private_key`, `preshared_key:<peer>`, `header_protection_key` |
| Строки мостов Tor | `route`, `bridges` |
| URL подписки (в нём ключ) | `subscription`, `url` |
| Ключ лицензии GeoLite2 (если пользователь его ввёл) | `app`, `geolite2_license_key` |

Не секреты: адреса, порты, имена пользователей прокси, открытый ключ REALITY, параметры маскировки. Токены MCP хранятся только хэшем (2.5) и в хранилище секретов не попадают (главный документ §12, §13). Ключи данных зашифрованных профилей здесь тоже не лежат: они обёрнуты паролем профиля в конверте (09 §3.3).

### 3.2 Иерархия ключей

```
Режим os_keychain                                Режим passphrase
  Диспетчер учётных данных Windows                 пароль пользователя (NFC)
  (защищён DPAPI текущего пользователя)                 │ Argon2id: m = 256 МиБ, t = 3, p = 4, соль 16 байт
          │                                              ▼
          ▼                                         KEK, 32 байта ── AES-256-GCM ──► wrapped_dek в vault_meta
  DEK, 32 байта  ◄────────────── один и тот же ключ данных ──────────────┘
          │
          ▼ AES-256-GCM, свой nonce и свои AAD на каждое значение
  secret.ciphertext
```

- DEK (ключ данных) один на базу. Им шифруется каждое значение.
- В режиме `os_keychain` DEK лежит в системном хранилище ключей (главный документ §13). В режиме `passphrase` в базе лежит DEK, зашифрованный ключом KEK, а KEK выводится из пароля.
- Из DEK выводится ещё один ключ: ключ сеансовых обёрток зашифрованных профилей (HKDF-SHA256, `info = "hiddenpool v1 session-wrap"`, 09 §3.4, §3.7). Им приложение после своего падения шифрует брошенную открытую копию без пароля профиля.
- Хранилище создаётся лениво: при записи первого секрета или при первом открытии зашифрованного профиля в режиме «на диске» (09 §3.7). Пока хранилища нет, ключей нет и пароль не спрашивается.

### 3.3 Режим системного хранилища ключей

- Крейты: `keyring-core` `=1.1.0` и `windows-native-keyring-store` `=1.1.0` вместо обёртки `keyring` 4.2.0. Решение исполнителя спецификации: обёртка работает через глобальное «хранилище по умолчанию», а главный документ §16 запрещает глобальное изменяемое состояние; `keyring_core::Entry::new_in_store(&store, service, user)` принимает объект хранилища явно. Авторы `keyring` сами советуют `keyring-core` и отдельные крейты хранилищ (06, проверка фактов). На macOS и Linux позже `apple-native-keyring-store` и `dbus-secret-service-keyring-store`.
- Всё за трейтом в `hp-platform::keychain`, остальной код с крейтами не работает:

```rust
pub trait Keychain: Send + Sync {
    fn get(&self, name: &KeyName) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError>;
    fn set(&self, name: &KeyName, secret: &[u8]) -> Result<(), KeychainError>;
    fn delete(&self, name: &KeyName) -> Result<(), KeychainError>;
}
```

- Запись: service `HiddenPool`, user `vault-dek-<instance-id>-v<key_version>`, значение 32 байта (предел Диспетчера учётных данных для блоба 2560 байт). `instance-id` в имени не даёт двум корням данных одного пользователя Windows перезаписать ключи друг друга. Путь папки входит в `instance-id`, поэтому после переноса папки под своим именем ключа нет: тогда программа пробует остальные записи `vault-dek-*`, и ключ, который открывает проверочное значение базы, пишет и под своим именем.
- Тип хранения: база лежит в `%LOCALAPPDATA%` и с перемещаемым профилем Windows не переезжает (1.1), поэтому и ключу переезжать незачем. Берём `CRED_PERSIST_LOCAL_MACHINE`, если хранилище даёт его выбрать; иначе тот тип, который оно ставит само. Проверить на спайке M0, какой тип ставит `windows-native-keyring-store` и можно ли его задать.
- Ошибки: `NoEntry` даёт состояние «Ключ не найден», `NoStorageAccess` и ошибка платформы дают «Хранилище ключей недоступно» (3.6).
- Создание хранилища: случайный DEK (`getrandom` 0.4.4), `set`, обратное чтение и сравнение (ловим тихие отказы), затем запись `vault_meta` с контрольным шифротекстом (3.5).
- Если `set` не удался: диалог «Не удалось сохранить ключ шифрования в Диспетчере учётных данных Windows (`<ошибка>`). Секреты можно защитить паролем; его нужно будет вводить при каждом запуске.» Кнопки «Задать пароль» (переход в режим `passphrase`, 3.4) и «Отмена» (секрет не сохраняется, в форме ошибка «Секрет не сохранён: хранилище ключей недоступно»).

### 3.4 Режим пароля

- Всегда в портативном режиме; при установке только как запасной путь из 3.3.
- Argon2id (`argon2` `=0.6.0`), версия 0x13, `m = 262144` КиБ (256 МиБ), `t = 3`, `p = 4`, выход 32 байта, соль 16 случайных байт. Параметры лежат в `vault_meta`; если будущая версия поднимет их, она перешифрует DEK при следующей разблокировке. Решение исполнителя спецификации: второй рекомендованный набор RFC 9106 (64 МиБ, t = 3, p = 4) с памятью, поднятой до 256 МиБ: разблокировка один раз за запуск, а памяти на настольной машине хватает. Время на слабом процессоре проверить на спайке M0 (цель до 1,5 с).
- Пароль нормализуется в NFC (`unicode-normalization` 0.1.26) и проверяется одной политикой `hp_crypto::password::PasswordPolicy::check()` (09 §11): не короче 15 символов (кодовых точек) после NFC, не больше 1024 байт UTF-8, оценка `zxcvbn` не ниже 3 из 4 (в `user_inputs` «hiddenpool» и имя пользователя Windows), без правил состава, без подсказок. При задании пароль вводится дважды. Так решил главный документ §13.1 для всех паролей, которые защищают данные от перебора офлайн: пароля профиля, пароля экспорта (4.4) и этого пароля портативного режима. Своих порогов у 08 и 07 нет. При вводе для разблокировки длина не проверяется: правило действует только при задании и смене пароля.
- KEK оборачивает DEK: AES-256-GCM, случайный nonce, AAD `hp-dek-wrap/v1`, результат 48 байт (32 + тег 16).
- Разблокировка при старте: если хранилище в режиме пароля, при старте показывается окно «Введите пароль секретов» с кнопками «Разблокировать» и «Позже». Главное окно работает и без разблокировки, кроме действий, которым нужны секреты. Пока идёт Argon2id, кнопка показывает «Проверка…».
- Неверный пароль: тег при снятии обёртки не сошёлся. «Неверный пароль.»
- Не хватило памяти на Argon2id: «Не хватает памяти для проверки пароля (нужно 256 МБ). Закройте часть программ и повторите.» Параметры не снижаем. Код ошибки `KDF_OUT_OF_MEMORY`, общий с паролем профиля и паролем экспорта (09 §13.1).
- Пароль забыт: кнопка «Сбросить секреты» (3.6).
- «Заблокировать секреты» в меню трея и в настройках стирает DEK из памяти.

### 3.5 Шифрование значения

- `aes-gcm` `=0.11.1`, `Aes256Gcm`. Nonce 96 бит, случайный на каждое шифрование (`getrandom`). Тег 128 бит.
- AAD: байты UTF-8 строки `hp-secret/v1/<owner_kind>/<owner_id>/<field>/<key_version>`. Шифротекст, переставленный в чужую строку или чужое поле, не расшифруется.
- В строке `secret` лежат `nonce`, `ciphertext` (с тегом) и `key_version`. Открытый текст до 64 КиБ.
- Контрольное значение в `vault_meta`: константа `hp-dek-check-v1`, зашифрованная DEK с AAD `hp-dek-check/v1/<key_version>`. При разблокировке оно отличает «ключ не подходит к этой базе» от «повреждена одна строка».
- Предел случайных nonce для GCM (около 2^32 шифрований на ключ) нам недостижим; смена ключа всё равно его обнуляет.

### 3.6 Состояния хранилища

| Состояние | Когда | Что видит пользователь | Что работает |
|---|---|---|---|
| Absent | секретов ещё не было | ничего | всё; первая запись секрета создаёт хранилище |
| Locked | режим пароля, пароль не введён | в сводке «Секреты заблокированы» с кнопкой «Разблокировать» | всё, кроме запуска профилей с секретными маршрутами, правки секретов, обновления подписок; зашифрованные профили запускаются без сеансовой обёртки (предупреждение 09 §3.7) |
| Unlocked | ключ в памяти | ничего | всё |
| KeyMissing | `vault_meta` есть, а ключа в Диспетчере учётных данных нет, или контрольное значение не расшифровалось | «Не найден ключ, которым зашифрованы секреты. Пароли прокси, ключи WireGuard и URL подписок расшифровать нельзя. Так бывает после переустановки Windows или переноса базы на другой компьютер.» Кнопки «Сбросить секреты», «Подробнее» | как в Locked |
| Unavailable | ошибка доступа к хранилищу ключей | «Хранилище ключей Windows не отвечает: `<ошибка>`.» Кнопка «Повторить» | как в Locked |

Попытка запустить профиль с секретным маршрутом в состоянии Locked, KeyMissing или Unavailable: «Маршрут «`<имя>`» использует секреты, а они сейчас недоступны. Разблокируйте секреты в Настройках → Безопасность.» Код ошибки `VAULT_LOCKED` (каталог 01-architecture §11.2); инструменты MCP получают его без изменений (06-mcp-automation §7.11).

**Сброс секретов.** Подтверждение: «Удалить все `<N>` секретов? Маршрутам `<M>` и подпискам `<K>` придётся заново ввести пароли и ключи.» Одна транзакция удаляет все строки `secret`, `vault_meta` и `profile_seal_session` (сеансовые обёртки выводятся из того же DEK и без него бесполезны, 09 §3.7); затем удаляются записи ключей в Диспетчере учётных данных. Маршруты получают отметку «нужно ввести секреты» (её показывает 03-network по отсутствию обязательного секрета). Открытые копии зашифрованных профилей, если приложение упадёт до их запечатывания, уйдут в «Ждёт пароля» (09 §7.5). Пароли и данные зашифрованных профилей сброс не трогает.

### 3.7 Смена ключа и пароля

**Смена DEK** (режим `os_keychain`, кнопка «Сменить ключ шифрования»). Порядок выбран так, чтобы сбой на любом шаге не терял данные:
1. Сгенерировать DEK2, записать в Диспетчер учётных данных под именем `…-v<N+1>`, прочитать обратно.
2. Одна транзакция: расшифровать каждый секрет DEK1 и зашифровать DEK2 с новыми AAD; так же перешифровать строки `profile_seal_session` ключом сеансовых обёрток от DEK2 и выставить им `dek_key_version = N+1`, а строку, которая не расшифровалась, удалить (09 §3.7); `vault_meta.key_version = N+1`, новое контрольное значение, `rotated_at`.
3. Удалить запись `…-v<N>`.

Сбой между 1 и 2: в базе версия N, запись N+1 лишняя. При старте записи с версией больше, чем в базе, удаляются. Сбой между 2 и 3: лишняя запись N удаляется при старте. Копии базы старше смены ключа не смогут расшифровать секреты (2.11, шаг 5).

**Смена пароля** (режим `passphrase`): текущий пароль, затем новый дважды по правилу 3.4; новая соль, новый KEK, DEK оборачивается заново, одна транзакция. Секреты и сеансовые обёртки не перешифровываются: DEK тот же.

Переход из режима пароля в системное хранилище и обратно по желанию пользователя в v1 не делается.

### 3.8 Секреты вне базы

- В памяти секреты живут в `secrecy` 0.10.3 (`SecretBox`, `SecretString`) поверх `zeroize` 1.9.2; DEK в `Zeroizing<[u8; 32]>`. Расшифровка идёт по требованию (запуск маршрута, экспорт), значение стирается сразу после использования.
- У типов секретов `Debug` печатает `[secret]`, `serde::Serialize` не реализован. Секрет нельзя случайно положить в JSON, лог или ответ MCP; единственный путь наружу — явный `expose_secret()` в экспорте и в передаче воркеру.
- Воркерам секреты передаются только через stdin (главный документ §6.2, протокол в 01-architecture).
- Приложение само не пишет дампы памяти.

---

## 4. Экспорт и импорт

**Что есть в M9 (решения исполнителя, проверено на настоящих браузерах 22.12.2026).** Там, где ниже написано иначе, верен этот абзац.

- **Файл** `.hiddenpool` — это TAR, а под паролем тот же TAR внутри оболочки `.hpa` (09 §4), той же, что у профиля под паролем. Первая запись `about.json` описывает всё остальное, поэтому предпросмотр не читает данные. Проверено, что испорченный, обрезанный и чужой файл не оставляет ничего.
- **Части файла** (`FilePart`, с 27.12.2026 вместо двух видов «Всё» и «Только настройки»): данные браузеров, прокси, расширения, пометки (заметка, теги, группа, этап, закрепление). С 28.12.2026 отдельно идут скачанные файлы, а с расширениями остаётся и всё, что они сохранили. Каждую можно не класть при экспорте и не брать при импорте, и вырезает её в обоих случаях один и тот же код: `Luggage::leave` из базы, `stays_behind` из папки профиля. Архив профиля с паролем уходит целиком, об этом говорят оба окна. Отпечаток и настройки запуска идут всегда. Вместе с прокси уходят принятое место и итог последней проверки: они называют его адрес.
- **Пароль файла** обязателен для данных браузеров. Без пароля в файл не попадают ни они, ни пароли прокси.
- **При импорте** вместо прокси из файла можно взять свои, они раздаются по очереди, и одну группу на всех. Профиль без прокси при открытии, как обычно, спросит. Из профиля под своим паролем ничего не вырезать: рядом с ним не кладутся прокси, расширения и группа, а внутри остаются заметки и номер прокси. Такой профиль не откроется напрямую, пока ему не дадут прокси.
- **Номера сохраняются.** Профиль с тем же id или тем же отпечатком второй раз не добавляется; выбора «с новым отпечатком» нет. Прокси, группы, этапы и расширения находятся по id, затем по сути (сервер с паролем, имя, id в браузере).
- **Файлы расширений кладутся всегда**, и из магазинов тоже: так перенос не зависит от сети. На новом месте пакет разбирается заново, описанию из файла веры нет.
- **Из данных браузера в файле** берётся только то, что известно как данные (список в `hp-engines/src/foreign.rs`): файл мог прийти от чужого, а настройки браузера называют библиотеки, программы и серверы. Архив профиля под своим паролем просматривается при открытии.
- **Ключ cookies AliasMode** лежит в `about.json` файла под паролем, а у профиля под паролем внутри его архива (`cookie_key`). На новом месте он привязывается к новому пользователю Windows.
- **Только окно** (`ui_only`): пароль файла не задаёт ни агент, ни командная строка.
- **Пока профиль сохраняется**, его нельзя открыть (`SessionState::Moving`). Открытый профиль уходит без данных браузера.
- **Нет:** отдельного экспорта прокси и подписок файлом, экспорта в `.conf`.

### 4.1 Что можно экспортировать

| Часть | По умолчанию | Нужен пароль |
|---|---|---|
| Настройки профиля: имя, группа (по имени), этап (по имени и цвету), закрепление, теги, заметка, движок и закреплённая версия, тип (постоянный или одноразовый), режим запуска, флажок «Не спрашивать для этого профиля», параметры запуска, назначения расширений | всегда | нет |
| Идентичность: отпечаток, сид, версия данных | всегда | нет |
| Маршруты профилей без секретов (с цепочками) | включено | нет |
| Секреты маршрутов | выключено | да |
| Пакеты локальных расширений (источник файл или папка) | включено | нет |
| Данные браузера: cookies, хранилища сайтов, история, данные расширений | выключено | да |
| Зашифрованный профиль: конверт ключа и зашифрованный блок настроек | всегда | нет: они под паролем профиля |
| Зашифрованный профиль: архив данных `data.hpa` | по флажку данных браузера | нет: архив под паролем профиля |

- Пароль экспорта нужен, если выбраны секреты маршрутов или данные браузера незашифрованных профилей. Тогда шифруется весь архив, кроме `manifest.json` (4.4). Поле пароля в диалоге 07-ui показывается, когда отмечены секреты маршрутов или данные браузера при хотя бы одном незашифрованном профиле в выделении; если все выделенные профили зашифрованы, данные браузера пароля экспорта не требуют (их `data.hpa` уже под паролем профиля), но его можно задать, чтобы в архив вошли маршруты и группы расширений разблокированных профилей (ниже). Пароль экспорта задаётся дважды и проверяется правилом 3.4: не короче 15 символов, `zxcvbn` не ниже 3 (главный документ §13.1).
- **Зашифрованный профиль** экспортируется зашифрованным, с тем же паролем (главный документ §13), без разблокировки и без пароля профиля (09 §10.8). В архив идут копия конверта, блок настроек и, если отмечены данные браузера, архив профиля как есть (4.2). Идентичности, движка, маршрута и сида в открытом виде у такого профиля в архиве нет. Его маршрут и группы расширений попадают в экспорт, только если профиль разблокирован и весь `.hpz` защищён паролем экспорта: в открытом `.hpz` маршрут рядом с зашифрованным профилем раскрыл бы, каким маршрутом он пользуется.
- Почему данные браузера только под паролем: Camoucat хранит cookies в SQLite открытым текстом, а cookies AliasMode зашифрованы ключом `os_crypt`, привязанным к пользователю Windows. Чтобы они заработали на другой машине, в архив кладётся сам ключ (4.5), и его надо защитить. Решение исполнителя спецификации: одно простое правило вместо развилок с предупреждениями.
- Расширения из CWS и AMO в архив не кладутся: они описаны ссылками `{source, chrome_id | gecko_id, version, package_sha256}` из `hp-extensions::portable_refs` и при импорте скачиваются заново (05-extensions, 9.7).
- Запущенные профили экспортируются без данных браузера; диалог пишет «`<N>` запущенных профиля будут без данных браузера» (07-ui, 3.12). Запущенный зашифрованный профиль, а также тот, что сейчас открывается или шифруется, идёт без `data.hpa`, только с конвертом и блоком настроек (09 §10.8).

### 4.2 Формат архива

Файл с расширением `.hpz`: ZIP (`zip` `=9.9.0`, ZIP64 включён). Решение исполнителя спецификации: своё расширение, чтобы диалоги открытия фильтровали только наши архивы.

```
manifest.json                                    всегда открытым текстом
index.json            | index.json.enc           список содержимого и контрольные суммы
profiles/<id>/profile.json(.enc)
profiles/<id>/identity.json(.enc)
profiles/<id>/browser/<относительный путь>(.enc)   если выбраны данные браузера
profiles/<id>/sealed/envelope.bin(.enc)          зашифрованный профиль: конверт ключа (09 §10.8)
profiles/<id>/sealed/settings.bin(.enc)          зашифрованный профиль: блок настроек
profiles/<id>/sealed/data.hpa(.enc)              зашифрованный профиль, если выбраны данные браузера
routes/<id>.json(.enc)
subscriptions/<id>.json(.enc)
extensions/<package_sha256>.<crx|xpi|zip>(.enc)
secrets.json.enc                                 если выбраны секреты или есть ключи os_crypt
```

- `<id>` здесь ID в базе источника; при импорте выдаются новые (4.7).
- У зашифрованного профиля нет записей `identity.json` и `browser/…`: всё, кроме открытых полей, лежит в `sealed/` (09 §10.8). Его `secrets.json.enc` не содержит ключа `os_crypt`: этот ключ лежит внутри архива профиля (09 §4.5).
- В архиве с паролем все записи, кроме `manifest.json`, зашифрованы и хранятся без сжатия ZIP (метод Stored): перед шифрованием содержимое уже сжато Deflate (4.4). В архиве без пароля JSON и пакеты сжимаются Deflate средствами ZIP. Записи `sealed/` уже зашифрованы, сжатие их не уменьшает: в индексе у них `deflate: false`, и в любом архиве они лежат без сжатия.

### 4.3 manifest.json и index.json

`manifest.json` нужен, чтобы понять, что за файл, и спросить пароль до чтения остального. Имён профилей в нём нет: в архиве с паролем они тоже секретны.

```json
{
  "format": "hiddenpool-archive",
  "format_version": 1,
  "created_at": "2026-12-13T10:15:00Z",
  "app_version": "0.1.0",
  "source_os": "windows-x64",
  "encrypted": true,
  "encryption": {
    "kdf": "argon2id",
    "m_kib": 262144,
    "t": 3,
    "p": 4,
    "salt": "base64, 16 байт",
    "key_check": { "nonce": "base64, 12 байт", "ciphertext": "base64" },
    "chunk_size": 65536
  },
  "counts": { "profiles": 12, "routes": 3, "subscriptions": 0, "extensions": 2,
              "browser_data": true, "route_secrets": true }
}
```

`index.json` (или `index.json.enc`):

```json
{
  "profiles": [
    { "id": "8f1c…", "name": "shop-07", "engine": "aliasmode",
      "engine_version": "159.0.8154.34-aliasmode.1", "route_id": "2b9e…",
      "identity_seed": "a3f…",
      "browser_data": { "files": 4210, "bytes": 512000000, "os_crypt_key": true } },
    { "id": "c47d…", "name": "pay-uk-003", "group": "UK", "sealed": true,
      "storage_mode": "disk", "archive_bytes": 905000000, "unpacked_bytes": 1310000000 }
  ],
  "routes": [ { "id": "2b9e…", "kind": "vless", "fingerprint": "…", "has_secrets": true } ],
  "subscriptions": [],
  "extensions": [ { "package_sha256": "…", "source": "file", "kind": "zip" } ],
  "files": [ { "path": "profiles/8f1c…/profile.json.enc", "size": 2048, "sha256": "…" },
             { "path": "profiles/c47d…/sealed/data.hpa.enc", "size": 905000256, "sha256": "…", "deflate": false } ]
}
```

| Поле | Смысл |
|---|---|
| `format_version` | целое; правила в 4.9 |
| `encryption` | `null` для архива без пароля |
| `files[].sha256` | SHA-256 записи в том виде, как она лежит в ZIP (после шифрования); перечислены все записи, кроме `manifest.json` и самого индекса |
| `files[].size` | точный размер записи; при распаковке превышение останавливает импорт |
| `files[].deflate` | `true` по умолчанию: содержимое сжато Deflate (внутри шифрования или средствами ZIP); `false` у записей `sealed/` зашифрованных профилей (4.4) |
| `profiles[].identity_seed` | для предупреждения о дубле идентичности (4.7); у зашифрованного профиля поля нет |
| `profiles[].sealed`, `storage_mode`, `archive_bytes`, `unpacked_bytes` | только у зашифрованного профиля. Его строка индекса и `profile.json` содержат только открытые поля: `id`, `name`, группа по имени и эти четыре; без движка, версии, маршрута и сида (09 §10.8) |

### 4.4 Шифрование архива

Решение исполнителя спецификации: главный документ требует «зашифрованными паролем», не задавая формат. Берём потоковое шифрование по схеме STREAM (как в age и Tink), чтобы файлы в гигабайты шифровались частями с защитой от обрезки и перестановки.

1. `K = Argon2id(пароль в NFC, salt, m_kib, t, p)`, 32 байта. Параметры как в 3.4; пароль экспорта проверяется тем же правилом 3.4 (15 символов, `PasswordPolicy`).
2. `key_check`: AES-256-GCM(K, случайный nonce, открытый текст `hp-archive-key-check/v1`). Неверный пароль обнаруживается до чтения данных: «Неверный пароль архива.»
3. Ключ записи: `HKDF-SHA256(ikm = K, salt = пусто, info = "hp-archive/v1/" + путь записи)` (`hkdf` 0.13.0, `sha2` 0.11.3), 32 байта.
4. Содержимое записи сжимается Deflate (`flate2` 1.1.11, уровень 6), если у неё в индексе не `deflate: false` (записи `sealed/` зашифрованных профилей не сжимаются, 09 §10.8), и режется на куски по `chunk_size` (64 КиБ, последний короче, может быть пустым).
5. Запись = 7 случайных байт префикса nonce, затем куски. Кусок `i` шифруется AES-256-GCM с nonce `префикс(7) ‖ i как u32 big-endian ‖ флаг последнего куска (0x00 или 0x01)` и записывается как шифротекст с тегом.
6. Расшифровка останавливается на первом несошедшемся теге: «Архив повреждён: `<путь>`.» Отсутствие куска с флагом последнего означает обрезанный файл, та же ошибка.

Примитивы (Argon2id, AES-256-GCM, STREAM, HKDF) берутся из крейта `hp-crypto`, тот же код шифрует архивы профилей (09 §3.1, §14.2). `hp-store::archive` собирает из них формат `.hpz` и ничего не знает о профилях; своей криптографии в `hp-store` нет.

### 4.5 Данные браузера

- Источник: `<корень профилей>\<dir_name>\browser\` остановленного профиля. Профиль на время экспорта заблокирован от запуска.
- Источник у зашифрованного профиля: файл `sealed\data.<current_gen>.hpa` как есть, под `seal.lock` профиля (09 §4.2, §10.8). Исключения ниже к нему не применяются: кэши в архив профиля и так не попадают (09 §6). Ключ `os_crypt` уже лежит внутри архива (`.hiddenpool/os_crypt_key`, 09 §4.5), поэтому DPAPI при экспорте не нужен.
- Исключения задаёт адаптер движка: тот же метод `EngineAdapter::seal_excludes()`, что убирает кэши из архива зашифрованного профиля (02-engines §3.2; функция одна, отдельного `export_excludes` нет). Списки по движкам — 09 §6.1 (AliasMode) и §6.2 (Camoucat): кэши браузера, файлы блокировки, аварийные дампы. Своих списков у 08 нет.

- Перед экспортом диалог считает размер с учётом исключений (07-ui показывает «Около 2,3 ГБ»).
- **Ключ `os_crypt` (AliasMode).** Из `Local State` читается `os_crypt.encrypted_key` (base64, префикс `DPAPI`), снимается `CryptUnprotectData` от имени текущего пользователя (`hp-platform::dpapi`, единственный `unsafe` этой области), 32 байта кладутся в `secrets.json.enc` под `profiles[<id>].os_crypt_key`. При импорте ключ защищается `CryptProtectData` под пользователем-получателем и записывается в `Local State` импортированного профиля. Если в `Local State` есть `app_bound_encrypted_key`, а у cookies префикс `v20`, экспорт предупреждает: «Часть cookies привязана к этому компьютеру и не перенесётся.» Механизм проверить на спайке M0 (00-gaps, G16): что AliasMode на Windows использует только DPAPI-ключ и что cookies работают у другого пользователя Windows после перешифровки.
- Camoucat: перешифровка не нужна; `key4.db` без основного пароля переносим.
- Импорт данных браузера с другой ОС в v1 не поддерживается: если `source_os` не совпадает с текущей, профили импортируются без данных браузера с пояснением «Данные браузера созданы на `<ОС>` и на этой системе не откроются. Профили импортированы без них.» У зашифрованного профиля в этом случае не импортируется `data.hpa`.

### 4.6 Экспорт: шаги и сбои

Экспорт выполняется как фоновая задача ядра с прогрессом и отменой.

1. Проверка выбора: профили существуют и не в корзине. Профили, запущенные к этому моменту, идут без данных браузера (зашифрованные — без `data.hpa`, 4.1).
2. Блокировка выбранных профилей от запуска и правки на время задачи (`hp-core::transfer`).
3. Снимок строк базы одной читающей транзакцией. Для зашифрованного профиля конверт берётся из базы или из `sealed\envelope.bin`, у кого больше `seq` (при равном — из базы), и урезается до слотов, чьи `key_id` несут экспортируемые архив и блок настроек (09 §3.8, §10.8): так экспорт открывается текущим паролем и не отдаёт получателю ключ будущих архивов источника. Если нужного `key_id` в конверте нет, профиль пропускается: «Конверт ключа не подходит к архиву «`<имя>`». Разблокируйте профиль и повторите экспорт.»
4. Если нужен пароль экспорта: Argon2id (≈1 с), `key_check`. Пароль профиля экспорт не спрашивает.
5. Запись в `<цель>.partial` в той же папке, потоково, с подсчётом SHA-256 каждой записи.
6. `index.json(.enc)`, `manifest.json`, закрытие ZIP, `fsync`, переименование в итоговое имя.
7. Снятие блокировок, запись в журнал аудита (действие `profiles_export`, ID, флаги «данные браузера» и «секреты», число зашифрованных профилей).

| Сбой | Что видит пользователь | Что остаётся на диске |
|---|---|---|
| Нет места | «Не удалось записать архив: на диске `<X:>` нет места. Нужно около `<N>` ГБ.» | `.partial` удаляется |
| Нет доступа к папке | «Нет доступа на запись в `<папка>`. Выберите другую папку.» | ничего |
| Файл профиля занят (антивирус, второй браузер) | «Не удалось прочитать `<путь>`: файл занят другой программой. Повторите позже.» | `.partial` удаляется |
| Отмена | «Экспорт отменён.» | `.partial` удаляется |
| Хранилище секретов заблокировано, а выбраны секреты | до начала: «Чтобы экспортировать секреты, разблокируйте их.» | ничего |
| Конверт зашифрованного профиля не подходит к его архиву | шаг 3; профиль пропущен, в итоге причина | остальное пишется |

Через MCP экспорт относится к опасным действиям и требует подтверждения человеком (главный документ §12, 06-mcp-automation). Секреты маршрутов через MCP не экспортируются никогда; пароль экспорта (данные браузера незашифрованных профилей) и пароль архива при импорте человек вводит в окне приложения по запросу `pwd_…`, который заменяет подтверждение, и агент пароля не видит (06-mcp-automation §5.1).

### 4.7 Импорт: шаги, сопоставление, сбои

1. Прочитать `manifest.json`. `format` не наш: «Это не архив HiddenPool.» `format_version` больше поддерживаемого: «Архив создан в HiddenPool `<app_version>` (формат `<N>`). Обновите приложение.»
2. Если `encrypted`: спросить пароль до предпросмотра и проверить `key_check`. (07-ui в эскизе спрашивает пароль после предпросмотра; у зашифрованного архива список профилей зашифрован, поэтому порядок такой.)
3. Прочитать индекс, проверить каждую запись по правилам безопасности (ниже), сложить размеры, проверить свободное место: размер данных браузера плюс 10 %. Зашифрованные профили проверяются без ключа (09 §10.8): конверт разбирается (09 §3.3), параметры Argon2id в пределах для чужих конвертов (09 §3.2), `key_id` заголовка `data.hpa` и блока настроек есть среди слотов конверта. Не прошёл — профиль пропускается с `ENVELOPE_INVALID` или `KDF_PARAMS_OUT_OF_RANGE`.
4. Предпросмотр (07-ui, 3.12): профили с отметками «движок есть / будет скачан / версии нет в индексе», маршруты «новый / совпадает с существующим «`<имя>`»», группы и этапы к созданию (этап сопоставляется по имени без учёта регистра, как группа; новый этап встаёт в конец списка со своим цветом), дубли идентичности. Зашифрованные профили — с замком, размером архива и пометкой «Зашифрован: откроется паролем профиля»; движка и версии у них до разблокировки не видно. У каждого профиля флажок.
5. Данные браузера распаковываются в `<корень профилей>\.import-<job>\<новый id>\`, каждая запись проверяется (тег AEAD или SHA-256 из индекса). У зашифрованного профиля туда же ложатся `sealed\envelope.bin`, `sealed\settings.bin` и архив под именем `sealed\data.<gen>.hpa`, где `gen` — поколение из заголовка архива (09 §4.7, §10.8); архив не расшифровывается. Затем папки переносятся на итоговые места `<корень профилей>\<новый id>\` (новых ID в базе ещё нет, поэтому ничего не перезаписывается).
6. Одна транзакция: группы, этапы, теги, маршруты с секретами, подписки, расширения из архива (пакеты кладёт `hp-extensions` до транзакции, как в 05-extensions 4.2), профили с новыми ID, идентичности, назначения. Зашифрованный профиль: строка `profile` с `sealed = 1` и закрытыми колонками в `NULL` (2.4), строка `profile_seal` с `state = 'sealed'`, `current_gen = gen` (без `data.hpa` — 0, архив появится при первой остановке), `storage_mode` из `profile.json` (значение, которое `hp-domain` не принимает, заменяется на `disk`), и строки `import_id_map` «старый ID → новый ID» для маршрутов, групп расширений и групп профилей этого задания (09 §10.8). Профиль заблокирован; ссылки из его блока заменяются по карте при разблокировке.
7. Если транзакция не прошла, перенесённые папки удаляются. После `COMMIT` ключи `os_crypt` перешифровываются (4.5); ошибка на этом шаге не отменяет импорт, профиль получает предупреждение «cookies не перенесены: `<причина>`». У зашифрованных профилей этого шага нет: ключ `os_crypt` вписывается при первом открытии (09 §4.5).
8. Итог: «Импортировано `<N>` профилей. Пропущено `<M>`.» со списком причин.

Падение между шагами 5 и 6 оставляет папки без строк в базе. При старте ядро находит в корне профилей папки, которых нет в `profile.dir_name`. Папка с `sealed\envelope.bin` и проверенным архивом подключается как заблокированный профиль (09 §7.5). Остальные показываются в Настройках → Хранилище: «Найдены папки без профиля: `<N>` (`<X>` ГБ).» с кнопкой «Удалить». Сами мы их не удаляем.

**Сопоставление:**

| Сущность | Как ищется существующая | Если нашлась | Если нет |
|---|---|---|---|
| Группа | `name_key` | профиль кладётся в неё | создаётся |
| Тег | `name_key` | используется | создаётся |
| Маршрут | `kind` + `fingerprint` | используется существующий; секреты из архива не применяются, в итоге «маршрут «`<имя>`» уже был, использован он» | создаётся; без пароля архива секреты пустые и маршрут помечен «нужно ввести секреты» |
| Подписка | хост и имя | используется | создаётся |
| Расширение | правила 05-extensions 9.7 | используется | скачивается из магазина или берётся из архива; не вышло — «не восстановлено» |
| Версия движка | `component_install` и индекс | — | профиль создаётся с этой версией; если её нет в индексе, отметка «версия недоступна» и действие «Перевести на `<рекомендованная>`» (для AliasMode с разницей `--fingerprint-explain`, 02-engines). У зашифрованного профиля версия видна только после разблокировки, проверка тогда же |
| Идентичность | `identity.seed` | выбор на профиль: «Пропустить» (по умолчанию), «Импортировать с новой идентичностью», «Импортировать как есть» с предупреждением «Два профиля с одинаковым отпечатком связывают аккаунты» | импортируется |
| Зашифрованный профиль | `key_id` слотов конверта (открыт, 09 §3.3) | «Этот профиль уже есть: «`<имя>`». Импортировать ещё одну копию?» (09 §10.8) | импортируется |
| Имя профиля | `name_key` | к имени добавляется « (2)», « (3)» | как есть |

Импорт всегда создаёт новые профили и ничего не перезаписывает.

**Правила безопасности записей архива** (общие для импорта профилей и маршрутов):

| Правило | Значение |
|---|---|
| Число записей | до 2 000 000 |
| Путь | относительный, разделитель `/`, без `..`, без пустых сегментов, без `:` (диски и потоки NTFS), без имён, зарезервированных Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`), без точки или пробела в конце сегмента, до 512 символов |
| Символические ссылки | отклоняются |
| Записи вне `files` индекса | не читаются |
| Записи `profiles/<id>/sealed/` | только `envelope.bin` (ровно 196 байт после снятия шифрования экспорта), `settings.bin` и `data.hpa`; содержимое архива профиля импорт не распаковывает, его пути проверяет 09 §4.5 при первом открытии |
| Размер | распаковка останавливается, как только записано больше `files[].size`; итог больше суммы из индекса — отказ |
| Ошибка любого правила | «Архив отклонён: `<правило>` (`<путь>`).» Ничего не записано |

### 4.8 Маршруты: экспорт и импорт

- Экран маршрутов экспортирует выделенные маршруты (с звеньями цепочек) и подписки в тот же `.hpz`, у которого `counts.profiles = 0`. Секреты по тем же правилам: только по выбору и под паролем. Импорт идёт по 4.7.
- **Для других программ** (главный документ §13): «Скопировать ссылку» у одного маршрута и выгрузка выделенных маршрутов списком ссылок в текстовый файл (одна строка на маршрут) или файлами `.conf` (WireGuard, AmneziaWG). Форматы задаёт 03-network §9.9, интерфейс — 07-ui §4.2. Это только действие интерфейса, инструмента MCP для него нет (03-network).
- **По умолчанию без секретов:** `socks5://host:port`, `ss://` и прочие ссылки без пароля, ключа и UUID, в `.conf` без `PrivateKey` и `PresharedKey`; первая строка файла `# Пароли и ключи не включены`.
- **С секретами открытым текстом** — только после отдельного флажка «Включить пароли и ключи открытым текстом» (выключен по умолчанию, не запоминается) и предупреждения рядом с ним (`status.warning`), что файл или буфер обмена никак не защищены (тексты флажков, предупреждений и кнопок — 07-ui §4.2). У одного маршрута два пункта меню: «Скопировать ссылку» (без секретов, сразу) и «Скопировать ссылку с паролем…»; второй открывает маленький диалог со своим флажком и предупреждением про буфер обмена, кнопка `[Скопировать]` доступна только с отмеченным флажком. Нужен разблокированный ключ секретов (раздел 3); иначе «Чтобы выгрузить пароли и ключи, разблокируйте секреты.» Первая строка такого файла `# Внимание: файл содержит пароли и ключи открытым текстом`. Ссылку с секретом приложение кладёт в буфер с форматами `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory = 0` и `CanUploadToCloudClipboard = 0` (как в 03-network §9.9), чтобы её не сохранили журнал буфера и синхронизация между устройствами (решение исполнителя спецификации; проверить на спайке M0). Каждая выгрузка с секретами пишется в журнал аудита: действие `routes_export_plain`, ID маршрутов, без значений.
- Секреты внутри `.hpz` по-прежнему только зашифрованы паролем экспорта (4.1, 4.4).
- Импорт из текста, ссылок, `.conf`, Clash и sing-box описывает 03-network.

### 4.9 Версии формата

- `format_version` начинается с 1. Новые необязательные поля версию не меняют: читатель игнорирует незнакомые поля (`#[serde(default)]`, без `deny_unknown_fields`). Несовместимое изменение поднимает версию; импортёр хранит преобразователи от каждой прошлой версии.
- Версии полезной нагрузки (`launch_schema`, `identity.schema`, `params_schema`) лежат внутри JSON сущностей; при импорте их приводит к текущим `hp-domain`, так же как миграция базы (2.6).

---

## 5. Корзина

| Действие | Что происходит в базе | Что с файлами | Подтверждение |
|---|---|---|---|
| В корзину | `deleted_at = now` одной транзакцией для всех выбранных | ничего | нет, тост с «Отменить» (07-ui 3.11); запущенные профили сначала останавливаются после подтверждения |
| Восстановить | `deleted_at = NULL` | ничего | нет |
| Удалить навсегда, Очистить корзину | см. алгоритм ниже | папка удаляется | да, с числом и размером: «Удалить навсегда 12 профилей (8,4 ГБ)? Данные браузеров будут стёрты с диска. Отменить это нельзя.» |
| Срок хранения истёк | как «удалить навсегда» | то же | нет |

- Профиль в корзине не показывается в списках и не запускается. Ссылки на группу, маршрут и расширения сохраняются.
- Срок хранения: 1, 7, 30 (по умолчанию) или 90 дней либо «не удалять автоматически» (`trash.retention_days`). Варианта «удалять сразу» нет: для этого есть «Очистить корзину».
- Уборка: через 60 с после старта и каждые 6 часов.
- Одноразовые профили (`kind = 'disposable'`) в корзину не попадают: их данные стираются при остановке (02-engines).
- Удаление через MCP переносит в корзину; удаление навсегда через MCP требует подтверждения человеком (06-mcp-automation).
- **Зашифрованные профили** (09 §10.9): в корзину, обратно и навсегда — без пароля, удаление данных не раскрывает. Профиль в корзине остаётся зашифрованным. Запущенный зашифрованный профиль перед переносом в корзину останавливается и запечатывается. Размер в подтверждении удаления берётся из `profile_seal.archive_bytes`.

**Окончательное удаление**, по профилю или пакетом:
1. Переименовать папку профиля в `<корень профилей>\.purge\<id>` (один том, атомарно). Нет папки — пропустить шаг. У зашифрованного профиля уходит вся папка: `sealed\` и открытая копия, если она осталась («Ждёт пароля», «Неизвестная открытая копия», 09 §7.5). Если в папке открыт файл (например, `seal.lock` держит живой `memfs`), Windows не даст переименовать каталог; удаление этого профиля откладывается до следующей уборки.
2. Одна транзакция: удалить строки `profile` (каскадом уходят `identity`, `identity_history`, `selfcheck_report`, теги, назначения, `traffic_daily`, а у зашифрованного профиля `profile_seal` и `profile_seal_session`; при `secure_delete` их байты затираются, 2.2).
3. В фоне рекурсивно удалить `.purge\<id>`.

Сбои: файл занят (антивирус, индексатор) — остаток в `.purge` удаляется при следующей уборке, пользователю ничего не показывается, пока папка не провисит дольше суток; после этого в Настройках → Хранилище: «Не удалось удалить данные `<N>` профилей: файлы заняты. `<X>` ГБ.» с кнопкой «Повторить». Падение между шагами 1 и 2: при старте папки в `.purge`, чьи ID ещё есть в базе, возвращаются на место; профиль остаётся в корзине, удаление можно повторить. Папки в `.purge` без строки в базе удаляются.

Данные удаляются обычным удалением файлов. Перезапись перед удалением на SSD стирания не гарантирует (00-gaps, G18), поэтому мы её не делаем и не обещаем. В подсказке к «Удалить навсегда»: «Для надёжного стирания включите шифрование диска (BitLocker).»

**Маршрут и корзина.** Маршрут, которым пользуются профили вне корзины, удалить нельзя: «Маршрутом пользуются `<N>` профилей: `<имена>`.» Если им пользуются только профили в корзине, удаление спрашивает «`<N>` профилей в корзине останутся без маршрута» и одной транзакцией переводит их на встроенный маршрут Direct («без маршрута», 03-network §5.1) и удаляет маршрут. При восстановлении такие профили возвращаются без маршрута (07-ui 3.11). Заблокированные зашифрованные профили ссылаются на маршрут изнутри зашифрованного блока, поэтому база этих ссылок не видит; подтверждение удаления маршрута о них предупреждает, а при разблокировке ссылка на удалённый маршрут обрабатывается по 09 §5.3.

---

## 6. Поставка для Windows x64

**Что есть в M9 (решения исполнителя, проверено на Windows).** Установщик — свой сценарий `installer/hiddenpool.nsi`, без `cargo-packager`. `installer/package.ps1` делает из сборки установщик, портативный архив, суммы и список для обновлений, `installer/test.ps1` ставит, обновляет поверх работающей программы и удаляет её с данными и без. Программа для терминала называется `hiddenpool-console.exe`. Ярлык без AppUserModelID: имя для уведомлений программа записывает сама. Лицензии чужого кода собирает `cargo about` в `THIRD_PARTY_LICENSES.txt`.

**Окно установщика (24.12.2026, новый вид 25.12.2026).** Человек видит не страницы NSIS, а окно самой программы (`crates/hp-app/src/ui/setup`): знак HiddenPool среди зверей, заголовок, строка с папкой и одна кнопка. Кнопка превращается в полосу, которая заполняется, а звери просыпаются от знака к краям; в конце по ним проходит волна прыжков и полоса снова становится кнопкой. При удалении звери засыпают от краёв к знаку. Установщик достаёт программу во временную папку и запускает её с `setup-window`, окно зовёт тот же установщик с `/S /FOLDER <папка>` и ждёт его; удаление так же через `removal-window`. Вся работа осталась в `hiddenpool.nsi`. Если окно не открылось (код 70), показываются обычные страницы NSIS.

Процент настоящий: установщик передаёт в `--size` размер своих файлов (`SectionGetSize`), а окно смотрит, как они растут в папке программы (`setup/unpacked.rs`). При удалении мерить нечего, поэтому числа там нет, а по полосе ходит отрезок.

### 6.1 Выбор установщика: NSIS через cargo-packager

| Критерий | NSIS (`cargo-packager` 0.11.8) | MSI (`cargo-wix` 0.3.9) |
|---|---|---|
| Установка без прав администратора (главный документ §3) | штатно: `install_mode = CurrentUser`, данные установщика в `HKCU` | per-user MSI возможен, но шаблон по умолчанию ставит для всех пользователей, переделка WiX вручную |
| Вопрос «удалить данные?» при удалении | страница деинсталлятора с флажком уже есть в шаблоне (`appdata_paths`) | удаление из «Параметры → Приложения» запускает msiexec в базовом режиме, наши диалоги там не показываются |
| Свой шаг при удалении (`hiddenpool.exe uninstall-cleanup`) | строка в своём шаблоне `.nsi` (`template`) | custom action |
| Тихое обновление и перезапуск | `/S`, `/R` уже поддержаны шаблоном | `msiexec /i … /qn`, перезапуск отдельно |
| Инструменты на сборочной машине | NSIS cargo-packager скачивает сам | нужен WiX Toolset v3.14.1+ или v4+ |
| Подпись | `sign_command` (с `%1`) для exe и деинсталлятора через `!uninstfinalize` | signtool; удобнее для глубокой подписи SignPath (MSI это контейнер) |
| Корпоративное развёртывание через GPO | нет | да; не наша аудитория в v1 |
| Активность проекта | репозиторий обновлялся 2026-12-11, последний релиз крейта 2025-11-27 | обновлялся 2026-07-20 |

Решение исполнителя спецификации: **NSIS через `cargo-packager` 0.11.8 со своим шаблоном `.nsi`**. Решили три вещи: установка для текущего пользователя без UAC, вопрос о данных при удалении и собственный шаг очистки. Цена: деинсталлятор не подписать асинхронной подписью SignPath (11.4), а для GPO нужен будет MSI (не цель v1).

Свой шаблон (параметр `template`, основа — шаблон cargo-packager под Apache-2.0 OR MIT, с сохранением копирайта) обязателен, потому что шаблон по умолчанию:
- ставит программу для текущего пользователя в `$LOCALAPPDATA\${PRODUCTNAME}`, то есть ровно в наш корень данных `%LOCALAPPDATA%\HiddenPool`;
- при запущенном приложении убивает все процессы `hiddenpool.exe` (`KillProcess`), а это и наши `net-worker`: у работающих браузеров пропала бы сеть, что запрещает главный документ §15;
- при удалении данных стирает только перечисленные папки, а не перенесённые корни профилей и компонентов и не ключи в Диспетчере учётных данных.

Поведение своего шаблона проверить на спайке M0.

### 6.2 Что внутри установщика

| Файл | Откуда |
|---|---|
| `hiddenpool.exe` | один бинарник: интерфейс, ядро, MCP, подкоманды `net-worker`, `memfs`, `mcp`, `cli` и служебные (6.4, 7.7). Если версии `libsqlite3-sys` у `arti-client` и `rusqlite` разойдутся, воркер выносится в отдельный `hiddenpool-net.exe` рядом (главный документ §9, 2.1). Тогда оба exe идут вместе везде, где сейчас идёт один `hiddenpool.exe`: установщик, портативный zip (6.5), снимок отката (7.5 шаг 2), замена в портативной версии (7.6), `SHA256SUMS.txt` и аттестация (11.3); ставятся и откатываются они только парой одной версии |
| `uninstall.exe` | собирает NSIS |
| `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE` | корень репозитория (10.1) |
| `THIRD_PARTY_LICENSES.txt`, `THIRD_PARTY_NOTICES.txt` | генерирует релизный CI (10.2) |

Внутри `hiddenpool.exe` (через `include_bytes!`): иконки Lucide, логотипы из `assets/logos/` неизменёнными файлами (10.3), данные Apify fingerprint-suite, каталоги camoucore, данные часовых поясов `tzf-rs` (`tzf-dist`), данные CLDR, тексты стандартных лицензий по SPDX-идентификатору (для «О программе»), сжатый `THIRD_PARTY_LICENSES.json`.

**Не входят**: движки AliasMode и Camoucat, сайдкары Xray-core, hysteria и lyrebird, базы DB-IP, расширения. Всё это приложение скачивает по подписанному индексу (раздел 8): с сайтов апстримов, а lyrebird, если не подойдёт сборка Tor Project, из наших релизов (8.1). Причины в главном документе §3. Не входит и WinFsp: драйвер для режима «в памяти» пользователь ставит сам с сайта WinFsp, приложение только проверяет, что он есть (главный документ §3, 09 §8.8).

Размер установщика фиксируется после M1; CI предупреждает, если он вырос больше чем на 10 % к прошлому релизу.

### 6.3 Установка

- Для текущего пользователя (`install_mode = CurrentUser`), без прав администратора и без UAC. Установщик не ставит драйверов, служб и TUN-адаптеров (главный документ §3). Единственное исключение из правила — драйвер WinFsp для режима «в памяти» — ставит сам пользователь, один раз и по желанию; ни установщик, ни приложение его не ставят (09 §8.1, §8.8).
- Папка: `%LOCALAPPDATA%\Programs\HiddenPool`. Установщик не даёт выбрать папку, равную корню данных или лежащую внутри него: «Эта папка занята данными HiddenPool. Выберите другую.»
- Ярлык в меню «Пуск» `HiddenPool.lnk` с AppUserModelID, равным идентификатору приложения (7.1; шаблон делает это через `ApplicationID::Set`); при старте приложение вызывает `SetCurrentProcessExplicitAppUserModelID` с тем же значением (`hp-platform::aumid`). Без этого не работают системные уведомления. Ярлык на рабочем столе: флажок, выключен по умолчанию.
- Языки установщика: английский и русский (`languages`, свои строки через `custom_language_files`), по умолчанию язык системы.
- Автозапуск установщик не включает; это настройка приложения (`auto-launch` 0.6.1, ключ `HKCU\…\Run`). Ассоциаций файлов и URL-схем в v1 нет.
- Поддерживаемые ОС (главный документ §2, цель 10): Windows 11 x64 проверяется полностью; Windows 10 22H2 (сборка 19045) x64 поддерживается, установщик её не блокирует, но отдельного стенда для неё нет. Сборки старше 19045 установщик не пускает: «HiddenPool работает на Windows 10 версии 22H2 и новее.» (решение исполнителя спецификации: ниже 22H2 у Windows 10 нет обновлений безопасности).
- Запись в `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\…` делает шаблон.

**Установка поверх запущенного приложения.** Вместо проверки по имени процесса шаблон запускает `"$INSTDIR\hiddenpool.exe" instance-status`: код 0 — приложение не запущено, 3 — запущено. Считается каждая копия, которая работает из этой папки: программа пробует замки всех папок с данными, записанных в `DataFolders` (6.4).
- Обычный режим: «HiddenPool запущен. Закройте его и нажмите «Повторить».» Кнопки «Повторить» и «Отмена».
- Тихий режим (`/S`, так ставятся обновления, 7.5): ждать освобождения замка до 60 с, иначе вернуть всё как было, запустить прежнюю версию, если этого просили, и выйти с кодом 2. Само приложение не закрывается ради обновления, пока открыта другая копия из той же папки: полоса обновления говорит, кого оно ждёт.

Мосты `hiddenpool.exe mcp`, которые держат открытыми MCP-клиенты, могут занимать файл exe. Windows не даёт писать поверх программы, которая работает, но даёт её переместить. Поэтому установщик сначала распаковывает новую версию целиком в `hiddenpool.new` рядом с программой, сбрасывает её на диск, ждёт, пока программа не закроется, и потом меняет только имена: прежний файл уходит в `hiddenpool.old\<новое имя>`, новый встаёт на его место, сама программа последней. Оборвётся ли установка на распаковке, вместе с питанием или вместе с процессом, на месте остаётся целая программа. Не встал на место хотя бы один файл — всё возвращается, и прежняя версия снова запускается, если этого просили. Приложение при старте удаляет обе папки, если их никто не держит. Портативная версия и Mac обновляются так же (`hp-app/src/after`), но не ждут: если программу успели открыть снова, остаётся прежняя версия.

Если HiddenPool уже установлен в другой папке, прежняя копия уступает место новой, а запись автозапуска переезжает вместе с ней.

Удаление ждёт всех, кто работает из папки программы: окно, сетевые процессы открытых браузеров, мосты агентов (`uninstall-cleanup` отвечает 3). Папки с данными, которые удалить не вышло, установщик называет поимённо, не больше трёх.

### 6.4 Удаление

Страница деинсталлятора: флажок «Удалить также профили, маршруты, настройки и скачанные движки» (выключен по умолчанию), под ним путь корня данных и пути корня профилей и корня компонентов, если они перенесены. Под флажком строка: «Зашифрованные профили удаляются вместе с остальными, пароль для этого не нужен.»

Деинсталлятор не знает, с какими параметрами запускали программу. Поэтому установленная копия при каждом запуске дописывает свою папку с данными, если её там ещё нет, в значение `DataFolders` своей записи в списке программ Windows. Окно удаления называет папки, которые удалит вместе с программой, а если не знает ни одной, флажка в нём нет. Копия, которая не установлена, этих папок не видит: `uninstall-cleanup --remove-data` портативной удаляет только её данные.

1. Проверка, что приложение не запущено, как в 6.3.
2. Проверка процессов из файла состояния. Замок экземпляра держит только процесс интерфейса, а браузеры, воркеры с сайдкарами и `memfs` живут и без него: при `app.keep_browsers_on_exit = true` (01-architecture §9.4), после «Выйти, не дожидаясь» (09 §9.3) и после падения приложения. Поэтому `uninstall-cleanup` в обоих режимах до любого удаления читает файл состояния `run\state.json` (01-architecture §8.1), проверяет каждую запись по PID и времени создания (01-architecture §8.2, шаг 1) и ищет сирот так же, как приложение при старте (01-architecture §8.3). Живых процессов нет — очистка идёт дальше. Есть — она ничего не удаляет, печатает их список в stdout и выходит с кодом 4, а деинсталлятор показывает:

   > Ещё работают процессы HiddenPool: браузеры профилей — `<N>`, сетевые процессы — `<M>`, шифрование профилей «в памяти» — `<K>`. Закройте окна браузеров профилей и нажмите «Повторить»: сетевые процессы завершатся сами, профили «в памяти» зашифруются сами.
   > `[Отмена]` `[Остановить и продолжить]` `[Повторить]`

   «Остановить и продолжить» запускает очистку с `--stop-processes`: браузеры и воркеры останавливаются мягко, через 10 с принудительно. Процессы `memfs` при выключенном флажке данных не останавливаются никогда: в них может быть единственная копия изменений зашифрованного профиля (01-architecture §8.2, шаг 2а). Очистка ждёт их выхода с прогрессом «Шифрование профилей «в памяти»: осталось `<K>`», «Отмена» прерывает удаление. Если `memfs` не выходит (шифрование не удалось, 09 §8.7), удаление нужно отменить и запустить HiddenPool: он покажет профиль с ошибкой и предложит повторить. При включённом флажке данных `memfs` останавливаются вместе с остальными: данные всё равно удаляются, тома «в памяти» пропадают без запечатывания.
3. Флажок выключен: `hiddenpool.exe uninstall-cleanup --keep-data` удаляет только значение автозапуска (оно указывало бы на удалённый exe). Данные, ключи в Диспетчере учётных данных и база остаются; при повторной установке всё подхватится, открытые копии зашифрованных профилей зашифрует первый старт (09 §7.5).
4. Флажок включён: `hiddenpool.exe uninstall-cleanup --remove-data`:
   - удаляет корень профилей и корень компонентов (пути берёт из `settings.toml`, в том числе перенесённые), затем корень данных;
   - удаляет записи `HiddenPool / vault-dek-<instance-id>-*` в Диспетчере учётных данных;
   - удаляет значение автозапуска;
   - печатает в stdout список того, что не удалось удалить, и возвращает 1, если список не пуст.
5. Если очистка вернула 1, деинсталлятор показывает «Часть данных удалить не удалось: `<пути>`. Удалите их вручную.» и продолжает.
6. NSIS удаляет файлы программы, ярлыки и запись об удалении.

Тихое удаление: `/S` оставляет данные, `/S /REMOVEDATA` удаляет (используется в тесте CI, 11.3). При живых процессах (шаг 2) `/S` ждёт их выхода до 60 с и иначе выходит с кодом 2, ничего не удалив; `/S /REMOVEDATA` останавливает их, как «Остановить и продолжить» при включённом флажке.

Портативная версия удаляется вместе с папкой: в реестре и в Диспетчере учётных данных от неё ничего нет.

### 6.5 Портативный zip

- Имя: `HiddenPool-<version>-windows-x64-portable.zip`. Внутри одна папка `HiddenPool\` с `hiddenpool.exe`, `portable.flag`, `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`, `THIRD_PARTY_LICENSES.txt`, `THIRD_PARTY_NOTICES.txt`.
- Проводник Windows переносит отметку «из интернета» (Mark of the Web) из архива на распакованные файлы, поэтому при первом запуске неподписанной сборки SmartScreen покажет предупреждение, а Windows 11 с включённым Smart App Control не даст её запустить вовсе. README объясняет, как сверить SHA-256 с `SHA256SUMS.txt` и подпись minisign (раздел 9, 11.4).
- Запуск прямо из архива ловит проверка в 1.3.

### 6.6 Поставка для macOS

`installer/package.sh` делает из готовой сборки всё нужное, `installer/test.sh` ставит программу из образа, запускает, закрывает и удаляет её. Обе работают во временной папке, а у проверки там же своя домашняя папка и своя связка ключей.

- `HiddenPool-<version>-macos-arm64.dmg` для людей: внутри `HiddenPool.app` и ссылка на «Программы».
- `HiddenPool-<version>-macos-arm64.zip` для обновлений: тот же `HiddenPool.app`.
- Только процессоры Apple. macOS 13 и новее: число стоит в `.cargo/config.toml` (`MACOSX_DEPLOYMENT_TARGET`), оттуда его берёт и `Info.plist`.
- **Подпись без имени** (`codesign --sign -`). Без неё программа на процессорах Apple не запускается вовсе, а с ней macOS предупреждает при первом открытии. Как открыть, рассказывают README и руководство. Платная учётная запись Apple и заверение (notarization) остаются решением владельца, как и подпись на Windows (11.4).
- `Info.plist` объясняет, зачем браузерам камера, микрофон, место, Bluetooth и локальная сеть: система спрашивает о них от имени той программы, которая открыла браузер.
- Установка: перетащить в «Программы». Портативной версии нет.
- Удаление: Настройки → «О программе» → «Удалить HiddenPool». Программа убирает автозапуск и пометки системы о себе (в `~/Library/Preferences` остаётся пустой файл), по галочке стирает данные вместе с записью в связке ключей, потом кладёт себя в корзину. Пока открыты профили, она этого не делает. Кто просто перенёс программу в корзину, оставил данные на месте. Не убираются пометки самих браузеров: `org.chromium.Chromium.plist`, где записано, откуда он запускался в последний раз, и папки `Chromium` и `camoufox` в `~/Library`, где нет ничего о профилях. Файл и папка `Chromium` общие с обычным Chromium, если он есть у человека.

**Вид образа (26.12.2026).** В открытом `.dmg` живёт бассейн: звери моргают, а главный зверёк прыгает от программы к папке «Программы», и остальные этому радуются. Фон — анимированный PNG на 6,6 секунды по кругу, Finder его проигрывает (проверено на macOS 15 и 26); где анимации нет, виден первый кадр, на котором зверёк уже в пути. На рабочем столе у образа свой значок: зверёк в бассейне внутри диска. Обе картинки рисует код (`crates/hp-ui/src/drawn`) по тем же правилам движения, что и окно установщика, раскладывает `dmgbuild` по `installer/macos/image.py`. Без `dmgbuild` получается простой образ.

### 6.7 Сборка бинарника

- `.cargo/config.toml`: `[target.x86_64-pc-windows-msvc] rustflags = ["-C", "target-feature=+crt-static"]`. Тогда не нужен Visual C++ Redistributable. CI проверяет таблицу импорта (`dumpbin /dependents`): нет `VCRUNTIME140.dll` и `api-ms-win-crt-*`. Проверить на спайке M0, что весь граф зависимостей (GPUI, ring или aws-lc) собирается так.
- `build.rs` в `hp-app` через `embed-resource` 3.0.12 (он уже есть в дереве GPUI): иконка и VERSIONINFO (ProductName и FileDescription `HiddenPool`, FileVersion и ProductVersion из версии workspace, CompanyName `HiddenPool contributors`, LegalCopyright). Иконка `resources/hiddenpool.ico` рисуется из того же кода, что и зверёк в окне; тесты в `hp-ui/src/drawn` следят, чтобы они совпадали. Для macOS из того же рисунка сделан `resources/hiddenpool.icns`: зверёк на белой плитке, как принято у программ Apple. Манифест приложения (`asInvoker`, PerMonitorV2, Common Controls 6, Windows 10 и 11) вкладывает сам GPUI, второй положить нельзя; `longPathAware` в нём нет, поэтому длинные пути профилей пишутся с префиксом `\\?\` (M2). Одинаковые имя продукта и версия во всех файлах требует и SignPath.
- Тот же `build.rs` вызывает `winfsp_wrs_build::build()`: `winfsp-x64.dll` подключается с отложенной загрузкой (`/DELAYLOAD`), и без установленного WinFsp приложение запускается как обычно (09 §8.2). Крейт читает папку WinFsp из реестра машины сборки, поэтому WinFsp стоит на раннерах CI (11.2). Если режим «в памяти» не вошёл в v1 (главный документ §18), этого вызова и зависимости нет.
- Подсистема `windows` (без консольного окна). Для терминала рядом лежит консольная программа `hiddenpool-console.exe` (01-architecture §7.8). Перенаправленные stdin и stdout (мост `mcp`, воркер) работают и без консоли.
- GPUI в release-сборке на Windows нужен `fxc.exe`: путь передаётся через `GPUI_FXC_PATH` (05-rust-gui).
- Профиль release: `lto = "thin"`, `codegen-units = 1`, `debug = "line-tables-only"`, `split-debuginfo = "packed"`. PDB уходит в релиз отдельным архивом для разбора падений.
- В бинарник зашиваются `HP_GIT_SHA` (коммит) и дата сборки из `SOURCE_DATE_EPOCH` (время коммита), без текущего времени: так сборку проще повторить.

---

## 7. Обновления приложения

**Что есть в M9 (решения исполнителя).** Обновления включаются, когда в `hp-domain::app_id` есть имя репозитория и ключ (`UPDATE_KEYS`), а рядом с программой лежит `uninstall.exe` или `portable.flag`; у собранной из исходников копии их нет совсем. Подпись одна: `update-manifest.json.minisig`. Перед установкой делается копия базы `pre-update`. Отката по кнопке нет: прежнюю версию ставят заново и возвращают копию. Список версий браузеров приходит вместе с программой, поэтому раздел 8 об отдельном индексе и настройки `index.*` не сделаны.

### 7.1 Где лежит и как проверяется

- **Владелец и имя репозитория — одна константа** (главный документ §15): `hp-domain::app_id::GITHUB_REPO = "<owner>/<repo>"`. Из неё строятся адреса обновлений (ниже), опубликованного индекса (8.3), индекса пакета данных отпечатков `fpdata-index.json` (04-fingerprints §5.2), релизов с нашей сборкой lyrebird (8.1) и страниц релизов, а также идентификатор приложения `APP_ID = "io.github.<owner>.<repo>"`: AppUserModelID (6.3) и идентификатор установщика в конфигурации cargo-packager, которую пишет `xtask` из той же константы. Владелец задаёт её до первого публичного релиза; `release-check` (11.3) не выпускает никакой релиз, кроме предварительных `-beta.N`, пока в константе заглушка `<owner>`. Потом её можно сменить только вместе с переездом всех пользователей: старые версии ищут обновления по старому адресу. Тест CI ищет в коде адреса `github.com/…` и `github.io/…` нашего репозитория, собранные мимо константы.
- Каждый релиз GitHub содержит `update-manifest.json` и подпись `update-manifest.json.<keyid>.minisig` (9.1).
- Приложение запрашивает `https://github.com/<owner>/<repo>/releases/latest/download/update-manifest.json` и подпись. Это ссылка на файл последнего релиза, а не API, поэтому лимит 60 запросов в час без токена на неё не действует. Pre-release в «latest» не попадают, поэтому в v1 у обновлений один канал, стабильный (решение исполнителя спецификации: каналов beta и nightly главный документ не требует).
- Когда: через 2 минуты после старта, потом раз в 24 часа, и по кнопке «Проверить обновления». Автоматическую проверку выключает `updates.auto_check`. Запросы идут через маршрут для трафика приложения, если он задан (главный документ §9, 03-network).
- HTTP: `reqwest` 0.13.5 с rustls, таймаут 20 с, ответ не больше 64 КиБ.

### 7.2 update-manifest.json

```json
{
  "schema": 1,
  "product": "hiddenpool",
  "version": "0.4.0",
  "released_at": "2026-12-20T12:00:00Z",
  "notes_url": "https://github.com/<owner>/<repo>/releases/tag/v0.4.0",
  "artifacts": {
    "windows-x64": {
      "installer": {
        "name": "HiddenPool-0.4.0-windows-x64-setup.exe",
        "url": "https://github.com/<owner>/<repo>/releases/download/v0.4.0/HiddenPool-0.4.0-windows-x64-setup.exe",
        "size": 23456789,
        "sha256": "<64 hex>"
      },
      "portable": {
        "name": "HiddenPool-0.4.0-windows-x64-portable.zip",
        "url": "https://github.com/<owner>/<repo>/releases/download/v0.4.0/HiddenPool-0.4.0-windows-x64-portable.zip",
        "size": 22345678,
        "sha256": "<64 hex>"
      }
    }
  }
}
```

Для Mac в `artifacts` есть ключ `macos-arm64`, а в нём только `portable`: архив с `HiddenPool.app`. Списки двух систем собирает в один задача `publish` (11.3).

Неизвестная `schema`: обновление не предлагается, в логе предупреждение. Платформы нет в `artifacts`: «Для этой системы обновления пока нет.»

### 7.3 Проверка подписи

- `minisign-verify` `=0.3.2` (MIT, без зависимостей). Открытые ключи обновлений зашиты в `hp-core::trust::UPDATE_KEYS` (до двух ключей, 9.3).
- Порядок: скачать подписи `update-manifest.json.<keyid>.minisig` для каждого доверенного `keyid` (первая найденная), `PublicKey::verify(bytes, &signature, false)`. Последний аргумент запрещает старый формат подписи без предварительного хэширования.
- Подпись не сошлась или подписи для доверенных ключей нет: «Подпись обновления не прошла проверку. Обновление не установлено.» (тексты ошибок обновления ведёт 07-ui §8.2). Кнопки «Скачать» нет; в лог идёт `keyid`.
- Версия из манифеста сравнивается с текущей (`semver` 1.0.28). Не больше текущей или равна `updates.skipped_version`: обновления нет. Старый подписанный манифест от злоумышленника поэтому ничего не меняет.

### 7.4 Скачивание

- Установленная версия качает `installer`, портативная `portable`, тем же загрузчиком, что и браузеры (02 §5.6): в `downloads\` с докачкой по Range, а готовый файл уходит в `updates\<version>\`.
- После загрузки проверяется размер и SHA-256 из подписанного манифеста. Не сошлось: файл удаляется, «Файл обновления повреждён или подменён: контрольная сумма не совпала. Скачайте ещё раз.»
- Сеть: «Не удалось скачать обновление: `<причина>`.» Кнопки «Повторить» и «Скачать вручную» (открывает страницу релиза).
- Нужно 100 МБ свободного места в корне данных, иначе: «Для обновления нужно 100 МБ на диске `<X:>`.»

### 7.5 Применение при запущенных браузерах

Главный документ §15: после нажатия «Установить» обновление ставится само, когда закроются все браузеры и воркеры, или сразу, если пользователь согласился их остановить. Браузеры не убиваются. Дополнительная причина ждать: воркеры маршрутов и процессы `memfs` это тот же `hiddenpool.exe` (`net-worker`, `memfs`), а он не должен поменяться под работающими профилями. Зашифрованные профили перед установкой всегда запечатываются (09 §9.3).

| Состояние | Переход | Что видит пользователь |
|---|---|---|
| Idle | есть новая версия → Available | в сводке «Есть версия 0.4.0» (07-ui), в Настройках → Обновления кнопки «Установить», «Что нового», «Пропустить эту версию» |
| Available | «Установить» → Downloading | прогресс |
| Downloading | проверено → Ready; ошибка → Available с сообщением 7.4 | |
| Ready | нет запущенных профилей, воркеров, профилей в очереди шифрования и процессов `memfs` → Applying; есть → диалог | «Запущено `<N>` профилей. Обновление установится, когда они закроются.» Кнопки «Дождаться закрытия браузеров» (по умолчанию), «Остановить браузеры и обновить» (со списком профилей), «Позже» (тексты — 07-ui §8.2). «Остановить браузеры и обновить» идёт тем же путём, что выход из приложения, вместе с шифрованием зашифрованных профилей (01-architecture §9.4, шаг 1а; 09 §9.3), но без кнопки «Выйти, не дожидаясь»: установка всё равно ждёт конца шифрования и выхода всех `memfs` (01-architecture §9.5) |
| WaitingForProfiles | последний профиль остановлен, очередь шифрования пуста, воркеры маршрутов и все `memfs` завершились (01-architecture §9.5, 09 §9.3) → Applying | в сводке «Обновление ждёт закрытия `<N>` профилей» `[Отменить]` (07-ui §2.1); `<N>` считает запущенные профили и профили в очереди шифрования вместе (09 §9.3). Новые запуски не запрещены; пока они идут, обновление ждёт |
| Applying | см. шаги ниже | окно закрывается, установщик работает без окна |

Шаги Applying:
1. Копия базы `backups\pre-update\`.
2. Снимок текущей версии для отката: `hiddenpool.exe` и файлы лицензий копируются в `updates\rollback\<текущая версия>\`. Хранится один снимок, предыдущий удаляется.
3. `updates\update-state.json`:

```json
{ "v": 1, "from": "0.3.2", "to": "0.4.0", "phase": "applying",
  "install_kind": "installer",
  "package": "updates\\0.4.0\\HiddenPool-0.4.0-windows-x64-setup.exe",
  "rollback_dir": "updates\\rollback\\0.3.2",
  "db_backup": "backups\\pre-update\\hiddenpool-20261220-120501-s7.db",
  "schema_before": 7, "attempts": 0, "updated_at": "2026-12-20T12:05:01Z" }
```

4. Остановить MCP-сервер (мосты получают уведомление о перезапуске, 06-mcp-automation), остановить фоновые задачи, обнулить ключи и настройки зашифрованных профилей в памяти (09 §9.3), сделать `wal_checkpoint(TRUNCATE)`, снять замок экземпляра.
5. Запустить установщик отдельным процессом: `… -setup.exe /S /R` (тихая установка и перезапуск приложения после неё) и завершиться.
6. Установщик ждёт освобождения замка (6.3), ставит файлы и запускает `hiddenpool.exe`.

### 7.6 Портативная версия

Шаги 1–4 те же. Дальше:
1. Архив распаковывается в `updates\<version>\` с проверкой путей (правила 4.7).
2. Текущий процесс вызывает `self_replace::self_replace(<новый exe>)` (`self-replace` 1.5.1): работающий exe заменяется новым на месте.
3. Остальные файлы из архива (лицензии) копируются поверх.
4. Запускается новый `hiddenpool.exe`, старый процесс завершается.

**На Mac** так же обновляется единственная версия. Подпись системы стоит на всём `HiddenPool.app`, поэтому он меняется целиком: новый собирается рядом под скрытым именем, потом имена переставляются (`hp-app/src/after/macos.rs`). Не вышло на любом шаге: на месте остаётся прежняя версия.

### 7.7 Подтверждение и откат

**Подтверждение.** Новая версия при старте читает `update-state.json` и увеличивает `attempts`. Версия считается подтверждённой, когда база открыта и мигрирована, главное окно нарисовало первый кадр и прошло 60 секунд без падения: тогда `phase = "confirmed"`.

**Цикл падений.** Если при старте `attempts ≥ 3`, а подтверждения нет, до запуска GPUI показывается системное окно (`MessageBoxW`, чтобы сработать, даже если падает сам интерфейс): «HiddenPool `<to>` не запускается. Вернуться на версию `<from>`?» Кнопки «Да» и «Нет».

**Откат** (из этого окна, из ошибки миграции в 2.12 или по кнопке «Вернуться на `<from>`» в Настройках → Обновления, пока снимок существует):
1. Текущий процесс запускает `updates\rollback\<from>\hiddenpool.exe rollback-apply --state <путь к update-state.json>` и завершается.
2. `rollback-apply` ждёт освобождения замка до 30 с (иначе код 2).
3. Переименовывает текущий exe в `.old` и копирует на его место exe из снимка.
4. Если `schema_before` меньше текущего `user_version`, то есть миграции прошли: текущая база уходит в `backups\pre-restore\`, на её место встаёт `db_backup`.
5. Для установленной версии в записи об удалении `HKCU\…\Uninstall\…` выставляется `DisplayVersion = <from>`.
6. `phase = "rolled_back"`, `updates.skipped_version = <to>`, запуск старой версии.
7. Старая версия показывает: «Возвращена версия `<from>`. Изменения в базе после `<время>` отменены.» (вторая фраза только если база восстанавливалась). Версию `<to>` она больше сама не предлагает; поставить её вручную можно.

Откат работает без сети: всё нужное лежит в снимке и в копии базы. После подтверждения снимок живёт до следующего обновления.

### 7.8 Сбои обновления

| Сбой | Как обнаруживается | Что видит пользователь |
|---|---|---|
| Нет сети или GitHub недоступен | ошибка запроса | при автоматической проверке ничего; по кнопке «Не удалось проверить обновления: `<причина>`. Если GitHub заблокирован, задайте маршрут для трафика приложения.» |
| Подпись неверна | 7.3 | 7.3 |
| Контрольная сумма | 7.4 | 7.4 |
| Установщик вернул ошибку или не перезапустил приложение | пользователь сам запускает приложение, а `update-state.json` в фазе `applying` и версия старая | «Обновление до `<to>` не установилось. Повторить или скачать вручную?» |
| Новая версия падает | цикл падений | 7.7 |
| Миграция не прошла | 2.12 | кнопка «Вернуться на `<from>`» |
| Нет места | 7.4 | 7.4 |

---

## 8. Подписанный индекс движков, сайдкаров и баз

**В M9 решено иначе (решение исполнителя).** Индекс лежит внутри программы и защищён её подписью, новые версии браузеров приходят с новой версией программы. Разделы 8.3 и 8.4 про отдельную загрузку не сделаны.

### 8.1 Что в индексе

| `kind` | Компоненты | Апстрим (Windows x64) |
|---|---|---|
| `engine` | `aliasmode`, `camoucat` | релизы GitHub `aliasmode/aliasmode-chromium` (теги `v…-aliasmode.N` с манифестом; прежние релизы без манифеста только с пометкой «только для отката», 8.5), `daijro/camoufox` (не старше `beta.42`, 8.5) |
| `sidecar` | `xray`, `hysteria`, `lyrebird` | релизы `XTLS/Xray-core` (архив `Xray-windows-64.zip`, берём `xray.exe` и `LICENSE`); релизы hysteria `app/v…` (один exe `hysteria-windows-amd64.exe`); `lyrebird.exe` из Tor Expert Bundle для Windows x86_64 с `archive.torproject.org` или, если он не подойдёт, наша сборка из наших релизов (ниже) |
| `data` | `dbip-city-lite`, `dbip-asn-lite` | `download.db-ip.com/free/…` (MMDB в gzip, раз в месяц) |

**lyrebird** (главный документ §9). Отдельных сборок под Windows апстрим не публикует: на GitLab Tor Project только исходники. Основной источник — Tor Expert Bundle, который выпускает Tor Project; из архива извлекается только `lyrebird.exe`. Путь внутри архива, версию и работу как управляемого транспорта arti проверить на спайке M0. Если на M0 он не подойдёт, собираем lyrebird сами в CI из закреплённого тега воспроизводимой сборкой и раздаём в своих релизах; лицензия BSD-2-Clause это позволяет, если рядом лежат её текст и копирайт (10.3). Как устроена сборка:
- workflow `build-lyrebird.yml` (запуск вручную с тегом апстрима): исходники по тегу и проверка, что тег указывает на тот же коммит, что записан в workflow; Go закреплённой в workflow версии (не ниже требования `go.mod` тега); `GOOS=windows GOARCH=amd64 CGO_ENABLED=0 go build -trimpath -buildvcs=false -ldflags="-s -w -buildid="` пакета `cmd/lyrebird` (путь проверить по тегу);
- воспроизводимость: та же сборка на втором раннере другой ОС (`ubuntu-24.04` и `windows-2025`) должна дать тот же SHA-256, иначе workflow падает;
- результат — zip с `lyrebird.exe` и `LICENSE` из тега, порядок файлов и время в zip из `SOURCE_DATE_EPOCH` коммита; `actions/attest-build-provenance` для zip и exe;
- публикация в отдельный релиз нашего репозитория `sidecar-lyrebird-<версия>` задачей с `contents: write` в окружении `sidecar` с обязательным одобрением мейнтейнера (ключей minisign в нём нет: файл заверяет подписанный индекс), затем pull request в `index/` с записью `provenance: "hiddenpool-build"` (8.2).

**hysteria** получает конфиг с секретами только по пути к файлу; путь одноразового named pipe и запасной временный файл с доступом только для пользователя задаёт 03-network (главный документ §9). На индекс это не влияет: в нём только сам exe.

Как скачивать, проверять и распаковывать, описывает 02-engines; там же экран «Движки» и полный смысл полей записи версии (02-engines §5.1). Этот раздел задаёт файл индекса, где он лежит, как обновляется и чем подписан. Обе спецификации описывают один и тот же файл `engine-index.json` с одними именами полей.

### 8.2 Формат engine-index.json

```json
{
  "schema": 1,
  "sequence": 42,
  "issued_at": "2026-12-13T12:00:00Z",
  "components": [
    {
      "id": "aliasmode",
      "kind": "engine",
      "name": "AliasMode Chromium",
      "version": "159.0.8154.34-aliasmode.1",
      "browser_version": "159.0.8154.34",
      "channel": "stable",
      "recommended": true,
      "status": "active",
      "status_reason": null,
      "license": "GPL-3.0-only",
      "homepage": "https://github.com/aliasmode/aliasmode-chromium",
      "min_app_version": "0.1.0",
      "engine_meta": { "catalogue_version": 2, "package_version": "0.5.1" },
      "platforms": {
        "windows-x64": {
          "url": "https://github.com/aliasmode/aliasmode-chromium/releases/download/v159.0.8154.34-aliasmode.1/aliasmode-chromium-159.0.8154.34-windows-x64.zip",
          "size": 214909917,
          "sha256": "eb6eb8dc1f11d728f7e4546fefd3433e23e367878c203ab4f2099a41d113b9c3",
          "archive": "zip",
          "archive_root": "aliasmode-chromium-159.0.8154.34-windows-x64",
          "extract": null,
          "executable": "chrome.exe",
          "executable_sha256": "e0a1b141108654a41fc4d03d1f6f95c92f16af954e5d8f16bec73a9aba24afcb",
          "source_url": "https://github.com/aliasmode/aliasmode-chromium/tree/7cb4fd0e4efc4fe218acc5fb3abb0959e9fd0990",
          "license_files": []
        }
      }
    },
    {
      "id": "camoucat",
      "kind": "engine",
      "name": "Camoucat",
      "version": "159.0-beta.43",
      "browser_version": "159.0",
      "channel": "stable",
      "recommended": true,
      "status": "active",
      "status_reason": null,
      "license": "MPL-2.0",
      "homepage": "https://github.com/daijro/camoufox",
      "min_app_version": "0.1.0",
      "engine_meta": { "interface": 1 },
      "notes": { "ru": "Шрифты в архиве разрешены только для исследований, без коммерческого распространения.",
                 "en": "Bundled fonts are licensed for research use only, no commercial distribution." },
      "platforms": {
        "windows-x64": {
          "url": "https://github.com/daijro/camoufox/releases/download/v159.0-beta.43/camoufox-159.0-beta.43-win.x86_64.zip",
          "size": 1327924520,
          "sha256": "e9bba4a1057dec1ecb84c40d860529b67ecd18a70a3ad47ad4055522f3b092b4",
          "archive": "zip",
          "archive_root": "",
          "extract": null,
          "executable": "camoufox.exe",
          "executable_sha256": "<64 hex, заполняет CI при добавлении>",
          "source_url": "https://github.com/daijro/camoufox/tree/v159.0-beta.43",
          "license_files": []
        }
      }
    },
    {
      "id": "xray",
      "kind": "sidecar",
      "name": "Xray-core",
      "version": "26.11.9",
      "channel": "stable",
      "recommended": true,
      "status": "active",
      "status_reason": null,
      "license": "MPL-2.0",
      "homepage": "https://github.com/XTLS/Xray-core",
      "min_app_version": "0.1.0",
      "platforms": {
        "windows-x64": {
          "url": "https://github.com/XTLS/Xray-core/releases/download/v26.11.9/Xray-windows-64.zip",
          "size": 0,
          "sha256": "<64 hex>",
          "archive": "zip",
          "archive_root": "",
          "extract": ["xray.exe", "LICENSE"],
          "executable": "xray.exe",
          "executable_sha256": "<64 hex>",
          "source_url": "https://github.com/XTLS/Xray-core/tree/v26.11.9",
          "license_files": ["LICENSE"]
        }
      }
    },
    {
      "id": "dbip-city-lite",
      "kind": "data",
      "name": "DB-IP IP to City Lite",
      "version": "2026-12",
      "channel": "stable",
      "recommended": true,
      "status": "active",
      "status_reason": null,
      "license": "CC-BY-4.0",
      "attribution": { "text": "IP Geolocation by DB-IP", "url": "https://db-ip.com" },
      "homepage": "https://db-ip.com/db/lite.php",
      "min_app_version": "0.1.0",
      "platforms": {
        "any": {
          "url": "https://download.db-ip.com/free/dbip-city-lite-2026-12.mmdb.gz",
          "size": 0,
          "sha256": "<64 hex сжатого файла>",
          "archive": "gz",
          "archive_root": "",
          "extract": null,
          "executable": null,
          "output": "dbip-city-lite-2026-12.mmdb",
          "output_sha256": "<64 hex распакованного файла>",
          "source_url": null,
          "license_files": []
        }
      }
    }
  ]
}
```

Значения AliasMode и Camoucat взяты из исследований 02 (§11.1) и 03 (§1.3); `<64 hex>` и нулевые размеры заполняет CI при добавлении записи (8.5). Поля движков, которых в этом примере нет (`released_at`, `upstream`, `known_issues`; в записи платформы `unpacked_size`, `entries`, `source_revision`, `patch_series_sha256`; в `engine_meta` Camoucat `source_commit`, `upstream_manifest_sha256`, `juggler_protocol_sha256`), показаны в полном примере 02-engines §5.1.

Записи hysteria и lyrebird в `components` (сокращённо: остальные поля — как у записи Xray; версии — кандидаты 03-network §12):

```json
{ "id": "hysteria", "kind": "sidecar", "name": "Hysteria", "version": "2.14.0", "license": "MIT",
  "homepage": "https://github.com/apernet/hysteria", "provenance": "upstream",
  "platforms": { "windows-x64": {
      "url": "https://github.com/apernet/hysteria/releases/download/app%2Fv2.14.0/hysteria-windows-amd64.exe",
      "archive": "raw", "output": "hysteria.exe", "output_sha256": "<64 hex>",
      "executable": "hysteria.exe", "executable_sha256": "<64 hex>",
      "source_url": "https://github.com/apernet/hysteria/tree/app/v2.14.0", "license_files": [] } } },
{ "id": "lyrebird", "kind": "sidecar", "name": "lyrebird", "version": "0.10.1", "license": "BSD-2-Clause",
  "homepage": "https://gitlab.torproject.org/tpo/anti-censorship/pluggable-transports/lyrebird",
  "provenance": "upstream",
  "platforms": { "windows-x64": {
      "url": "https://archive.torproject.org/tor-package-archive/torbrowser/<версия>/tor-expert-bundle-windows-x86_64-<версия>.tar.gz",
      "archive": "tar.gz", "archive_root": "", "extract": ["tor/pluggable_transports/lyrebird.exe"],
      "executable": "tor/pluggable_transports/lyrebird.exe", "executable_sha256": "<64 hex>",
      "source_url": "<тег lyrebird-0.10.1 в GitLab Tor Project>", "license_files": [] } } }
```

Путь `lyrebird.exe` внутри Tor Expert Bundle проверить на спайке M0. Если используется наша сборка (8.1), у записи `lyrebird` другое: `"provenance": "hiddenpool-build"`, `url` — ассет `lyrebird-<версия>-windows-x64.zip` релиза `sidecar-lyrebird-<версия>` нашего репозитория, `archive: "zip"`, `extract: ["lyrebird.exe", "LICENSE"]`, `executable: "lyrebird.exe"`, `license_files: ["LICENSE"]`; `source_url` по-прежнему указывает на тег апстрима.

| Поле | Смысл |
|---|---|
| `schema` | версия формата; приложение читает только известные версии |
| `sequence` | целое, только растёт; защищает от подсовывания старого индекса |
| `components[].id` + `version` | пара уникальна; профиль закрепляет `version` (главный документ §8) |
| `channel`, `recommended` | `stable` (по умолчанию у всех) или `testing` (видна только при включённом канале в настройках «Движки»); `recommended: true` — версия по умолчанию для новых профилей в своём канале, ровно одна на пару `id` и канал. Запасная версия Camoucat — `stable` с `recommended: false`, не старше `beta.42`: в `beta.41` окно, запущенное без Playwright, не теряет фокус, а обычный режим запускается именно так (главный документ §4, §8; конкретную сборку задаёт 02-engines §5.3) |
| `rollback_only` | `true` — версия только для отката (главный документ §8): прежние релизы AliasMode без манифеста (155.x). Такая запись всегда `recommended: false`, для новых профилей и как обновление не предлагается; выбрать её можно только в выборе версии у существующего профиля (02-engines §5.10, 07-ui §3.9.7), в списке версий она стоит с пометкой «Только для отката». Правила приёма в индекс — 8.5. По умолчанию `false` |
| `provenance` | у сайдкаров: `upstream` (файл апстрима, по умолчанию) или `hiddenpool-build` (наша воспроизводимая сборка из тега апстрима, 8.1); «О программе» пишет у второй «Собран проектом HiddenPool из исходников `<версия>`» (10.5) |
| `status`, `status_reason` | `active`, `deprecated` или `revoked` и текст причины на ru и en (8.6, 02-engines §5.10) |
| `license` | SPDX-идентификатор; текст берётся из встроенных текстов лицензий, если в архиве нет своего |
| `min_app_version` | более старые версии приложения запись не видят |
| `browser_version`, `engine_meta` | данные для адаптера: версия Chromium или Firefox, `catalogue_version` AliasMode, `interface` Camoucat и прочее из 02-engines §5.1 |
| `platforms` | ключи `windows-x64`, `macos-arm64`, `macos-x64`, `linux-x64`, `any` |
| `archive` | `zip`, `tar.gz`, `tar.xz`, `tar.zst`, `gz`, `raw` |
| `archive_root` | папка внутри архива, которая становится корнем установки |
| `extract` | `null` — всё; список путей — только они (Xray, Tor Expert Bundle) |
| `executable`, `executable_sha256` | файл и его хэш после распаковки |
| `output`, `output_sha256` | для `gz` и `raw`: имя и хэш итогового файла |
| `source_url` | ссылка на точную ревизию исходников; для GPL обязательна, по платформе (у macOS-сборок AliasMode своя ревизия, 02 §11.1) |
| `license_files` | файлы лицензий внутри установки, показываются в «О программе» |
| `attribution` | текст и ссылка, которые надо показывать рядом с данными (DB-IP) |

Разбор: `serde` с `#[serde(default)]` для необязательных полей, неизвестные поля игнорируются. Проверки после разбора: URL только `https`, хэши 64 шестнадцатеричных символа, пути `archive_root`, `extract`, `executable`, `output` по правилам 4.7.

### 8.3 Где лежит

| Копия | Где | Доверие |
|---|---|---|
| Встроенная | `index/engine-index.json` из репозитория на коммите сборки, через `include_bytes!` в `hp-core::index` | часть нашего бинарника, подпись не нужна |
| Основная опубликованная | `https://<owner>.github.io/<repo>/index/v1/engine-index.json` и `engine-index.json.<keyid>.minisig` (GitHub Pages) | подпись ключом индекса (9.1) |
| Снимок в каждом релизе приложения | ассеты `engine-index.json` и подписи | подпись |
| Зеркала пользователя | `index.extra_urls`: пробуются по порядку, если основная недоступна | подпись; источник неважен, потому что подпись проверяется всегда |
| Файл | кнопка «Загрузить индекс из файла» на экране «Движки» (вместе с файлом подписи) | подпись |

Решение исполнителя спецификации: GitHub Pages вместо API релизов (нет лимита 60 запросов в час, работает условный GET по ETag) и вместо raw.githubusercontent.com (файл не нужно коммитить с подписью: подпись создаёт workflow публикации). В сетях, где GitHub заблокирован, работает маршрут для трафика приложения и зеркала.

### 8.4 Как приложение обновляет индекс

- Когда: через 30 с после старта, раз в 24 часа и при открытии экрана «Движки», если с прошлой проверки прошло больше часа. Выключается `index.auto_refresh`.
- Запрос с `If-None-Match`; ответ 304 — ничего не делать. Размер ответа до 1 МиБ.
- Принятие нового индекса:
  1. подпись ключом из `hp-core::trust::INDEX_KEYS` (как в 7.3);
  2. `schema` известна; иначе индекс не применяется, на экране «Движки» подсказка «Вышла новая схема списка версий. Обновите HiddenPool, чтобы видеть новые версии движков.»;
  3. `sequence` больше, чем у действующего индекса (максимум из встроенного и сохранённого): заменить сохранённый атомарно (`index\engine-index.json` и подпись, запись во временный файл и переименование); равен — ничего; меньше — отклонить, в лог «отклонён индекс с sequence `<n>`, действует `<m>`».
- Действующий индекс: из встроенного и сохранённого берётся тот, у которого `sequence` больше. Сохранённый при каждом чтении проверяется по подписи заново.
- Если последнее успешное обновление было больше 30 дней назад: «Список версий не обновлялся `<N>` дней. Проверьте сеть или маршрут для трафика приложения.» Блокировки нет: срока годности у индекса нет, чтобы приложение работало офлайн (решение исполнителя спецификации).

### 8.5 Как индекс обновляем мы

- Источник: `index/engine-index.json` в репозитории. Меняется только через pull request; `CODEOWNERS` назначает ревьюера на `index/`.
- `ci.yml` при изменении `index/**` запускает `cargo xtask index-validate`: схема, `sequence` больше опубликованного, для каждой новой или изменённой записи скачать файл, сверить размер и SHA-256, распаковать, сверить `executable_sha256` и `output_sha256`, проверить, что `extract` и `executable` существуют. Для обычной записи AliasMode дополнительно: тег вида `v…-aliasmode.N` и в релизе есть `manifest.json` (02-engines §6.1). Правила по видам записей:

| Запись | Что проверяет `index-validate` |
|---|---|
| AliasMode с `rollback_only: true` (прежние релизы без манифеста, 155.x; главный документ §8) | в релизе апстрима есть `SHA256SUMS.txt`; скачанный архив совпадает с его строкой и с `sha256` записи; `executable_sha256` посчитан нашим сборщиком после распаковки; `recommended: false`; в pull request лежит отчёт стенда детекта `index/stand-reports/aliasmode-<version>.md`. Без отчёта запись не принимается: в подписанный индекс версия попадает только после стенда |
| AliasMode без манифеста и без `rollback_only` | отклоняется |
| Camoucat | версия не старше `v159.0-beta.42` (сравнение по версии Firefox, затем по номеру `beta`; главный документ §4: в `beta.41` ошибка фокуса окна #1037) |
| Сайдкар с `provenance: "hiddenpool-build"` | файл скачивается из релиза нашего репозитория, и у него есть аттестация сборки workflow `build-lyrebird.yml` нашего репозитория (`gh attestation verify`) |
| lyrebird из Tor Expert Bundle | подпись архива (`.asc` рядом с ним) проверяется ключом подписи Tor Browser, закреплённым в `index/keys/` |

- Перед включением новой версии движка в `recommended` проходит стенд детекта (главный документ §18); шаблон pull request содержит этот пункт.
- После слияния в `main` workflow `publish-index.yml` в окружении `index` (с обязательным одобрением мейнтейнера) подписывает файл и публикует на GitHub Pages.
- `index-watch.yml` раз в неделю ищет новые версии апстримов (AliasMode, Camoucat без флага prerelease, Xray-core, hysteria, Tor Expert Bundle, а при нашей сборке lyrebird — новые теги lyrebird) и раз в месяц новую DB-IP Lite, затем открывает pull request с черновиком записи. Решает человек.

### 8.6 Отзыв версий

Статусы записи задаёт 02-engines §5.10; здесь их действие на компоненты всех видов.

- `status = "deprecated"`: запуск разрешён; новые установки этой версии не предлагаются; у профилей с ней в таблице и в панели пометка «Версия `<v>` устарела: `<причина>`. Переведите профиль на другую версию.»
- `status = "revoked"`: установка и запуск запрещены. Профиль видит «Версия `<v>` отозвана: `<причина>`» и действие «Перевести на `<recommended>`». Применяется, если сборка апстрима вредоносна, подменена или выдаёт настоящий IP.
- Отозванный сайдкар блокирует запуск маршрутов, которым он нужен, с тем же текстом.

---

## 9. Ключи подписи

### 9.1 Пары ключей

| Ключ | Подписывает | Где проверяется |
|---|---|---|
| `update` | `update-manifest.json`, `SHA256SUMS.txt` каждого релиза | приложение (7.3); люди по README |
| `index` | `engine-index.json`; `fpdata-index.json` пакета данных отпечатков (04-fingerprints §5.2) | приложение (8.4) |

- Формат minisign (Ed25519). Подписи создаёт `cargo xtask sign` на крейте `minisign` `=0.11.0`, проверяет приложение крейтом `minisign-verify` `=0.3.2`. Тест CI подписывает и проверяет пример с `allow_legacy = false` (проверить на спайке M0, что `minisign` 0.11 по умолчанию создаёт подпись с предварительным хэшированием).
- Два ключа вместо одного: индекс подписывается часто и частично автоматически, обновления редко; утечка одного ключа не даёт подменить другое.
- Имя файла подписи содержит идентификатор ключа: `<файл>.<keyid>.minisig`, где `keyid` — 8 байт идентификатора ключа minisign в шестнадцатеричном виде. Так можно публиковать подписи сразу двумя ключами во время смены.

### 9.2 Хранение

- Ключ создаёт мейнтейнер на своём компьютере (`cargo run -p hp-core --example update-key`); секретный ключ в формате minisign зашифрован паролем.
- В GitHub: секреты `MINISIGN_KEY` и `MINISIGN_PASSWORD` в окружении `release`, а не в репозитории: секрет репозитория читает рабочий процесс любой ветки. У окружения обязательное одобрение мейнтейнером и ограничение веткой `main`: выпуск запускается с неё, а тег ставит публикация черновика.
- Резервные копии: две, офлайн (менеджер паролей и зашифрованный носитель).
- Открытые ключи: в `hp-core::trust` (`UPDATE_KEYS`, `INDEX_KEYS`, до двух в каждом), в README и в `SECURITY.md`.

### 9.3 Смена и компрометация

- Плановая смена: релиз N добавляет новый открытый ключ в список доверенных. С этого релиза манифест и индекс подписываются обоими ключами (две подписи с разными `keyid`) в течение 6 месяцев, затем только новым; старый ключ убирается из кода.
- Компрометация: выпускается версия, которая убирает скомпрометированный ключ; публикуется предупреждение в README, `SECURITY.md` и описании релиза с просьбой поставить эту версию вручную, сверив SHA-256. Тот, кто владеет украденным ключом, может подписать что угодно для версий, которые этот ключ ещё доверяют; честно описываем это в `SECURITY.md`.

---

## 10. Лицензии

### 10.1 Наша лицензия

- `MIT OR Apache-2.0` (главный документ §15): `LICENSE-MIT` и `LICENSE-APACHE` в корне, `license = "MIT OR Apache-2.0"` в `[workspace.package]`.
- `NOTICE` в корне, в установщике и в портативном zip (6.2, 6.5). Содержит: копирайт и лицензию HiddenPool; строку `WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos` со ссылкой `https://github.com/winfsp/winfsp`; объяснение, что HiddenPool линкуется с DLL WinFsp по исключению WinFsp для открытых программ (FLOSS exception), и это исключение действует, только пока программа открыта: тот, кто соберёт закрытый форк, теряет его и должен договариваться с автором WinFsp о коммерческой лицензии (главный документ §15, 09 §8.1). Тот же абзац есть в README.
- Вклады принимаются на тех же условиях (inbound = outbound), это написано в `CONTRIBUTING.md`; CLA нет.
- В репозитории нет кода и текстов Donut Browser (главный документ §2, анти-цели).

### 10.2 cargo-deny и cargo-about

`deny.toml` (`cargo-deny` 0.22.3):

```toml
[licenses]
allow = ["MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause",
         "ISC", "0BSD", "Zlib", "Unicode-3.0", "MPL-2.0", "CC0-1.0", "Unlicense", "BSL-1.0"]
confidence-threshold = 0.9
# Исключения по крейтам (например, лицензия OpenSSL у aws-lc-sys, если он есть в графе) добавляются
# только через [[licenses.exceptions]] с комментарием, почему это допустимо.

[bans]
multiple-versions = "warn"        # GPUI тянет дубли; запрет сделал бы сборку невозможной
deny = [{ name = "openssl-sys" },  # TLS только rustls или schannel
        { name = "winfsp" },       # привязки winfsp-rs под GPL-3.0 без исключения; берём MIT-крейт winfsp_wrs (09 §8.2)
        { name = "winfsp-sys" }]

[advisories]
yanked = "deny"
ignore = []                       # каждое исключение с идентификатором, причиной и датой пересмотра

[sources]
unknown-registry = "deny"
unknown-git = "deny"
allow-git = ["https://github.com/zed-industries/gpui", "https://github.com/longbridge/gpui-kit"]
```

GPL, LGPL и AGPL в списке разрешённых нет. У `arti-client` фича `hs-pow-full` (тянет LGPL `equix` и `hashx`) выключена, и `cargo deny` это проверяет. `winfsp_wrs` тянет `windows-sys` 0.52 рядом с нашей версией: это дубль, `multiple-versions = "warn"` его пропускает, причина записана комментарием в `deny.toml` (09 §8.2). Сам WinFsp не крейт и в граф Cargo не входит: его DLL пользователь ставит вместе с драйвером, обязательства по нему — 10.3.

`about.toml` (`cargo-about` 0.9.3) с тем же списком в `accepted`. Релизный CI выполняет `cargo about generate --workspace --locked --fail --format json -o target/licenses/cargo-about.json`; `cargo xtask licenses` объединяет результат с `licenses/assets.toml` и пишет:
- `THIRD_PARTY_LICENSES.txt`: в установщик, zip и ассеты релиза;
- `THIRD_PARTY_LICENSES.json`: сжимается и встраивается в `hiddenpool.exe` через переменную `HP_LICENSES_JSON` при сборке. В отладочных сборках без неё «О программе» пишет «Список лицензий есть в релизных сборках»;
- `THIRD_PARTY_NOTICES.txt`: строки об авторстве и оговорки «HiddenPool не связан с …» для каждого логотипа из `licenses/assets.toml` и уведомления о товарных знаках из тех же строк i18n, что блок «Товарные знаки» (07-ui §8.2; главный документ §14); на английском и русском; в установщик, zip и ассеты релиза. Те же строки показывает «О программе» (10.5).

`licenses/assets.toml` описывает всё, чего нет в графе Cargo: шрифты, иконки, данные, логотипы. Запись: путь в репозитории, название, SPDX, копирайт, ссылка на источник; у логотипа ещё SHA-256 файла в источнике (файл не меняется), условия использования, строка об авторстве и оговорка о несвязанности. Логотипы лежат отдельными неизменёнными файлами в `assets/logos/` вместе с текстами своих лицензий (главный документ §14; какие логотипы и где видны — 07-ui §18). Тест CI падает, если в `assets/` есть файл без записи или логотип без строки об авторстве и оговорки.

### 10.3 Обязательства по компонентам

| Компонент | Как попадает к пользователю | Лицензия | Что требуется | Как выполняем |
|---|---|---|---|---|
| AliasMode Chromium | приложение пользователя качает с GitHub апстрима | GPL-3.0 | мы не распространяем, обязанностей распространителя нет. Если когда-нибудь зеркалируем: текст GPL и доступ к соответствующему исходному коду той же сборки | показываем лицензию и ссылку на точную ревизию исходников по платформе (`source_url`) на экране «Движки» и в «О программе» |
| Camoucat | качает приложение пользователя с GitHub апстрима | MPL-2.0; внутри uBlock Origin (GPL-3.0) и шрифты «только для исследований» | не распространяем; архив никогда не перепаковываем и не зеркалируем | лицензия, ссылка на исходники, заметка о шрифтах (`notes` в индексе) |
| Xray-core | качает приложение пользователя | MPL-2.0 | при распространении: исходники изменённых файлов MPL; мы не меняем и не распространяем | лицензия из архива (`LICENSE`), ссылка на тег |
| hysteria | качает приложение пользователя | MIT | сохранять копирайт и текст | текст лицензии и ссылка |
| lyrebird | качает приложение пользователя: из Tor Expert Bundle или, если он не подойдёт на M0, нашу сборку из наших релизов (8.1) | BSD-2-Clause | сохранять копирайт и текст; при нашей сборке мы распространяем бинарник и обязаны положить их рядом | текст лицензии и ссылка; в нашем zip файл `LICENSE` из тега апстрима, в «О программе» пометка о нашей сборке (8.2 `provenance`) |
| WinFsp 2.2 (драйвер и `winfsp-x64.dll`) | пользователь ставит сам с сайта WinFsp; мы не распространяем ни установщик, ни DLL; `hiddenpool.exe` линкуется с DLL с отложенной загрузкой (6.7) | GPLv3 с исключением для открытых программ (FLOSS exception) | условия исключения (09 §8.1): наша лицензия открытая; строка `WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos` и ссылка на репозиторий WinFsp в интерфейсе и во всей документации для пользователя; программа не линкуется и не распространяется вместе с закрытым ПО | строка и ссылка `https://github.com/winfsp/winfsp` в «О программе» (10.5), в настройках режима «в памяти» (09 §12.9) и в README; `NOTICE` и README предупреждают, что закрытый форк теряет исключение (10.1); привязки только MIT-крейт `winfsp_wrs`, `winfsp-rs` под GPL запрещён в `deny.toml` (10.2). Если режим «в памяти» не вошёл в v1 (главный документ §18), линковки нет, и строки об авторстве, абзаца в `NOTICE` и README тоже нет |
| DB-IP IP to City Lite, ASN Lite | качает приложение пользователя | CC BY 4.0 | ссылка «IP Geolocation by DB-IP» там, где показаны результаты | подпись со ссылкой у результатов проверки маршрута (03-network, 07-ui) и в «О программе» |
| Данные часовых поясов (`tzf-dist`, через `tzf-rs` 2.3.1) | встроены в наш бинарник | код MIT, данные ODbL-1.0 (из OpenStreetMap через timezone-boundary-builder) | атрибуция OpenStreetMap, уведомление об ODbL; база доступна на тех же условиях | в «О программе»: «Границы часовых поясов: © участники OpenStreetMap, ODbL 1.0» и ссылка на исходную базу; текст ODbL встроен |
| Данные Apify fingerprint-suite | встроены | Apache-2.0 | текст лицензии, NOTICE (если есть), пометка об изменённых файлах | в `THIRD_PARTY_LICENSES`; наша предобработка данных описана в `licenses/assets.toml` как изменение |
| Каталоги camoucore | встроены | MIT | копирайт и текст | в `THIRD_PARTY_LICENSES` |
| Данные CLDR | встроены | Unicode-3.0 | копирайт и текст | в `THIRD_PARTY_LICENSES` |
| Иконки Lucide | встроены | ISC; иконки, взятые из Feather, MIT | оба текста и копирайта | в `THIRD_PARTY_LICENSES` |
| Крейты Rust | встроены | по `cargo-about` | тексты и копирайты | `THIRD_PARTY_LICENSES` |
| GeoLite2 (по желанию) | качает приложение пользователя по его ключу MaxMind | GeoLite EULA + CC BY-SA 4.0 | атрибуция; удалять устаревшие базы за 30 дней; не передавать третьим лицам | в «О программе» и у результатов, если включено; зеркала не используем |
| Логотипы движков, протоколов, магазинов | встроены неизменёнными файлами из `assets/logos/`. Сейчас: Hysteria2, Trojan, Shadowsocks, Xray (Project X), AmneziaWG, Camoucat и логотип Firefox у источника addons.mozilla.org (главный документ §14) | по файлу (MIT, MPL, CC BY) | файл без изменений, строка об авторстве, оговорка «HiddenPool не связан с …» | файл и текст лицензии в `assets/logos/`, запись в `licenses/assets.toml`; строка и оговорка в «О программе» (10.5) и в `THIRD_PARTY_NOTICES.txt` (10.2). WireGuard, Tor, Chromium и Chrome Web Store — только после письменного разрешения владельца знака. До разрешения, а также у VLESS, VMess и AliasMode (своего логотипа нет) интерфейс показывает название и наш нейтральный знак типа в едином стиле, никогда кружок с буквой (07-ui §18) |

### 10.4 Юридические оговорки, которые остаются открытыми

- GPL «mere aggregation» не применяется: GPL-компонентов мы не распространяем.
- Патентованные кодеки в сборках AliasMode и запрет шрифтов Camoucat на коммерческое распространение касаются апстримов; мы их не раздаём (главный документ §3). Перед любым коммерческим использованием нужна консультация юриста; это сказано в README.
- Формулировку выполнения условий исключения WinFsp (10.3) проверяет юрист перед первым публичным релизом (главный документ §18).

### 10.5 Экран «О программе»

Раздел в Настройках, простые списки без карточек (правила 08-ui-design-rules). Блоки, их порядок и тексты задаёт 07-ui §8.2. Здесь — откуда каждый блок берёт данные и какие условия лицензий он выполняет (10.3).

| Блок (07-ui §8.2) | Данные и обязательства |
|---|---|
| Приложение | версия, коммит (короткий хэш), дата сборки, режим приложения (установка, портативный, свой каталог), пути корня данных, корня профилей и корня компонентов (1.3), лицензия MIT OR Apache-2.0 с текстами |
| Действия | «Скопировать сведения о системе»: версия, коммит, сборка Windows, режим приложения, пути корня данных, корня профилей и корня компонентов с `C:\Users\<имя>` заменённым на `%USERPROFILE%`, состояние хранилища секретов без значений, версии движков и сайдкаров, состояние WinFsp; без имён и числа зашифрованных профилей |
| Сторонние лицензии | встроенный `THIRD_PARTY_LICENSES.json` (10.2) с поиском: крейт или файл, версия, лицензия, текст |
| Внешние программы | сайдкары из `component_install` и индекса: название, версия, лицензия (SPDX; текст из `license_files` или встроенных текстов), ссылка на исходники этой версии (`source_url`); у сайдкара с `provenance: "hiddenpool-build"` пометка о нашей сборке (8.2) |
| Системные компоненты | WinFsp: найденная версия или «не установлен», лицензия, строка `WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos` и ссылка `https://github.com/winfsp/winfsp` (условие лицензии, 10.3; 09 §12.9). Блока нет, если режим «в памяти» не вошёл в v1 |
| Движки | движки из `component_install` и индекса: лицензия, ссылка на точную ревизию исходников по платформе (`source_url`; у AliasMode это условие GPL, 10.3), заметка о шрифтах Camoucat (`notes` индекса) |
| Данные | DB-IP с атрибуцией (`attribution` индекса, CC BY 4.0), границы часовых поясов (OpenStreetMap, ODbL), CLDR, Apify fingerprint-suite, camoucore: название, лицензия, копирайт, ссылка |
| Иконки и логотипы | Lucide и логотипы из `assets/logos/`: название, лицензия, копирайт, ссылка; у логотипов строка об авторстве и оговорка «HiddenPool не связан с …» из `licenses/assets.toml`, те же, что в `THIRD_PARTY_NOTICES.txt` (10.2, 10.3) |
| Товарные знаки | уведомления о товарных знаках, те же, что в `THIRD_PARTY_NOTICES.txt` |
| Приватность | текст ниже |

Текст о приватности (его же требует README, 11.4): «HiddenPool не отправляет телеметрию. Сетевые запросы самого приложения: GitHub (обновления, движки, сайдкары), GitHub Pages (список версий), сайты Tor Project и DB-IP (мосты и гео-базы), Chrome Web Store и addons.mozilla.org (расширения), сервисы определения IP и STUN (проверка маршрутов). Проверку обновлений и списка версий можно выключить.» Если 07-ui его изменит, верен 07-ui, а README следует за ним.

Тот же раздел о приватности и о политике подписи кода нужен на странице загрузки (README), этого требует SignPath (11.4).

**Что обязан содержать README** (сводка обязательств этого документа):
- как сверить SHA-256 файла с `SHA256SUMS.txt` и подпись minisign этого файла открытым ключом `update` (9.1); прямо сказано, что первый публичный релиз не подписан Authenticode, SmartScreen покажет предупреждение, а Windows 11 с включённым Smart App Control не даст запустить программу вовсе (главный документ §15, 11.4);
- поддерживаемые ОС: Windows 11 x64 проверяется полностью, Windows 10 22H2 поддерживается без отдельного стенда (6.3);
- раздел «Политика подписи кода» и заявление о приватности (выше, 11.4);
- строку об авторстве WinFsp со ссылкой и абзац о том, что закрытый форк теряет исключение WinFsp (10.1, 10.3);
- оговорку о консультации юриста перед коммерческим использованием (10.4);
- то, что файл `settings.toml` нельзя править при запущенном приложении (01-architecture §13).

---

## 11. Релизный CI на GitHub Actions

**Что есть (24.12.2026).** `ci.yml` проверяет код и гоняет тесты на `windows-2025` и `macos-26`, `browsers.yml` по просьбе ставит оба браузера самой программой и смотрит на них глазами страниц, `package.yml` на каждое изменение в `main` собирает установщик и образ, ставит, запускает и удаляет их на чистых машинах; файлы лежат на странице прогона две недели. `release.yml` по кнопке зовёт `ci.yml` и `package.yml` и складывает черновик выпуска. Пока в `UPDATE_KEYS` нет ключа, список версий не подписывается и не выкладывается.

### 11.1 Workflows

| Файл | Когда | Что делает |
|---|---|---|
| `ci.yml` | pull request и push в `main` | проверки качества, тесты, лицензии; проверка индекса при изменении `index/**` |
| `release.yml` | вручную; тег `v*` ставит публикация черновика | сборка, тесты, упаковка, подпись (заглушка), контрольные суммы, манифест, черновик релиза |
| `nightly.yml` | каждую ночь | смоук-тесты реальных движков на Windows (состав задаёт 02-engines), `cargo deny check advisories` |
| `publish-index.yml` | push в `main` с изменением `index/**` | подпись индекса и публикация на GitHub Pages (окружение `index`) |
| `index-watch.yml` | раз в неделю | pull request с новыми версиями апстримов (8.5) |
| `build-lyrebird.yml` | вручную, с тегом апстрима; нужен, только если lyrebird из Tor Expert Bundle не подошёл на M0 | воспроизводимая сборка lyrebird и релиз `sidecar-lyrebird-<версия>` (8.1) |

На раннерах Windows перед сборкой ставится WinFsp 2.2: `msiexec /i winfsp-2.2.<build>.msi /qn` с проверкой SHA-256 закреплённого установщика. Он нужен `winfsp_wrs_build` в `build.rs` (6.7) и тестам `hp-memfs` с набором `winfsp-tests` (09 §8.2). Установщик WinFsp живёт только на раннере и в наши артефакты не попадает. Если режим «в памяти» не вошёл в v1, шага нет.

### 11.2 ci.yml

| Задача | Раннер | Команды |
|---|---|---|
| Формат | `windows-2025` | `cargo fmt --all --check` |
| Линтер | `windows-2025`, `ubuntu-24.04`, `macos-15` | `cargo clippy --workspace --all-targets --locked -- -D warnings` (группа pedantic и `unwrap_used`, `expect_used`, `panic` на уровне workspace, главный документ §16) |
| Тесты | `windows-2025` полностью; `ubuntu-24.04` крейты без платформенного кода | `cargo nextest run --workspace --locked --profile ci` (`cargo-nextest` 0.9.152: таймауты на тест, чтобы зависший сетевой тест не вешал CI) |
| Сборка на других ОС | `ubuntu-24.04`, `macos-15` | `cargo check --workspace --locked`: код кроссплатформенный с первого дня. На Ubuntu перед сборкой ставятся системные пакеты, которые требует GPUI для Wayland и X11 (список в документации GPUI) |
| Зависимости | `ubuntu-24.04` | `cargo deny --all-features check` |
| Лицензии | `ubuntu-24.04` | `cargo about generate … --fail`, тест `licenses/assets.toml` |
| Миграции | в тестах | `migrations.lock`, миграция из каждой фикстуры прошлых схем |
| Индекс | `windows-2025`, при изменении `index/**` | `cargo xtask index-validate` |

Тулчейн закреплён в `rust-toolchain.toml` (последняя стабильная версия на момент M1, компоненты `rustfmt` и `clippy`, цель `x86_64-pc-windows-msvc`); обновление раз в шесть недель отдельным pull request.

### 11.3 release.yml

1. **build** (`windows-2025`): checkout; установка WinFsp (11.1); `cargo xtask release-check` (тега с версией workspace ещё нет, в `CHANGELOG.md` есть раздел версии, `migrations.lock` дополнен, в PATCH-релизе нет новых миграций, в `hp-domain::app_id::GITHUB_REPO` нет заглушки, если версия не `-beta.N`, 7.1; `NOTICE` на месте); fmt, clippy, nextest, deny; `cargo about` и `cargo xtask licenses`; поиск `fxc.exe` в Windows SDK и `GPUI_FXC_PATH`; `cargo build --release --locked -p hp-app` с `HP_LICENSES_JSON`, `HP_GIT_SHA`, `SOURCE_DATE_EPOCH`; проверка таблицы импорта (6.7); `hiddenpool.exe --version`; артефакт `exe-unsigned`.
2. **sign-exe**: заглушка (11.4), передаёт артефакт дальше.
3. **package** (`windows-2025`): `cargo packager --release --formats nsis` со своим шаблоном; `cargo xtask portable-zip`; тест установщика на раннере: `setup.exe /S`, проверка файлов, ярлыка, записи в `HKCU\…\Uninstall`, `hiddenpool.exe --version`, установка поверх, `uninstall.exe /S` с проверкой, что данные остались, повторная установка и `uninstall.exe /S /REMOVEDATA` с проверкой, что данных нет; запуск портативной сборки с `--version` и проверкой, что появилась папка `data\`.
4. **sign-installer**: заглушка.
5. **publish** (`ubuntu-24.04`, окружение `release` с одобрением): `cargo xtask checksums` (`SHA256SUMS.txt`), `cargo xtask update-manifest`, `cargo xtask sign` для манифеста и `SHA256SUMS.txt`; `actions/attest-build-provenance` для установщика, zip и exe (аттестация происхождения сборки, пока нет Authenticode); `gh release create v<версия> --draft` с текстом из `CHANGELOG.md` (для `-beta.N` с `--prerelease`) и ассетами:

```
HiddenPool-<v>-windows-x64-setup.exe
HiddenPool-<v>-windows-x64-portable.zip
HiddenPool-<v>-windows-x64-pdb.zip
SHA256SUMS.txt                SHA256SUMS.txt.<keyid>.minisig
update-manifest.json          update-manifest.json.<keyid>.minisig
engine-index.json             engine-index.json.<keyid>.minisig   (снимок опубликованного)
THIRD_PARTY_LICENSES.txt      THIRD_PARTY_NOTICES.txt
```

6. Мейнтейнер ставит черновик на чистую Windows 11 x64 (виртуальная машина), проходит чек-лист релиза и публикует. Это единственный ручной стенд: Windows 10 22H2 поддерживается без своего стенда (главный документ §2, цель 10; 6.3). Только после публикации манифест виден по ссылке `releases/latest/download/…`.

### 11.4 Подпись Authenticode (заглушка до SignPath)

Решение главного документа §15: первый публичный релиз выходит без подписи Authenticode.
- Шаги подписи в конвейере есть с первого дня (задачи sign-exe и sign-installer в 11.3), но пока пропускаются: `cargo xtask sign-windows <файлы>` ничего не подписывает и пишет в лог «сборка без подписи». `sign_command` в конфиге cargo-packager указывает на неё же (для деинсталлятора). Подключение подписи меняет только эти шаги.
- README до подписи честно объясняет (10.5): как сверить SHA-256 с `SHA256SUMS.txt` и подпись minisign; что SmartScreen покажет предупреждение о неизвестном издателе; что Windows 11 с Smart App Control в режиме принудительной проверки не даст запустить неподписанную программу, и объяснить это из самого приложения нельзя, потому что оно не запустится.
- Заявка в SignPath Foundation подаётся сразу после первого публичного релиза: раньше программа её не принимает, она требует уже выпущенный проект.
- Если SignPath откажет (его условия исключают программы, которые обходят меры безопасности, и антидетект-браузер могут к ним отнести), выбор платной подписи остаётся за владельцем (главный документ §15, §18). Шаги sign-exe и sign-installer тогда подключаются к выбранному способу без других изменений конвейера.
- Подключение SignPath Foundation:
  1. В README и на странице загрузки раздел «Политика подписи кода»: упоминание SignPath.io и сертификата SignPath Foundation, роли (авторы, ревьюеры, одобряющие) со ссылками на участников, заявление о приватности (10.5).
  2. Двухфакторная аутентификация у всех участников в GitHub и SignPath.
  3. Задача sign-exe: загрузить `exe-unsigned` как артефакт GitHub, отправить запрос на подпись официальным действием SignPath, дождаться ручного одобрения, скачать подписанный exe. Только он идёт в установщик и zip.
  4. Задача sign-installer: то же для `setup.exe`.
- Деинсталлятор NSIS подписывается внутри сборки синхронной командой (`!uninstfinalize`), а SignPath работает асинхронно через артефакты. Как подписать деинсталлятор, выяснить при подключении (см. «Открытые вопросы»); до этого он без подписи.

### 11.5 Версии

- SemVer, одна версия на весь workspace (`[workspace.package] version`), теги `vX.Y.Z`. До 1.0 версии `0.Y.Z`.
- MINOR: новые функции и миграции базы. PATCH: только исправления, **без миграций** (проверяет `release-check`), чтобы откат внутри минорной линии не трогал базу.
- Предварительные версии `vX.Y.Z-beta.N` публикуются как pre-release и обновлением не предлагаются (7.1).
- `CHANGELOG.md` в формате Keep a Changelog; текст релиза берётся из него.
- Схема базы (`user_version`) и `format_version` архива нумеруются отдельно от версии приложения.

### 11.6 Безопасность CI

- Все сторонние actions закреплены по полному SHA коммита.
- По умолчанию `permissions: contents: read`; `contents: write`, `id-token: write`, `attestations: write` только у задачи publish.
- Нет `pull_request_target`; секреты только в окружениях `release` и `index` с одобрением. Окружение `sidecar` (8.1) секретов не держит, но тоже требует одобрения и даёт `contents: write` только задаче публикации сборки lyrebird.
- Везде `--locked`; Dependabot раз в неделю для `github-actions` и `cargo`.

---

## 12. Структура кода

| Крейт | Модули | Ответственность |
|---|---|---|
| `hp-domain` | `app_id` | константа `GITHUB_REPO` и `APP_ID` (7.1) |
| `hp-platform` | `paths`, `instance`, `keychain`, `dpapi`, `msgbox`, `aumid`, `console`, `drive`, `fs`, `clipboard` | корень данных, корни профилей и компонентов и правила 1.3; замок и канал активации; трейт `Keychain` и его реализация на Windows; `CryptProtectData` и `CryptUnprotectData`; системные окна сообщений; AppUserModelID; `AttachConsole`; тип диска и свободное место; `fs::cloud_sync_root` и `fs::volume_caps` для проверок переноса (1.6; их же использует 09, 09 §14.4); запись в буфер обмена с форматами, которые не пускают ссылку в журнал буфера (4.8). Здесь весь `unsafe` этой области, каждый блок с `// SAFETY:` и тестом |
| `hp-store` | `db` (открытие, PRAGMA, проверки), `migrations`, `actor`, `read`, `repo::{profile, group, tag, identity, route, setting, secret, component, mcp_token, profile_seal}`, `vault`, `backup` (копии и вычистка сеансовых обёрток, 2.11), `archive` (чтение и запись формата 4.2–4.4 без бизнес-логики), `audit` | всё, что касается файлов базы и формата архива. Криптопримитивы (Argon2id, AES-256-GCM, STREAM, HKDF, правило пароля) — вызовы крейта `hp-crypto` (09 §14.2); своей криптографии в `hp-store` нет |
| `hp-core` | `transfer` (экспорт и импорт, сопоставление 4.7, записи `sealed/` зашифрованных профилей), `trash`, `storage_move` (перенос обеих папок, 1.6), `updates` (машина состояний 7.5), `index` (встроенный и сохранённый индекс, обновление, отзыв, `rollback_only`), `trust` (открытые ключи), `licenses` (данные для «О программе») | сценарии поверх хранилища; вызываются из единой шины команд |
| `hp-app` | `main` (проверка цикла падений до GPUI, 7.7), подкоманды `instance-status`, `uninstall-cleanup`, `rollback-apply`, `--data-dir` | точка входа; `anyhow` только здесь |
| `xtask` (не поставляется) | `release-check`, `licenses`, `portable-zip`, `checksums`, `update-manifest`, `sign`, `keygen`, `sign-windows`, `index-validate`, `check-binary` | релизные операции; крейт `minisign` только здесь; конфигурацию cargo-packager пишет из `hp-domain::app_id` |

Ошибки: у каждого крейта свой тип через `thiserror` 2.0.21 (`StoreError`, `VaultError`, `ArchiveError`, `KeychainError`, `UpdateError`, `IndexError`, `PathsError`). Ошибки, которые видит человек, ядро переводит в `UserError { key, hint_key, details }` с ключами i18n; тексты в этом документе — русские черновики этих ключей, окончательные тексты ведёт 07-ui. Коды, общие с шифрованием профилей (`KDF_OUT_OF_MEMORY`, `CLOUD_SYNC_FOLDER`, `ENVELOPE_INVALID`, `KDF_PARAMS_OUT_OF_RANGE`, `PASSWORD_OUTDATED`), задаёт каталог 09 §13.1.

---

## 13. Решения исполнителя спецификации

Сводка; причины стоят в тексте у каждого решения.

1. На Linux корень данных в `XDG_DATA_HOME` (1.2).
2. В портативном режиме уведомления через трей, без записи AppUserModelID в реестр (1.4).
3. `synchronous = FULL` (2.2).
4. Журнал аудита в отдельной базе `audit.db` в корне данных (2.10).
5. Отказ записи в журнал аудита не отменяет действие, кроме подтверждаемых MCP-вызовов (2.10).
6. `keyring-core` и `windows-native-keyring-store` вместо обёртки `keyring` (3.3).
7. Параметры Argon2id: 256 МиБ, t = 3, p = 4 (3.4). Длину пароля (15 символов) задаёт главный документ §13.1.
8. Пароль обязателен, если в архиве секреты или данные браузера незашифрованных профилей; архив с паролем шифруется целиком (4.1).
9. Расширение `.hpz` и потоковое шифрование STREAM (4.2, 4.4).
10. Перешифровка ключа `os_crypt` при экспорте данных AliasMode (4.5).
11. Нет варианта «удалять из корзины сразу» (5).
12. NSIS через cargo-packager со своим шаблоном (6.1).
13. Установщик не пускает сборки Windows старше 10 22H2 (6.3); список поддерживаемых ОС задаёт главный документ §2.
14. Один канал обновлений в v1 (7.1).
15. Как устроена запасная сборка lyrebird: Go без cgo, две сборки на разных ОС с одинаковым SHA-256, аттестация, отдельный релиз (8.1). Сам выбор источника задаёт главный документ §9.
16. Индекс на GitHub Pages; без срока годности (8.3, 8.4).
17. Шрифты системные, вшитых файлов шрифтов нет (07 §16.8).
18. `secure_delete = ON` на соединении писателя для всех удалений (2.2).
19. Корень компонентов по умолчанию — сам корень данных; одна служба и один журнал `folder-move.json` для переноса обеих папок; `method: "rename"` при сбое возвращает переименованное, а не удаляет (1.6).
20. Ссылка с секретом кладётся в буфер без журнала буфера и облачной синхронизации; выгрузка с секретами пишется в аудит (4.8).
21. Правила приёма `rollback_only` и Camoucat не старше `beta.42` в `index-validate`, отчёт стенда детекта файлом в `index/stand-reports/` (8.5).
22. Константа репозитория в `hp-domain::app_id`, из неё же идентификатор приложения (7.1).
23. В портативном режиме папки не переносятся; корень компонентов нельзя перенести в папку облачной синхронизации (1.6, 02-engines §5.14).
24. Флажок «Не спрашивать для этого профиля» — отдельная колонка `profile.skip_direct_prompt`, как `kind` и `launch_mode`, а не поле JSON `profile.launch`: у зашифрованного профиля она закрыта вместе с маршрутом (2.4, 2.9).
25. Таблицы `identity_history` и `selfcheck_report` и колонки поиска `fp_*` в `identity` для данных 04-fingerprints §3.5 и §11.5 (2.4).
26. Деинсталлятор при живых процессах из файла состояния ничего не удаляет и выходит с кодом 4; без флажка данных `memfs` не останавливается никогда; тихое удаление ждёт их 60 с (6.4).
27. `THIRD_PARTY_NOTICES.txt` генерирует `cargo xtask licenses` из записей `licenses/assets.toml`, отдельно от `THIRD_PARTY_LICENSES.txt` (10.2).

## 14. Что проверить на спайке M0

1. Сборка одного бинарника с `rusqlite =0.42.0`, `rusqlite_migration =2.8.0` и `arti-client` 0.49 (`static-sqlite`): одна копия `libsqlite3-sys`. Не сошлось — воркер в отдельном `hiddenpool-net.exe` (главный документ §9, 2.1).
2. `keyring-core` + `windows-native-keyring-store`: создание, чтение, удаление записи через `Entry::new_in_store`; тип хранения (`CRED_PERSIST_*`) и можно ли его задать; поведение при остановленной службе VaultSvc и отображение ошибок.
3. Свой шаблон NSIS в cargo-packager: папка `%LOCALAPPDATA%\Programs\HiddenPool`, проверка через `instance-status` вместо убийства процессов, переименование занятого exe, вызов `uninstall-cleanup`, AppUserModelID на ярлыке, `/S /R`, `/S /REMOVEDATA`, русский язык, загрузка NSIS в CI.
4. Сборка с `+crt-static` всего графа (GPUI, TLS-бэкенд) и отсутствие `VCRUNTIME140.dll` в импорте.
5. Перешифровка `os_crypt` AliasMode через DPAPI: cookies открываются у другого пользователя Windows после импорта; нет ли app-bound шифрования.
6. `lyrebird.exe` из Tor Expert Bundle: путь в архиве, версия, проверка подписи Tor Project, работа как управляемого транспорта arti на Windows. Не подошёл — запасная сборка по 8.1: два раннера дают одинаковый SHA-256, собранный `lyrebird.exe` работает с arti.
7. Подпись `minisign` 0.11 в xtask и проверка `minisign-verify` 0.3.2 с запретом старого формата.
8. `self-replace` 1.5.1 на Windows для портативного обновления и `rollback-apply`.
9. `VACUUM INTO` под WAL при активном писателе: блокировка писателя не дольше секунды на базе в 100 МБ.
10. Время Argon2id (256 МиБ, t = 3, p = 4) на слабом процессоре, цель до 1,5 с.
11. Smart App Control на чистой Windows 11: что происходит с нашим неподписанным `hiddenpool.exe` и с сайдкарами, как это распознать.
12. Редирект `releases/latest/download/…` и ETag на GitHub Pages через `reqwest` с rustls.
13. Форматы буфера обмена `CanIncludeInClipboardHistory` и `CanUploadToCloudClipboard` со значением 0: ссылка с секретом не появляется в журнале буфера Windows 11 (Win+V) и не уходит в облачную синхронизацию буфера (4.8).
14. `VACUUM INTO` с последующим `DELETE FROM profile_seal_session` при `secure_delete = ON`: в файле копии нет байтов сеансовых обёрток (2.11, 09 §3.7).

---

## Вопросы к главному документу

Все вопросы, которые эта спецификация задавала, главный документ закрыл. Новых вопросов нет.

1. **Токены MCP** (хэш или шифрование) — решено в главном документе §12 и §13: хранится только хэш, в секреты AES-256-GCM токены не входят (2.5, 3.1).
2. **Подпись своего приложения** — решено в главном документе §15 и §18: первый релиз без подписи с честным README, шаг подписи в конвейере пропускается, заявка в SignPath сразу после первого релиза, при отказе выбор платной подписи за владельцем (11.4, 10.5).
3. **База в `%APPDATA%` (Roaming)** — решено в главном документе §13: все данные, включая базу и `settings.toml`, в `%LOCALAPPDATA%\HiddenPool` (1.1).
4. **Перенос только папки профилей** — решено в главном документе §13: папку движков с внешними программами тоже можно перенести (1.6).

---

## Тесты

Принципы главного документа §16: тесты пишутся до кода, интеграционные тесты на локальных фейках, без сети, кроме отдельных задач CI.

**Пути и экземпляр (`hp-platform`)**
- Таблица 1.3: каждое правило и их приоритет; пути с кириллицей и пробелами; путь длиннее 260 символов (создание, копирование, удаление).
- Проверки старта: папка без права записи, сетевой путь `\\server\share`, exe внутри `%TEMP%`; перенесённый корень профилей или компонентов на отключённом диске (подменённый путь): приложение стартует, запуск профиля отвечает текстом 1.3.
- Установленный режим: база, `settings.toml` и `instance.lock` лежат в `%LOCALAPPDATA%\HiddenPool`; в `%APPDATA%` приложение не создаёт ничего (проверка по снимку каталога до и после первого запуска).
- Замок: второй процесс получает `activate` и выходит с 0; первый процесс убит, замок свободен; первый «завис» (тестовый сервер не отвечает), второй выходит с 1.

**Перенос папок профилей и движков**
- Обе папки: тот же том (rename) и другой том (на раннере есть `C:` и `D:`); возврат корня компонентов в корень данных; после переноса движок запускается, `component_install.rel_path` не менялся.
- Отказ на каждом шаге через внедрение ошибок файловой системы: старая папка цела, настройка не изменилась.
- Падение в каждой фазе (журнал оставлен, процесс перезапущен): восстановление по таблице 1.6. Отдельно: сбой сразу после `rename` до смены фазы — профили и движки возвращены, ничего не удалено; у корня компонентов сбой между `rename` `engines\` и `sidecars\`.
- Проверки цели: цель внутри `engines\` или корня профилей; цель-папка облачной синхронизации при зашифрованном профиле «на диске» — `CLOUD_SYNC_FOLDER`, перенос не начался; без таких профилей — только предупреждение; корень компонентов в облачную папку — перенос не начался; том exFAT — предупреждение 09 §7.7; открытая копия зашифрованного профиля, живой `memfs` или запущенный воркер с внешней программой (для движков) — перенос не начался; воркер без внешних программ перенос движков не держит; в портативном режиме кнопок переноса нет.
- `identity_history` и `selfcheck_report`: шестая запись истории и одиннадцатый отчёт вытесняют самые старые в той же транзакции; колонки `fp_*` совпадают с `search_keys(payload)` после каждой записи идентичности.
- Зашифрованный профиль: `seal.lock` не копируется; перенос на тот же том проходит, хотя перед ним блокировки брались; после переноса профиль открывается паролем.

**База (`hp-store`)**
- Миграции: с пустой базы; из фикстуры каждой вышедшей схемы; `migrations.lock` ловит правку вышедшего файла; база новее приложения не открывается; чужой `application_id`.
- Внешние ключи и триггеры: удаление маршрута удаляет его секреты; маршрут с рабочими профилями не удаляется (`RESTRICT`); каскад удаления профиля.
- `name_key`: «Группа» и «группа» конфликтуют; NFC.
- Актор: 1000 параллельных одиночных заданий; групповая фиксация, где одно задание падает, а соседи фиксируются; массовое задание откатывается целиком; события приходят только после `COMMIT`; закрытый канал даёт `WriterGone`; `json_each` с 10 000 ID.
- Резервные копии: копия во время записи; восстановление через `restore-pending.json`; копия старше схемы мигрирует; копия с недоступным ключом даёт KeyMissing.
- Сеансовые обёртки в копиях: копия каждого вида (ежедневная, перед миграцией, перед обновлением), сделанная при открытой копии зашифрованного профиля, не содержит строк `profile_seal_session` и их байтов (поиск значения `wrapped_keys` по файлу копии, для 48 и 80 байт); при сбое между `VACUUM INTO` и вычисткой временный файл не становится копией. Удаление строки в основной базе при `secure_delete = ON` затирает её байты в файле базы (после `wal_checkpoint(TRUNCATE)`).
- Восстановление копии запрещено, пока есть открытая копия зашифрованного профиля или живой `memfs`; после восстановления копии, сделанной до смены пароля профиля, новый пароль открывает профиль, старый получает `PASSWORD_OUTDATED`, конверт в базе не откатился (09 §4.2).
- Схема `profile`: незашифрованный профиль с `engine = NULL`, `kind = NULL`, `launch_mode = NULL` или `skip_direct_prompt = NULL` отклоняется `CHECK`; `kind = 'normal'` и `launch_mode = 'disposable'` отклоняются; зашифрованный с `NULL` в закрытых колонках принимается; `hp-domain` отклоняет зашифрованный профиль с непустой закрытой колонкой (в том числе `skip_direct_prompt`).
- Настройки: `launch.direct_policy` вне `allow`, `ask`, `deny` отклоняется `hp-domain`; без строки в базе действует `ask`.
- Повреждение: испорченный файл даёт сценарий 2.12; `SQLITE_FULL` через диск малого объёма (VHD в CI на Windows) даёт сообщение и работу дальше.

**Секреты**
- AES-GCM: шифрование и расшифровка; перестановка шифротекста в другую строку или поле не расшифровывается; изменённый `key_version` в AAD не расшифровывается.
- Контрольное значение: чужой DEK даёт KeyMissing, а не мусор.
- Фейковый `Keychain`: `NoEntry`, отказ доступа, тихий отказ записи (обратное чтение не совпало).
- Смена DEK с внедрённым сбоем после каждого шага: после перезапуска секреты читаются, лишние записи ключей удалены. Строки `profile_seal_session` перешифрованы новым ключом и после смены открываются; строка, которая не расшифровалась, удалена.
- Сброс секретов удаляет и строки `profile_seal_session`; пароли и архивы зашифрованных профилей не тронуты.
- Режим пароля: неверный пароль; смена пароля; NFC (одинаковый пароль в составной и разложенной форме даёт один ключ); параметры Argon2id читаются из базы.
- Правило пароля портативного режима и пароля экспорта — та же `PasswordPolicy`, что у пароля профиля (09 §11): 14 символов после NFC отклоняются, 15 проходят (считаются кодовые точки); оценка `zxcvbn` 2 отклоняется, 3 проходит; повтор не совпал — ошибка; при разблокировке короткий старый пароль не отклоняется по длине.
- Настоящий Диспетчер учётных данных на раннере Windows: запись, чтение, удаление под уникальным именем.
- Типы секретов: `Debug` печатает `[secret]`; компиляционный тест (doc-тест с `compile_fail`), что `Serialize` для них не реализован.

**Экспорт и импорт**
- Круговой тест: профили, маршруты с цепочкой, подписки, расширения, с паролем и без; результат совпадает, ID новые.
- Шифрование STREAM: перестановка, обрезка и подмена куска ловятся; неверный пароль ловится `key_check`.
- Безопасность: zip-slip, абсолютные пути, `..`, `:`, имена `CON` и `NUL`, символические ссылки, запись больше заявленного размера, лишняя запись вне индекса; во всех случаях на диске ничего не появилось.
- Сопоставление: группа и этап по имени, маршрут по `fingerprint`, дубль идентичности с тремя вариантами, конфликт имён.
- Профиль запущен: экспорт без данных браузера.
- Нет места во время экспорта: `.partial` удалён. Падение между раскладкой папок и транзакцией: папки «без профиля» найдены.
- `format_version` больше поддерживаемого; неизвестные поля игнорируются.
- Только на Windows: перешифровка `os_crypt` через DPAPI (пара `CryptProtectData` и `CryptUnprotectData` в тестовом профиле).
- Зашифрованный профиль: экспорт без пароля профиля и без пароля экспорта; в архиве `sealed/envelope.bin`, `sealed/settings.bin`, `sealed/data.hpa` с `deflate: false`, нет `identity.json`, `browser/…` и ключа `os_crypt` в `secrets.json.enc`; `profile.json` и строка индекса содержат только открытые поля; маршрут такого профиля в открытом `.hpz` отсутствует. Экспорт профиля, ждущего смены ключа, кладёт конверт с одним нужным слотом (09 §3.8); из двух конвертов берётся тот, у которого больше `seq`.
- Импорт зашифрованного профиля: файл назван по поколению из заголовка, `current_gen` равен ему; без `data.hpa` — `current_gen = 0`; повреждённый конверт и параметры Argon2id вне пределов пропускают профиль с кодом; повтор того же `key_id` спрашивает подтверждение; `import_id_map` заполнена, а в базе нет ничего, что связывает импортированный маршрут с заблокированным профилем; после разблокировки ссылки заменены. Падение между раскладкой и транзакцией: папка с `sealed\envelope.bin` и архивом подключена как заблокированный профиль.

**Корзина**
- Уборка на границе срока (подменённые часы); «не удалять автоматически».
- Падение между переименованием в `.purge` и транзакцией; занятый файл (открытый дескриптор без общего удаления) переживает уборку и удаляется в следующую.
- Маршрут, которым пользуются только профили в корзине.
- Заблокированный зашифрованный профиль: в корзину, обратно и навсегда без пароля; при окончательном удалении в `.purge` уходят `sealed\` и оставшаяся открытая копия, строки `profile_seal` и `profile_seal_session` удалены каскадом; папку, где `seal.lock` держит другой процесс, уборка пропускает и удаляет в следующий раз.

**Маршруты для других программ (4.8)**
- Без флажка в ссылках и `.conf` нет пароля, ключа и UUID, первая строка `# Пароли и ключи не включены`; с флажком секреты есть, первая строка предупреждения; без разблокированных секретов выгрузка с флажком недоступна; в журнале аудита `routes_export_plain` без значений.
- Только на Windows: ссылка с секретом в буфере несёт форматы `CanIncludeInClipboardHistory` и `CanUploadToCloudClipboard` со значением 0.

**Обновления**
- Манифест: верная подпись; неверная; подпись неизвестным ключом; старый формат подписи отклонён; версия не новее; пропущенная версия.
- Машина состояний 7.5 с фейковыми часами, фейковым установщиком и запущенными профилями: ожидание, «остановить и установить», отмена. Обновление ждёт очередь шифрования и живой `memfs`; «остановить и установить» сначала запечатывает зашифрованные профили.
- `release-check` отказывает релизу, кроме `-beta.N`, пока в `hp-domain::app_id::GITHUB_REPO` заглушка; тест CI находит адрес нашего репозитория, собранный мимо константы.
- Цикл падений: три запуска без подтверждения показывают окно отката (окно подменено в тесте).
- `rollback-apply` во временной папке: exe заменён, база восстановлена только если менялась схема, `DisplayVersion` (в тестовой ветке реестра).
- Портативное обновление через `self-replace` на раннере Windows.

**Индекс**
- Подпись; `sequence` меньше действующего отклонён; равный не меняет ничего; встроенный против сохранённого; неизвестная `schema`; `min_app_version`; статусы `deprecated` и `revoked`; проверка путей в `archive_root`, `extract`, `executable`.
- `index-validate` в CI на настоящих файлах апстрима.
- `index-validate`: запись AliasMode без манифеста принимается только с `rollback_only: true`, `recommended: false`, совпадением с `SHA256SUMS.txt` и отчётом стенда; Camoucat `beta.41` отклоняется; запись `provenance: "hiddenpool-build"` без аттестации отклоняется.
- Приложение: версия с `rollback_only` не предлагается новым профилям и как обновление, выбирается только в выборе версии у существующего профиля (02-engines §5.10).

**Поставка и лицензии**
- Сценарий установщика из 11.3 на раннере.
- `uninstall-cleanup` (6.4) с фейковым файлом состояния: живой браузер, воркер или `memfs` из файла (и сирота без записи) — ничего не удалено, код 4, список в stdout; запись с чужим временем создания (PID занят другим процессом) не мешает; `--stop-processes` с `--keep-data` останавливает браузеры и воркеры, но не `memfs` и ждёт его выхода; с `--remove-data` останавливает и `memfs`; `/S` при живом процессе выходит с кодом 2 через 60 с, ничего не удалив.
- `check-binary`: нет `VCRUNTIME140.dll`.
- `cargo deny`, `cargo about --fail`, каждый файл в `assets/` описан в `licenses/assets.toml`; каждый компонент индекса виден в «О программе» с лицензией и ссылкой (тест модели экрана на фейковом индексе).
- Каждый логотип в `assets/logos/` лежит рядом с текстом своей лицензии, совпадает по SHA-256 с файлом источника из `licenses/assets.toml` (без изменений) и есть в `THIRD_PARTY_NOTICES.txt` и в модели «О программе» со строкой об авторстве и оговоркой «HiddenPool не связан с …»; `THIRD_PARTY_NOTICES.txt` лежит в установщике и в портативном zip.
- `cargo deny` падает, если в графе появился `winfsp` или `winfsp-sys`.
- Строка об авторстве WinFsp и ссылка есть в модели «О программе» и в разделе настроек режима «в памяти»; `NOTICE` и README содержат её и абзац о закрытом форке (тест ищет строку в файлах); `NOTICE` лежит в установщике и в портативном zip.

## Открытые вопросы

1. **Имя владельца репозитория на GitHub** — решено в главном документе §15: одна константа в коде, владелец задаёт её до первого публичного релиза (7.1). Само значение остаётся за владельцем; `release-check` не выпустит релиз с заглушкой.
2. **Ключ восстановления секретов.** После переустановки Windows или переноса базы ключ в Диспетчере учётных данных теряется, и секреты пропадают (3.6). Можно дать «Сохранить ключ восстановления» в файл под паролем. Это новая функция, которой нет в главном документе; нужно решение владельца.
3. **Экспорт ссылок и `.conf` с секретами открытым текстом** — решено в главном документе §13: по умолчанию без секретов, с секретами только после отдельного флажка и предупреждения (4.8).
4. **Подпись деинсталлятора NSIS через SignPath.** SignPath подписывает файлы асинхронно через артефакты, а деинсталлятор NSIS подписывается во время сборки. Нужно выяснить у SignPath, есть ли для проектов Foundation синхронный путь, или собирать установщик в два прохода.
5. **Согласование DDL 05-extensions с 2.3.** Закрыт: таблицы 05-extensions §3.2 приведены к соглашениям 2.3 (`STRICT`, внешние ключи на `profile(id)`, `name_key` вместо `COLLATE NOCASE`).
6. **Минимальная версия Windows** (00-gaps, G4) — решено в главном документе §2, цель 10: Windows 11 x64 проверяется полностью, Windows 10 22H2 поддерживается без своего стенда (6.3).
