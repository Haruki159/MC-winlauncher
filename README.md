# WinLauncher

Кроссплатформенный Minecraft-лаунчер в стиле Windows 11.
Rust + Tauri v2, React 18 + TypeScript + Vite + Tailwind CSS, Zustand, i18next.

## Возможности

- **Инстансы**: изолированные миры со своими версией, загрузчиком, памятью,
  JVM-аргументами, модами и настройками.
- **Версии и загрузчики**: Vanilla, Fabric, Quilt, Forge, NeoForge — установка
  клиента, библиотек, ассетов и нативов из официальных источников.
- **Java**: поиск установленной JRE/JDK, автоматическая загрузка Eclipse
  Temurin нужной версии через Adoptium API.
- **Аккаунты**: Microsoft (Device Code Flow), Ely.by (Yggdrasil +
  authlib-injector) и оффлайн-аккаунт с UUID по стандартному алгоритму
  `OfflinePlayer:<ник>`; токены хранятся в OS-keyring и не попадают в логи.
- **Запуск игры**: сборка classpath и аргументов из `version.json`, запуск
  процесса, живой лог stdout/stderr с просмотрщиком.
- **Интерфейс**: тёмная тема Windows 11, русский и английский языки,
  адаптивная вёрстка, тосты, ErrorBoundary, восстановление размера/позиции окна.

## Требования

- Node.js 20+ и npm 10+
- Rust stable (edition 2021) и Cargo
- Windows 10/11 с WebView2 (на Windows 11 уже установлен)

## Запуск

```bash
git clone https://github.com/Haruki159/MC-winlauncher.git
cd MC-winlauncher
npm install
npm run tauri:dev      # десктопное приложение (Tauri + Vite)
npm run dev            # только фронтенд в браузере: http://localhost:1420
```

Сборка и проверки:

```bash
npm run build          # tsc --noEmit + vite build
npm run tauri:build    # установщик/бандл Tauri
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml    # 139 юнит-тестов ядра (1 ignored — keyring)
```

> В обычном браузере (`npm run dev`) Tauri-команды недоступны, поэтому
> `src/lib/browserBackend.ts` подменяет их dev-реализацией на localStorage:
> демо-инстансы, фикстуры манифеста и лоадеров, имитация установки и запуска
> (фейковые логи и завершение). Десктопное приложение всегда работает с
> Rust-ядром, реальными API и настоящим процессом игры.

## Структура

```
src/
  components/
    account/           # иконка типа аккаунта
    brand/             # логотип, SVG-блок травы, пиксельный аватар
    common/            # WIP-заглушки и ErrorBoundary (защита от падений UI)
    home/              # Hero, карточки инстансов, память, диалоги редактирования и логов
    layout/            # Titlebar, Sidebar, ProgressStrip
    ui/                # Toast
    versions/          # панель создания инстанса (загрузчик, версия, имя)
  i18n/                # i18next, словари en/ru
  lib/
    api.ts             # типизированные обёртки над Tauri-командами
    events.ts          # подписка на launcher://* события
    errors.ts          # нормализация и локализация ошибок { code, message }
    browserBackend.ts  # dev-бэкенд для запуска UI в браузере
    external.ts        # открытие внешних URL и папки данных (plugin-opener / window.open)
    useDialogFocus.ts  # фокус-трап и Escape для модальных диалогов
  pages/               # Home, Modpacks, Versions, Mods, Accounts
  store/               # Zustand: workspace, аккаунты, активный инстанс, память, игра, логи, тосты
src-tauri/src/
  core/
    accounts/          # Microsoft Device Code, Ely.by, authlib-injector, SecretStore
    download.rs        # параллельная загрузка, SHA-1 проверка, атомарная запись, ретраи
    http.rs            # общий reqwest-клиент (rustls)
    events.rs          # EventSink, TauriEvents, события прогресса/игры/логов
    fs.rs              # атомарная запись байтов/JSON
    instances/         # Instance, LoaderKind, валидация, InstanceManager
    java/              # поиск JRE/JDK, Temurin через Adoptium API, runtimes/
    install.rs         # Installer: полная установка инстанса → version.json
    launch/            # args.rs (аргументы и подстановки) + Launcher (процесс, логи, статусы)
    launch_profile.rs  # LaunchProfile (version.json)
    loaders/           # LoaderProvider: Vanilla, Fabric, Quilt, Forge, NeoForge
    manifest/          # манифест Mojang, version JSON, правила, библиотеки, ассеты, natives
    paths.rs           # раскладка каталога данных
    progress.rs        # ProgressReporter поверх EventSink
    settings.rs        # SettingsStore (settings.json)
    system.rs          # sysinfo: общая/доступная память
    workspace.rs       # Workspace: CRUD + события + согласование активного инстанса
  commands/            # тонкие Tauri-команды поверх AppState
  state.rs             # AppState: пути, workspace, manifest, installer, launcher, accounts, events
  error.rs             # AppError → { code, message }
  logging.rs           # tracing: stderr + дневной файл logs/winlauncher.log.*, panic hook
```

## Данные приложения

Каталог: `app_data_dir()` Tauri (Windows: `%APPDATA%\com.winlauncher.desktop`,
macOS: `~/Library/Application Support/com.winlauncher.desktop`,
Linux: `~/.local/share/com.winlauncher.desktop`).

```
settings.json                    { defaultMemoryMb, activeInstanceId }
instances/<uuid>/instance.json   { id, name, mcVersion, loader, loaderVersion,
                                   memoryMb, jvmArgs, createdAt, lastLaunchedAt }
instances/<uuid>/version.json    LaunchProfile: mainClass, javaMajor, arguments,
                                 classpath, libraryRoots, clientJars, nativesDir, ...
instances/<uuid>/.minecraft/     mods/ saves/ config/ resourcepacks/
                                 natives/ (извлечённые нативные библиотеки)
                                 resources/ (legacy-ассеты для старых версий)
                                 logs/ (логи игры, пишет сама игра)
shared/meta/versions/            manifest_v2.json, <version>.json (кэш, SHA-1)
shared/versions/<id>/<id>.jar    клиентские jar-файлы
shared/libraries/                библиотеки (vanilla + Fabric/Quilt) и natives-jar'ы
shared/assets/indexes/           индексы ассетов
shared/assets/objects/<xx>/<sha1> объекты ассетов
shared/assets/log_configs/       конфигурация log4j
shared/loaders/<kind>/<key>/     цели установщиков Forge / NeoForge
runtimes/temurin-<major>/        управляемые Eclipse Temurin JRE (8 / 17 / 21 / ...)
accounts.json                    публичные метаданные аккаунтов (без токенов)
secrets/<uuid>.json               фолбэк-секреты, если системный keyring недоступен
authlib-injector/                 authlib-injector.jar + installed.json (Ely.by)
logs/winlauncher.log.YYYY-MM-DD   дневные логи лаунчера (tracing, ротация по дням)
```

Рядом с настройками Tauri (Windows — тот же каталог данных, Linux —
`~/.config/com.winlauncher.desktop`) плагин window-state хранит
`.window-state.json` с размером, позицией и развёрнутостью окна.

- Запись JSON и файлов атомарная (уникальный tmp-файл + rename).
- `modsCount` и `installed` вычисляются на лету и в `instance.json` не пишутся.
- `version.json` хранит только относительные пути, каталог данных можно переносить.
- Токены хранятся в OS-keyring (Windows Credential Manager / macOS Keychain /
  Linux Secret Service); `secrets/` — запасной вариант только при недоступности
  keyring (на Unix файлы 0600). Пароли Ely.by и токены никогда не логируются.
- Логи лаунчера пишутся в stderr и в `logs/winlauncher.log.YYYY-MM-DD` (ротация
  по дням, громкость — `RUST_LOG`, по умолчанию `winlauncher_lib=debug,tauri=info,warn`).
  Паники перехватываются и попадают в лог.

## Tauri-команды

| Команда | Назначение |
| --- | --- |
| `get_workspace` | `{ instances, settings }` одним вызовом |
| `list_instances`, `get_instance` | чтение инстансов |
| `create_instance`, `update_instance`, `delete_instance` | CRUD |
| `set_active_instance` | переключение активного (`null` — сбросить) |
| `get_settings`, `update_settings` | глобальные настройки |
| `get_system_info` | общая/доступная память хоста |
| `get_version_manifest` | манифест версий Mojang (кэш в памяти и на диске) |
| `list_loader_versions` | версии загрузчика для версии MC (кэш 5 минут) |
| `install_instance` | полная установка инстанса → `version.json` |
| `launch_instance` | подготовка и запуск игры под активным аккаунтом; возвращает `{ instanceId, pid }` сразу после спавна процесса |
| `list_accounts` | `{ accounts, activeAccountId }` (публичные данные без токенов) |
| `set_active_account` | выбор активного аккаунта (`null` — сбросить) |
| `remove_account` | удаление аккаунта и его секретов |
| `refresh_account` | обновление токена Microsoft / Ely.by |
| `add_offline_account` | локальный оффлайн-аккаунт с UUID от `OfflinePlayer:<ник>` |
| `elyby_login` | вход Ely.by по логину/паролю через Yggdrasil |
| `microsoft_start_login` | старт Device Code Flow → `{ userCode, verificationUri, expiresIn, interval }` |
| `microsoft_complete_login` | ожидание входа и полная цепочка Xbox Live → XSTS → Minecraft |
| `microsoft_cancel_login` | отмена ожидания входа (best effort) |
| `app_info` | сведения о сборке и каталоге данных |

События (`launcher://…`): `instances-changed`, `settings-changed`, `progress`,
`game-status` (`launching` / `running` / `exited` / `crashed`, pid, код выхода,
длительность), `game-log` (строка stdout/stderr, поток, метка времени),
`accounts-changed` (после любого изменения списка/активного аккаунта).

## Движок версий и загрузчиков (фаза 3)

- **Манифест Mojang** (`core/manifest`): кэш в памяти на 10 минут + диск для
  офлайн-фолбэка; version JSON проверяется по SHA-1 и переиспользуется из кэша.
- **Правила**: `os.name`, `os.version` (regex), `os.arch` (алиасы как у JVM:
  `amd64`/`x86_64`, `aarch64`/`arm64`, `x86`), `features`.
- **Библиотеки**: обычные артефакты, legacy-natives (`natives` + `classifiers`
  с `${arch}`), современные per-platform natives (`…:natives-windows-arm64`:
  отбор по классификатору платформы; jar попадает и в `natives/`, и в classpath,
  откуда LWJGL 3 сам извлекает нужную библиотеку), Maven-библиотеки загрузчиков.
- **Загрузка**: до 8 параллельных загрузок, проверка SHA-1/размера, пропуск
  валидных файлов, 3 попытки на файл, атомарная запись.
- **Ассеты**: индекс + объекты по SHA-1; для legacy-индексов (`virtual` /
  `map_to_resources`) объекты дополнительно копируются в `.minecraft/resources`.
- **Java**: поиск JRE/JDK в `JAVA_HOME`, `PATH` и каталогах вендоров; при
  отсутствии нужной версии скачивается Eclipse Temurin JRE через Adoptium API
  в `runtimes/temurin-<major>` (SHA-256, zip/tar.gz, staging-распаковка).
- **Загрузчики** (`LoaderProvider`): Vanilla; Fabric/Quilt (список версий и
  profile JSON из meta.fabricmc.net / meta.quiltmc.org); Forge (`maven-metadata`
  + `promotions_slim.json`, официальный инсталлятор `--installClient` в
  `shared/loaders/forge/<key>`); NeoForge (`net/neoforged/{neoforge|forge}`,
  включая legacy 1.20.1 и новую нумерацию версий, официальный инсталлятор).

## Запуск игры (фаза 4)

`core/launch` собирает командную строку из `version.json`:

- **Classpath**: библиотеки ищутся по `libraryRoots` (`shared/libraries` и
  `shared/loaders/<kind>/<key>/libraries` для Forge/NeoForge), затем клиентские
  jar'ы; отсутствие любого файла — понятная ошибка до запуска процесса.
- **JVM-аргументы**: `-Xmx<memoryMb>M` из настроек инстанса, пользовательские
  `jvmArgs`, log4j-конфиг из version JSON, затем аргументы версии/лоадера с
  вычислением правил (ОС, `features`). Для legacy-версий (≤ 1.12.2, старый
  Forge), где нет `arguments.jvm`, лаунчер сам добавляет
  `-Djava.library.path=${natives_directory}` и `-cp ${classpath}`.
- **Аргументы игры**: `arguments.game` или legacy-строка `minecraftArguments`.
- **Подстановки** `${…}`: аккаунт (`auth_player_name`, `auth_uuid`,
  `auth_access_token`, `auth_session`, `auth_xuid`, `clientid`, `user_type`),
  пути (`game_directory`, `assets_root`, `game_assets`, `assets_index_name`,
  `natives_directory`, `library_directory`, `classpath`, `classpath_separator`),
  версия (`version_name`, `version_type`), лаунчер. Неизвестные плейсхолдеры
  остаются как есть и логируются предупреждением. `${library_directory}`
  указывает на корень библиотек лоадера (Forge/NeoForge), если он есть.
- **Процесс**: `java.exe` из подобранного/скачанного рантайма запускается без
  окна консоли (Windows `CREATE_NO_WINDOW`), в рабочем каталоге
  `instances/<uuid>/.minecraft`, с очисткой `_JAVA_OPTIONS`,
  `JAVA_TOOL_OPTIONS`, `JDK_JAVA_OPTIONS`.
- **Логи и статусы**: stdout/stderr читаются построчно и транслируются
  событиями `launcher://game-log`; жизненный цикл — `launcher://game-status`
  (`launching → running(pid) → exited(0) | crashed(код)` + длительность).
  Повторный запуск уже работающего инстанса отклоняется.
- **Last launched**: после успешного спавна процесса `lastLaunchedAt` пишется в
  `instance.json` и рассылается событием `instances-changed`.
- **UI**: кнопка Play в hero и карточках показывает «Запуск…» / «Запущена»,
  блокирует повторный запуск и редактирование/удаление; после выхода — тост
  «Игра завершена» или «Игра завершилась с ошибкой (код N)». Кнопка с иконкой
  терминала открывает **лог игры**: строки stdout/stderr (stderr — красным),
  авто-прокрутка, счётчик строк, бейдж «Запущено» во время работы. XML-события
  log4j из старых версий (1.8.9 и т.п.) в просмотрщике сворачиваются в читаемые
  строки `[поток/УРОВЕНЬ] сообщение`.

## Аккаунты (фаза 5)

`core/accounts` реализует два онлайн-способа входа, оффлайн-аккаунты и хранит секреты вне UI:

- **Microsoft (Device Code Flow)**: `client_id` берётся из переменной окружения
  `WINLAUNCHER_MICROSOFT_CLIENT_ID` (приложение Azure с включённым Device Code
  Flow); без неё вход сразу отвечает понятной ошибкой конфигурации. Код
  устройства показывается в UI, ожидание опрашивает токен-эндпоинт
  (`authorization_pending` / `slow_down` / `expired_token` /
  `authorization_declined` / `bad_verification_code`), затем выполняется цепочка
  Xbox Live (`XboxLive.signin offline_access`) → XSTS → Minecraft services,
  сохраняется refresh-токен, MC-токен с сроком и XUID. При запуске истёкший
  MC-токен обновляется через refresh-токен.
- **Ely.by (Yggdrasil)**: `authserver.ely.by/auth/{authenticate,refresh,validate}`
  + пакетный `POST /api/profiles/minecraft`. Учётные данные уходят только на
  authserver.ely.by. Профиль работает в игре через **authlib-injector**:
  `-javaagent:…/authlib-injector.jar=ely.by` +
  `-Dauthlibinjector.yggdrasil.prefetched=<base64>` (метаданные берутся с
  `account.ely.by/api/authlib-injector`). Jar проверяется по SHA-256 и кэшируется.
- **Оффлайн-аккаунт**: ник проверяется по ванильному правилу (3–16 символов:
  латинские буквы, цифры, `_`). UUID считается по стандартному алгоритму
  Minecraft — `UUID` v3 (MD5) от строки `OfflinePlayer:<ник>` (как
  `java.util.UUID.nameUUIDFromBytes`), поэтому профиль совпадает с одиночной
  игрой и оффлайн-серверами. Секреты не создаются; в игру передаются
  `user_type=legacy` и токен-заглушка `0`, без authlib-injector. Повторное
  добавление того же ника обновляет существующую запись, а не плодит дубли.
- **Хранение**: `accounts.json` — только публичные метаданные; токены — в
  OS-keyring с фолбэком на `secrets/<uuid>.json` (0600). `Debug` секретов
  всегда редaктирован; токены и пароли не логируются.
- **Запуск**: без активного аккаунта Play отклоняется сообщением «No account is
  selected…».

## Полировка и устойчивость (фаза 6)

- **Ошибки UI**: `ErrorBoundary` оборачивает всё приложение и отдельно каждую
  вкладку — сбой рендера показывает локализованную заглушку с кнопкой
  «Перезагрузить интерфейс», а сайдбар и заголовок остаются рабочими.
- **Уведомления**: тосты различают `info` / `success` / `error` (иконка, цвет,
  `role="alert"` для ошибок, ошибки висят дольше).
- **Доступность**: фокус-трап и возврат фокуса в модальных диалогах (Edit и
  просмотр лога), Escape закрывает, `prefers-reduced-motion` отключает анимации.
- **Логи и диагностика**: `tracing` пишет в stderr и в дневной файл
  `logs/winlauncher.log.YYYY-MM-DD`; panic hook логирует падения. В окне лога
  игры есть кнопки «Копировать лог» и «Открыть папку данных».
- **Окно**: размер, позиция и развёрнутость восстанавливаются при следующем
  запуске (`tauri-plugin-window-state`, `.window-state.json`).
- **Прогресс** установки/запуска локализуется на фронтенде по стадии, а не по
  английскому тексту из бэкенда.
- **Адаптивность**: сетки Home/Accounts перестраиваются в одну-две колонки на
  узких окнах (breakpoints `sm`/`lg`/`xl`), минимальный размер окна — 960×640;
  длинные имена, версии и UUID обрезаются или переносятся.

## Устранение неполадок

- **Где логи**: `<каталог данных>/logs/winlauncher.log.YYYY-MM-DD`. Уровень
  подробности задаётся переменной `RUST_LOG` (например,
  `RUST_LOG=winlauncher_lib=trace`).
- **Сброс состояния**: закройте лаунчер и удалите/переименуйте каталог данных
  (см. выше). Инстансы, аккаунты и кэш пересоздадутся с нуля; секреты в
  OS-keyring удаляются через вкладку «Аккаунты».
- **Microsoft-вход**: нужен `WINLAUNCHER_MICROSOFT_CLIENT_ID` (public client,
  Device Code Flow). Без переменной вход сразу возвращает ошибку `config`.
- **Ely.by**: при проблемах с профилем в игре проверьте
  `authlib-injector/` в каталоге данных — jar скачивается заново при
  несовпадении SHA-256.
- **Повреждённый `accounts.json`**: бэкенд откладывает копию в сторонку и
  стартует с пустым списком; `instances/` не затрагивается.

## Известные ограничения

- Вкладки **Modpacks** и **Mods** пока `WIP`.
- Остановить запущенную игру из лаунчера нельзя — закройте окно игры (лаунчер
  увидит выход и покажет статус/тост).
- Проверено на Windows 10/11; macOS/Linux-сборки собираются из общего кода,
  но вручную не тестировались.

## Статус фаз

| Фаза | Содержание | Статус |
| ---- | ---------- | ------ |
| 0 | Инициализация Tauri v2 + React + TS + Vite + Tailwind, структура, конфиг окна | готово |
| 1 | UI-каркас: Titlebar, Sidebar, роутинг вкладок, i18n ru/en, WIP-заглушки, Home, SVG-блок | готово |
| 2 | Rust-ядро: модели, `core/instances`, настройки, CRUD-команды, события, интеграция Home | готово |
| 3 | Манифест версий, лоадеры (Vanilla/Fabric/Quilt/Forge/NeoForge), Java, вкладка Versions | готово |
| 4 | Запуск игры: `core/launch`, аргументы, classpath, стрим логов, Play, Last launched | готово |
| 5 | Microsoft Device Code, Ely.by, оффлайн-аккаунты, keyring, вкладка Accounts | готово |
| 6 | Полировка, ошибки, адаптивность, документация | готово |

Вкладки **Modpacks** и **Mods** намеренно показывают `WIP (Work In Progress)`.

## Иконка

Иконки в `src-tauri/icons/` сгенерированы из `src-tauri/icon-source.png`:

```bash
node scripts/generate-icon.mjs
npx tauri icon src-tauri/icon-source.png
```

## Заметки

- Окно без системного заголовка: перетаскивание через `data-tauri-drag-region="deep"`,
  разворот по двойному клику и кнопки окна — штатные механизмы Tauri v2.
- Все пути в Rust-ядре определяются через Tauri path API / `dirs`.
- Токены и пароли не логируются.
