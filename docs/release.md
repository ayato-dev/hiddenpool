# Выпуск новой версии

Программа находит новую версию сама, только если у неё есть имя репозитория и открытый ключ. Пока их
нет, проверка обновлений выключена, и страница «О программе» про неё молчит.

## Один раз

1. Впишите имя репозитория вместо `OWNER/hiddenpool` в двух местах:
   [app_id.rs](../crates/hp-domain/src/app_id.rs) (`GITHUB_REPO`) и [Cargo.toml](../Cargo.toml)
   (`repository`). Тест следит, чтобы они совпадали.
2. Сделайте ключ [minisign](https://jedisct1.github.io/minisign/) на своём компьютере, с паролем:

   ```powershell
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
3. Проверьте на настоящих браузерах. Как запускать, написано в начале
   [real_browsers.rs](../crates/hp-core/tests/real_browsers.rs).
4. Поставьте метку `v0.2.0` и отправьте её на GitHub. Сборка сама прогонит тесты, соберёт программу,
   упакует, поставит, обновит и удалит её на чистой машине и остановится перед подписью.
5. Одобрите шаг `publish`. Появится черновик выпуска с подписанным списком версий.
6. Скачайте установщик из черновика, поставьте его у себя и посмотрите. Затем опубликуйте черновик:
   с этого момента программа у людей увидит новую версию в течение суток.

## Собрать у себя

```powershell
cargo build --release -p hp-app --bins
cargo about generate --workspace --fail -o target/licenses.txt about.hbs
pwsh installer/package.ps1 -Build target/release -Out dist -Repo owner/hiddenpool -Licenses target/licenses.txt
```

Нужны [NSIS](https://nsis.sourceforge.io) и `cargo install cargo-about --features cli`.

## Сменить ключ

Добавьте новый открытый ключ в `UPDATE_KEYS` вторым и выпустите версию, подписанную старым. Следующие
версии подписывайте новым. Старый ключ уберите из списка, когда почти все обновятся.
