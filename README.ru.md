<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/pool-dark.svg">
  <img alt="HiddenPool" src="docs/media/pool-light.svg" width="880">
</picture>

<h3>Менеджер браузерных профилей для Windows и macOS</h3>

У каждого профиля свой отпечаток, свой прокси и свои cookies.<br>
Аккаунт не нужен, данные лежат на вашем диске, число профилей не ограничено.

<a href="https://github.com/ayato-dev/hiddenpool/releases/latest"><img alt="Версия" src="docs/media/badge-version.ru.svg" height="28"></a>
<a href="#windows"><img alt="Windows 10, 11" src="docs/media/badge-windows.svg" height="28"></a>
<a href="#macos"><img alt="macOS 13+" src="docs/media/badge-macos.svg" height="28"></a>
<a href="#сборка-из-исходников"><img alt="Rust, GPUI" src="docs/media/badge-rust.svg" height="28"></a>
<a href="#агенты"><img alt="MCP: Claude, Cursor, Codex" src="docs/media/badge-mcp.svg" height="28"></a>
<a href="#лицензия"><img alt="Лицензия: MIT, Apache 2.0" src="docs/media/badge-license.ru.svg" height="28"></a>

<a href="https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/media/windows-ru-dark.svg"><img alt="Скачать для Windows" src="docs/media/windows-ru-light.svg" height="64"></picture></a>
&nbsp;
<a href="https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-macos-arm64.dmg"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/media/macos-ru-dark.svg"><img alt="Скачать для macOS" src="docs/media/macos-ru-light.svg" height="64"></picture></a>

[Портативная версия](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-portable.zip) &nbsp;•&nbsp;
[Все файлы и версии](https://github.com/ayato-dev/hiddenpool/releases) &nbsp;•&nbsp;
[Руководство](docs/guide.ru.md) &nbsp;•&nbsp;
[In English](README.md)

</div>

<br>

<a href="docs/media/demo.ru.mp4"><img alt="Видео: создаём профиль, открываем его, смотрим отпечаток и прокси" src="docs/media/demo.ru.webp" width="100%"></a>

<div align="center"><sub>Нажмите на картинку, чтобы открыть видео в полном размере.</sub></div>

## Возможности

<table>
<tr>
<td width="50%" valign="top">

### <img src="docs/media/tile-fingerprint.svg" width="32" align="top" alt=""> Отпечаток

Windows, Mac, Linux, Android или iPhone. Можно взять одну из сотен готовых моделей, собрать устройство из компонентов и сохранить его как пресет, вставить отпечаток из другой программы или получать новый при каждом запуске.

</td>
<td width="50%" valign="top">

### <img src="docs/media/tile-proxy.svg" width="32" align="top" alt=""> Прокси и VPN

HTTP, HTTPS, SOCKS4, SOCKS5, Shadowsocks и цепочки из них. WireGuard, AmneziaWG, VLESS, VMess, Trojan, Hysteria 2 и Tor. Ссылки, файлы `.conf` и подписки программа разбирает сама.

</td>
</tr>
<tr>
<td valign="top">

### <img src="docs/media/tile-extensions.svg" width="32" align="top" alt=""> Расширения

uBlock Origin, Bitwarden, Dark Reader и другие расширения с открытым кодом добавляются в один клик. Остальные берутся из Chrome Web Store, addons.mozilla.org, файла или папки. Назначаются профилям по одному или наборами и обновляются автоматически.

</td>
<td valign="top">

### <img src="docs/media/tile-password.svg" width="32" align="top" alt=""> Пароль на профиль

Пока профиль закрыт, его cookies, история и настройки зашифрованы. `Ctrl+Shift+L` блокирует все такие профили.

</td>
</tr>
<tr>
<td valign="top">

### <img src="docs/media/tile-agents.svg" width="32" align="top" alt=""> Агенты

Claude, Cursor, Codex и другие программы управляют профилями через локальный MCP-сервер. Права у каждого агента свои, действия записываются в журнал.

</td>
<td valign="top">

### <img src="docs/media/tile-transfer.svg" width="32" align="top" alt=""> Перенос

Профили переезжают на другой компьютер одним файлом под паролем, вместе с входами на сайты. Можно передать профиль без прокси, без cookies или без заметок. Cookies можно загрузить и сохранить в JSON или `cookies.txt`.

</td>
</tr>
</table>

## Если прокси перестал отвечать

У каждого прокси свой сетевой процесс, у каждого профиля свой вход в него, и другого выхода в интернет у браузера нет. Если прокси перестал отвечать, страницы просто не грузятся, а поверх окон появляется вопрос, что делать дальше.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/broken.ru-dark.webp">
  <img alt="Окно с вопросом: прокси не работает, интернет в профилях отключён" src="docs/media/broken.ru-light.webp" width="560">
</picture>

```mermaid
flowchart LR
  A[Профиль 1] --> N1[Сетевой процесс 1] --> P1[Прокси, Берлин] --> S((Сайты))
  B[Профиль 2] --> N2[Сетевой процесс 2] --> P2[WireGuard, Варшава] --> S
  C[Профиль 3] --> N3[Сетевой процесс 3] -. прокси не отвечает .-x S
```

Отдельный случай: локальный клиент вроде Happ, v2ray или Clash отключился и пропускает трафик напрямую. Начиная с 0.3.0 программа всегда держит через такой клиент одно соединение: клиент выключили, оно оборвалось, и новые соединения профиля ждут, пока адрес не проверят. Кроме того, внешний адрес сверяется каждые 5 секунд. Правила самого клиента вроде «российские сайты напрямую» HiddenPool отменить не может: такие сайты увидят настоящий адрес. Подробности в [руководстве](docs/guide.ru.md#если-прокси-перестал-работать).

## Отпечаток

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/fingerprint.ru-dark.webp">
  <img alt="Окно отпечатка: устройство, модель, видеокарта, экран, язык" src="docs/media/fingerprint.ru-light.webp" width="100%">
</picture>

HiddenPool работает с двумя браузерами. [AliasMode](https://github.com/aliasmode/aliasmode-chromium) собран из Chromium, [Camoucat](https://github.com/daijro/camoufox) из Firefox. Отпечаток они меняют внутри движка, а не скриптом на странице. Программа скачивает их с GitHub авторов и сверяет контрольные суммы.

Что говорят о браузерах открытые проверки:

| Чекер | AliasMode 159 | Camoucat 159 |
|---|---|---|
| CreepJS | headless 0 %, stealth 0 % | headless 0 %, stealth 0 % |
| BrowserScan | 100 %, бот не обнаружен | 100 %, бот не обнаружен |
| IPHey | Trustworthy | Trustworthy |
| Pixelscan | маскировка не найдена | маскировка не найдена |
| BrowserLeaks, WebRTC и DNS | только адрес выхода | только адрес выхода |

Узнает ли проверка прокси по адресу, зависит от прокси, а не от браузера.

## Установка

### Windows

Windows 10 22H2 или новее, 64-разрядная. Права администратора не нужны.

1. Скачайте [установщик](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-setup.exe) или [портативный архив](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-portable.zip).
2. У программы пока нет сертификата подписи кода, поэтому SmartScreen покажет предупреждение. Нажмите «Подробнее», затем «Выполнить в любом случае».

Если включён Smart App Control, запустить программу не получится: исключений он не поддерживает.

### Если антивирус пишет, что это троян

Если файл скачан с нашей [страницы выпусков](https://github.com/ayato-dev/hiddenpool/releases), это ложное срабатывание. У HiddenPool нет сертификата подписи кода, его пока мало скачивали, и он запускает браузеры и прокси. Такое сочетание антивирусы считают подозрительным, даже когда ничего вредного не нашли.

Начиная с 0.2.2 выпуск выходит, только если Microsoft Defender со свежими базами ничего не нашёл в файлах для Windows.

Верить на слово не нужно. Прежде чем разрешать файл, проверьте, откуда он:

- Всё, что делает HiddenPool, лежит в этом репозитории, и выпуски из него собирает GitHub. Браузеры, Xray и Tor программа скачивает у их авторов и сверяет хеш. Начиная с 0.2.2 GitHub подтверждает, что файл собран здесь (нужна программа [gh](https://cli.github.com)):

  ```powershell
  gh attestation verify .\HiddenPool-0.3.0-windows-x64-setup.exe --repo ayato-dev/hiddenpool
  ```

- Сравните хеш, как описано в разделе [«Как проверить, что файл не подменили»](#macos).
- Или [соберите программу сами](#сборка-из-исходников).

Если файл настоящий, верните его: «Безопасность Windows» → «Защита от вирусов и угроз» → «Журнал защиты» → «Действия» → «Восстановить». И [напишите нам](https://github.com/ayato-dev/hiddenpool/issues) название угрозы и имя файла с этой страницы: мы сообщим об ошибке разработчику антивируса.

Слово Trojan в списке подключений — это название VPN-протокола, к вирусам оно не относится.

### macOS

Mac с процессором Apple (M1 и новее), macOS 13 или новее.

1. Скачайте [`.dmg`](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-macos-arm64.dmg), откройте его и перетащите HiddenPool в «Программы».
2. Программа не заверена в Apple, и первый запуск macOS заблокирует. Нажмите «Готово», откройте «Системные настройки» → «Конфиденциальность и безопасность» и внизу нажмите «Всё равно открыть». Это нужно сделать один раз.

<details>
<summary><b>Как проверить, что файл не подменили</b></summary>

<br>

Сравните хеш файла со строкой в [`SHA256SUMS.txt`](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/SHA256SUMS.txt):

```powershell
Get-FileHash .\HiddenPool-0.3.0-windows-x64-setup.exe
```

```sh
shasum -a 256 ~/Downloads/HiddenPool-0.3.0-macos-arm64.dmg
```

Сам `SHA256SUMS.txt` подписан ключом [minisign](https://jedisct1.github.io/minisign/). Положите рядом [`SHA256SUMS.txt.minisig`](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/SHA256SUMS.txt.minisig) и выполните:

```sh
minisign -V -P RWQuJ9w7oPwNTZjlAvXqL5IXtH37Ik7WTrMoaRUd3HVdGl86CkAm1n92 -m SHA256SUMS.txt
```

Обновления программа проверяет тем же ключом и без верной подписи не ставит.

</details>

## Первый профиль

1. **Прокси.** Нажмите «Добавить прокси» и вставьте строку целиком, например `socks5://login:password@198.51.100.5:1080`. Поля заполнятся сами.
2. **Профили.** Нажмите «Новый профиль», выберите браузер, устройство и прокси. Язык и часовой пояс подставятся по стране прокси.
3. HiddenPool предложит скачать браузер, если его ещё нет: Chrome весит около 200 МБ, Firefox 1,3 ГБ.
4. Нажмите «Открыть» в строке профиля.

Дальше поможет [руководство](docs/guide.ru.md): там про отпечатки, пароли, перенос, cookies и удаление программы.

## Агенты

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/agent.ru-dark.webp">
  <img alt="Claude Code просит разрешения выполнить скрипт на странице" src="docs/media/agent.ru-light.webp" width="100%">
</picture>

HiddenPool сам прописывает себя в настройки Claude Code, Claude Desktop, Cursor, ChatGPT Codex, Antigravity, OpenCode, Hermes и OpenClaw. Любой другой клиент MCP подключается вручную: программа покажет адрес и ключ.

После этого агенту можно писать обычным текстом:

> Открой профиль «Магазин Берлин», посмотри новые заказы и составь таблицу.

По умолчанию агент сам открывает профили и работает на страницах, а перед удалением, выполнением скрипта, выгрузкой cookies и сменой прокси спрашивает вас. Правила меняются отдельно для каждого агента. Пароли профилей и прокси он не видит при любых настройках.

## Командная строка

```powershell
hiddenpool-console cli --list
hiddenpool-console cli profile_list
hiddenpool-console cli profile_launch --json '{"profile_ids":["…"]}'
```

На Mac те же команды понимает сама программа: `/Applications/HiddenPool.app/Contents/MacOS/hiddenpool cli profile_list`.

## Приватность

В HiddenPool нет телеметрии и учётных записей. Сама программа выходит в интернет только сюда:

- GitHub: обновления, браузеры, Xray, готовые расширения, а на Windows и WinFsp; сайт Tor Project: Tor;
- DB-IP: база стран и городов;
- Chrome Web Store и Firefox Add-ons: расширения, которые вы добавляете, и дважды в день их новые версии;
- серверы подписок, которые вы добавляете;
- открытые сервисы, которые сообщают IP-адрес, и STUN-серверы Google, Cloudflare, Twilio и Nextcloud: при проверке прокси и пока профиль открыт, чтобы сразу заметить смену адреса. Те из них, что видят ваш настоящий адрес, о прокси не спрашиваются никогда;
- DNS-серверы Cloudflare, Google или Quad9: если в вашей сети своих нет, а Cloudflare ещё и за ключом ECH, если он нужен серверу VPN из файла, а в файле его нет. Если прокси профиля стоит на этом компьютере или в домашней сети, у них спрашивается каждый сайт, который профиль открывает, через этот же прокси.

Проверку новых версий HiddenPool можно отключить в настройках.

## Ограничения

- Версий для Linux и для Mac с процессором Intel нет.
- iPhone это Chrome, который представляется как Safari. Строгая проверка увидит разницу, для важных аккаунтов берите другое устройство.
- Шрифты рисует ваша система, поэтому строгая проверка может заметить чужую ОС. Незаметнее всего профиль с той же системой, что у вас.
- Облачной синхронизации и командной работы нет. Профили переносятся файлом.
- Забытый пароль профиля восстановить нельзя.

## Сборка из исходников

Нужную версию Rust поставит `rustup` по файлу `rust-toolchain.toml`. На Windows понадобятся C++ Build Tools из Visual Studio и Windows SDK, на Mac достаточно `xcode-select --install`.

```sh
git clone https://github.com/ayato-dev/hiddenpool
cd hiddenpool
cargo run -p hp-app
```

Интерфейс написан на [GPUI](https://www.gpui.rs), без Electron и веб-страниц внутри. Как устроен код и как отправить правку, написано в [CONTRIBUTING.md](CONTRIBUTING.md), архитектура описана в [спецификации](docs/specs/2026-12-13-hiddenpool-design.md).

Об уязвимостях сообщайте закрыто, как описано в [SECURITY.md](SECURITY.md).

## Лицензия

[MIT](LICENSE-MIT) или [Apache 2.0](LICENSE-APACHE), на ваш выбор. Браузеры распространяются под своими лицензиями: AliasMode под GPL-3.0, Camoucat под MPL-2.0. Остальные компоненты перечислены в [NOTICE](NOTICE).

На Windows [одноразовые профили](docs/guide.ru.md#одноразовые-профили) хранит в памяти необязательный драйвер: WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos, https://github.com/winfsp/winfsp. Его лицензия разрешает это свободным программам. Для закрытой программы на основе HiddenPool нужна отдельная лицензия WinFsp.

Правила сайтов и законы своей страны каждый соблюдает сам.
