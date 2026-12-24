# kamasutra launcher

Лаунчер для клиента **kamasutra** (Minecraft 1.20.1) на Rust + Tauri v2.
Сам скачивает ванильный клиент Mojang, сразу после загрузки патчит его
встроенным патчером и докачивает библиотеки, нативы и ассеты, после чего
запускает клиент.

## Что делает

Один проход конвейера (в фоне, с прогрессом в окне):

1. **Java runtime** — ищет JDK 17+ (указанный путь → `JAVA_HOME` → PATH →
   Adoptium/Temurin в `Program Files`).
2. **Version manifest** — `launchermeta.mojang.com` → версия `1.20.1`
   (при отсутствии сети берётся сохранённый `version.json`).
3. **Client jar** — скачивает `client.jar` и сверяет SHA-1.
4. **Autopatch** — как только jar оказался на диске, запускает встроенный
   патчер (`KmstrPatcher`, ASM + tiny-remapper): 18 хуков за один проход по
   zip, результат — `client.kmstr.jar` + `patch.stamp.json`. При повторном
   запуске патч не повторяется, если совпадают SHA-1 ванильного jar и
   payload и в патче есть `net/kmstr/KmstrHook.class`.
5. **Libraries** — 43 jar-файла из манифеста, каждый сверяется по SHA-1.
6. **Natives** — нативные jar (LWJGL/GLFW/OpenAL), DLL извлекаются в
   `<data>/natives`.
7. **Assets** — `indexes/5.json` + objects; уже имеющиеся файлы
   проверяются по размеру, недостающие качаются в 6 потоков с проверкой
   SHA-1.

После этого **Play** запускает `net.minecraft.client.main.Main` с classpath:
6 CEF-jar из `<clientDir>\libs\cef` → `client.kmstr.jar` → библиотеки
манифеста. JVM-флаги и аргументы повторяют `run.bat` клиента; stdout/stderr
игры пишется в `<gameDir>\logs\launcher-game.log`. Если в
`<gameDir>\kmstr\accounts.txt` уже есть аккаунты, клиент при старте берёт
активный аккаунт оттуда — лаунчер показывает в «Playing as …» именно его,
иначе ник из настроек. Пока игра запущена, кнопка показывает «Playing»;
после выхода возвращается «Play» и показывает код выхода, если он
ненулевой. Изменения настроек во время запущенной игры сохраняются и
применяются при следующем запуске (конвейер не перезапускается).

Патченый jar переиспользуется, только если совпадают SHA-1 ванильного jar,
payload **и** самого патчера (`patcher_sha1` в `patch.stamp.json`), так что
обновление правил патчера или payload автоматически вызывает перепатчивание.

## Данные

Каталог данных: `%APPDATA%\kmstr-launcher` (переопределяется переменной
`KMSTR_DATA_DIR`).

```
config.json
versions\1.20.1\version.json
versions\1.20.1\client.jar
versions\1.20.1\client.kmstr.jar
versions\1.20.1\patch.stamp.json
libraries\...
natives\*.dll
tools\kmstr-patcher.jar, kmstr-payload.jar
```

Настройки (`config.json`): `username`, `xmsMb`, `xmxMb`, `width`, `height`,
`javaPath`, `gameDir`, `assetsDir`, `clientDir`.

Пустое поле = автоопределение:

- `javaPath` — автопоиск JDK 17+;
- `clientDir` — `KMSTR_CLIENT_DIR` или `%USERPROFILE%\kmstr-client`
  (нужна папка `libs\cef` с CEF-jar);
- `assetsDir` — существующий каталог с `indexes\5.json` (например,
  `ElyPrismLauncher\assets` или `.minecraft\assets`), иначе
  `<data>\assets`;
- `gameDir` — `<data>\game`.

При первом запуске настройки импортируются из
`%USERPROFILE%\kmstr-client\launch\run.cfg`, если он есть.

## Сборка

Нужны:

- Rust (stable, `x86_64-pc-windows-gnu`) и MinGW-w64 (`gcc`, `windres`) в
  PATH;
- JDK 17 — только для пересборки встроенного патчера, не для самой сборки.

```
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

Результат — `dist\kamasutra.exe` (~5.6 МБ, всё встроено, интернет нужен
только для загрузки файлов игры) и `dist\WebView2Loader.dll` рядом с ним
(его exe подгружает при создании окна; копировать нужно оба файла).
Отладочная сборка: `scripts\build.ps1 -Debug`.

Пересобрать встроенные jar (после правок `tools\java\KmstrPatcher.java`
или клиентского payload):

```
powershell -ExecutionPolicy Bypass -File scripts\build-vendor.ps1            # патчер + payload
powershell -ExecutionPolicy Bypass -File scripts\build-vendor.ps1 -SkipPayload  # только патчер
```

Payload берётся из `work\kmstr-official.jar` в `KMSTR_CLIENT_DIR`
(по умолчанию `%USERPROFILE%\kmstr-client`); JDK ищется в
`C:\Program Files\Eclipse Adoptium`, `Java`, `Microsoft`, `Zulu`, `BellSoft`
или задаётся через `KMSTR_JDK`. Jar-ы вшиваются в exe через `include_bytes!`,
поэтому после обновления vendor-файлов обязательно пересоберите exe:

```
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Vendor
```

## Структура

```
src-tauri\src\main.rs      команды Tauri: get_state, save_config, start_prepare, play, open_game_folder, окно
src-tauri\src\config.rs    конфиг, пути, импорт run.cfg, автоопределение каталогов
src-tauri\src\state.rs     общее состояние, Snapshot, события "state"
src-tauri\src\pipeline.rs  конвейер загрузки и проверки
src-tauri\src\mojang.rs    манифест, version.json, библиотеки, ассеты
src-tauri\src\net.rs       HTTP-агент (native-tls/schannel), скачивание, SHA-1
src-tauri\src\patch.rs     запуск встроенного патчера, stamp
src-tauri\src\java.rs      поиск и проверка Java
src-tauri\src\launch.rs    сборка classpath/JVM-флагов/аргументов, запуск игры
src-tauri\vendor\          kmstr-patcher.jar, kmstr-payload.jar (include_bytes!)
tools\java\KmstrPatcher.java  исходник патчера (18 правил инъекции)
ui\                        интерфейс: index.html, app.css, app.js, шрифты, фон, лого
scripts\                   build.ps1, build-vendor.ps1, make-icons.ps1 и вспомогательные (serve.js, shot.ps1, cdp.js)
```

## Интерфейс и превью

Окно без системной рамки (1120×700, минимум 980×640), перетаскивание — за
верхнюю область, кнопки свернуть/развернуть/закрыть — в правом верхнем углу.
Стиль повторяет клиент: графитовый фон, размытая волна Канагавы, панели
`rgba(19,20,23,.88)` со скруглением 16, акцент `#ececec`, шрифт DM Sans.

Открытый в обычном браузере `ui\index.html` работает без бэкенда на
мок-данных: `?mock=ready|downloading|patching|assets|error|running`,
`&view=settings`, `&modal=log` (см. `scripts\serve.js` и `scripts\shot.ps1`).
Для отладки настоящего окна: запустить exe с переменной
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9401` и
использовать `scripts\cdp.js`.

## Если что-то не так

- **«No Java 17+ runtime found»** — установите JDK 17 (Temurin) или
  укажите папку/`java.exe` в Settings → Java runtime.
- **«…CEF jar not found»** — в `clientDir\libs\cef` нет одного из 6 jar
  (`jcef-api.jar`, `jcefmaven-132.jar`, `commons-compress-1.27.1.jar`,
  `commons-io-2.18.0.jar`, `gson-2.11.0.jar`, `jcef-natives-windows-amd64.jar`).
- **Ошибка скачивания** — нажмите «Retry setup»; уже скачанное и
  проверенное повторно не качается. Подробности — «View log».
