# Сборка лаунчера под Linux и macOS

Лаунчер — это Tauri v2 (Rust + системный WebView: WebView2 на Windows, WebKitGTK на
Linux, WKWebView на macOS). Исходники уже кроссплатформенные, но **готовых
Linux/macOS бинарников в `dist/` нет**: собрать их с Windows-машины нельзя
(Tauri для Linux требует GTK3/WebKitGTK-заголовки и Linux-линкер, для macOS —
Xcode SDK; на этой машине нет ни WSL-дистрибутива, ни macOS).

## Что уже сделано для кроссплатформенности

- `mojang.rs` — правила `os.name`/`os.arch` (windows / linux / osx, x86_64 / arm64)
  и выбор нативных библиотек под текущую ОС (`.dll` / `.so` / `.dylib`).
- `pipeline.rs` — распаковка нативов любого расширения (`.dll` / `.so` / `.dylib`).
- `launch.rs` — `jcef-natives-windows-amd64.jar` / `jcef-natives-linux-amd64.jar` /
  `jcef-natives-macosx-amd64.jar` / `jcef-natives-macosx-arm64.jar` по ОС и
  архитектуре; `-XstartOnFirstThread` на macOS; проверка наличия натив LWJGL.
- `java.rs` — поиск JDK: Windows (`Program Files`), Linux (`/usr/lib/jvm`, PATH,
  `JAVA_HOME`), macOS (`/Library/Java/JavaVirtualMachines`, Homebrew).
- `config.rs` — каталог данных: `%APPDATA%\kmstr-launcher`,
  `~/.local/share/kmstr-launcher` (Linux), `~/Library/Application Support/kmstr-launcher`
  (macOS); поиск `assets` и `kmstr-client` в домашних каталогах Linux/macOS.
- `main.rs` — «открыть папку игры» через `explorer.exe` / `xdg-open` / `open`.

## Сборка на Linux

```bash
sudo apt install build-essential libssl-dev libwebkit2gtk-4.1-dev libgtk-3-dev \
     librsvg2-dev libayatana-appindicator3-dev patchelf
curl https://sh.rustup.rs -sSf | sh
cd kmstr-launcher
./scripts/build-linux.sh        # -> dist/linux/kmstr-launcher
```

## Сборка на macOS

```bash
xcode-select --install
curl https://sh.rustup.rs -sSf | sh
cd kmstr-launcher
./scripts/build-macos.sh        # -> dist/macos/kmstr-launcher
```

## CI (GitHub Actions)

`.github/workflows/build-launcher.yml` собирает лаунчер на `windows-latest`,
`ubuntu-22.04` и `macos-latest` и выкладывает три артефакта:
`kmstr-launcher-windows`, `kmstr-launcher-linux`, `kmstr-launcher-macos`.
Достаточно запушить `kmstr-launcher/` в репозиторий на GitHub и запустить workflow
(или `workflow_dispatch`).

## Что нужно положить рядом с лаунчером на Linux/macOS

- `kmstr-client/` с `libs/cef/` (включая `jcef-natives-linux-amd64.jar` или
  `jcef-natives-macosx-*.jar`), `libs/authlib-injector.jar` и `work/kmstr-official.jar`
  — лаунчер подхватывает их из `KMSTR_CLIENT_DIR` / `~/kmstr-client` / поля
  «папка клиента» в настройках; либо использует встроенный `vendor/kmstr-payload.jar`.
- JDK 17+ (`JAVA_HOME` или PATH) и папку `assets` Minecraft 1.20.1 (или дать
  лаунчеру скачать её).
- `src-tauri/vendor/` (`kmstr-patcher.jar`, `kmstr-payload.jar`, `webview2-com-sys`)
  уже лежит в проекте и нужен для сборки.
