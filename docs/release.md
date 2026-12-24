# Выпуск новой версии

Программа находит новую версию сама, только если у неё есть открытый ключ. Пока его нет, проверка
обновлений выключена, страница «О программе» про неё молчит, а выпуск собирается без списка версий.

## Один раз

Это нужно, чтобы программа обновлялась сама.

1. Имя репозитория стоит в двух местах: [app_id.rs](../crates/hp-domain/src/app_id.rs)
   (`GITHUB_REPO`) и [Cargo.toml](../Cargo.toml) (`repository`). Тест следит, чтобы они совпадали.
2. Сделайте ключ [minisign](https://jedisct1.github.io/minisign/) на своём компьютере, с паролем:

   ```sh
   minisign -G -p hiddenpool.pub -s hiddenpool.key
   ```

3. Вторую строку `hiddenpool.pub` впишите в `UPDATE_KEYS` в том же `app_id.rs`.
4. Файл `hiddenpool.key` и пароль сохраните в двух местах вне компьютера. Потеряете их, и те, у кого
   программа уже стоит, новых версий больше не получат.
5. В настройках репозитория создайте окружение `release`, включите в нём обязательное одобрение и
   добавьте два секрета: `MINISIGN_KEY` (весь текст `hiddenpool.key`) и `MINISIGN_PASSWORD`.

## Каждый раз

1. Поднимите `version` в `Cargo.toml` и опишите изменения в [CHANGELOG.md](../CHANGELOG.md) под
   заголовком `## 0.2.0 - 2027-01-15`.
2. Обновите список браузеров в `index/engine-index.json`, если вышли новые: он приходит людям вместе
   с программой.
3. Проверьте на настоящих браузерах: на GitHub, «Actions», «browsers», «Run workflow». Там они
   ставятся самой программой и проверяются на обеих системах без окон. Как проверить у себя, написано
   в начале [real_browsers.rs](../crates/hp-core/tests/real_browsers.rs).
4. Поставьте метку `v0.2.0` и отправьте её на GitHub. Сборка сама прогонит тесты, соберёт программу
   для Windows и для Mac, упакует, поставит, запустит и удалит её на чистых машинах и остановится перед
   подписью.
5. Одобрите шаг `publish`. Появится черновик выпуска с одним подписанным списком версий на обе системы.
6. Скачайте из черновика установщик и `.dmg`, поставьте их у себя и посмотрите. Затем опубликуйте
   черновик: с этого момента программа у людей увидит новую версию в течение суток.

## Собрать у себя

На Windows:

```powershell
cargo build --release -p hp-app --bins
cargo about generate --workspace --fail -o target/licenses.txt about.hbs
pwsh installer/package.ps1 -Build target/release -Out dist -Repo owner/hiddenpool -Licenses target/licenses.txt
```

На Mac:

```sh
cargo build --release -p hp-app --bin hiddenpool
cargo about generate --workspace --fail -o target/licenses.txt about.hbs
installer/package.sh --build target/release --out dist --repo owner/hiddenpool --licenses target/licenses.txt
installer/test.sh dist/HiddenPool-0.1.0-macos-arm64.dmg
```

Везде нужен `cargo install cargo-about --features cli`, на Windows ещё
[NSIS](https://nsis.sourceforge.io). Для Mac получаются два файла: `.dmg` для людей и `.zip`, который
берёт программа, когда обновляется сама.

## Подпись для Mac

`HiddenPool.app` подписан без имени (`codesign --sign -`): без любой подписи Mac с процессором Apple
программу не запускает вовсе. Такая подпись никого не называет, поэтому при первом открытии macOS
предупреждает, и человеку приходится нажать «Всё равно открыть» в настройках. Чтобы предупреждения не
было, нужна платная учётная запись разработчика Apple: сертификат Developer ID и заверение у Apple
(`notarytool`). Скрипт этого пока не умеет.

Подпись без имени у каждой версии новая, поэтому после обновления macOS может ещё раз спросить про камеру
и микрофон.

## Сменить ключ

Добавьте новый открытый ключ в `UPDATE_KEYS` вторым и выпустите версию, подписанную старым. Следующие
версии подписывайте новым. Старый ключ уберите из списка, когда почти все обновятся.
