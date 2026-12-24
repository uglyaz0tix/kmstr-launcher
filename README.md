<p align="center"><img src="src-tauri/icons/icon.png" width="88" alt="kamasutra"></p>

<h1 align="center">kamasutra launcher</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Minecraft-1.20.1-0b0c0e?style=flat-square&logo=minecraft&logoColor=white" alt="Minecraft 1.20.1">
  <img src="https://img.shields.io/badge/Rust%20%2B%20Tauri-v2-0b0c0e?style=flat-square&logo=tauri&logoColor=white" alt="Rust + Tauri v2">
  <img src="https://img.shields.io/badge/platform-Windows-0b0c0e?style=flat-square&logo=windows&logoColor=white" alt="Windows">
  <img src="https://img.shields.io/badge/patch-45%20hooks-0b0c0e?style=flat-square" alt="45 hooks">
</p>

<p align="center">
  <a href="https://github.com/uglyaz0tix/kmstr-launcher/actions/workflows/build.yml"><img src="https://github.com/uglyaz0tix/kmstr-launcher/actions/workflows/build.yml/badge.svg" alt="build-launcher"></a>
</p>

This is the Windows launcher for the **kamasutra** Minecraft 1.20.1 client. It's a Rust + Tauri v2 app, so it uses the WebView2 runtime that's already on Windows instead of shipping a browser. The job is simple: fetch vanilla 1.20.1 from Mojang, patch it with our own ASM patcher, and start the game.

## What it does

On startup the setup pipeline runs through these steps:

1. **Java runtime** — looks for a JDK 17+ in this order: `javaPath` from settings, `JAVA_HOME`, usual vendor folders (Adoptium, Microsoft, Zulu, Corretto, BellSoft...), then `PATH`.
2. **Version manifest** — pulls `1.20.1` from `launchermeta.mojang.com` (or reuses the cached `version.json` when offline).
3. **Client jar** — downloads vanilla `client.jar` and checks its SHA-1.
4. **Autopatch** — patches `client.jar` in a single pass with `KmstrPatcher` (ASM + tiny-remapper, 45 hooks). Output is `client.kmstr.jar` plus `patch.stamp.json`. If the jar was already built from the same vanilla jar, payload and patcher, this step takes about a second.
5. **Libraries** — downloads the needed jars and verifies their SHA-1.
6. **Natives** — unpacks the LWJGL/GLFW/OpenAL DLLs into `<data>/natives`.
7. **Assets** — grabs the asset index (`5.json`) and only the objects it references, SHA-1 checked.

**Play** then starts `net.minecraft.client.main.Main` with the CEF jars from `<clientDir>\libs\cef`, the patched jar and the Minecraft libraries. JVM flags match `run.bat`; stdout/stderr go to `<gameDir>\logs\launcher-game.log` so a crash before log4j wakes up still leaves a trace.

The patcher and payload are baked into the exe (`include_bytes!`), so a fresh machine only needs Java 17+ and the CEF jars in the client folder (the ely.by patch downloads itself).

## Accounts

- **Offline** — added right in the client menu (Add account → nickname). The launcher just follows whichever account is active in `accounts.txt`.
- **ely.by** — the client logs in with email/nickname + password (and the 2FA code if the account has 2FA enabled) against `authserver.ely.by` and saves the access token. Before launching, the launcher passes the real UUID and token to the game and adds `-javaagent:<clientDir>\libs\authlib-injector.jar=ely.by`. That's what makes ely.by skins and online servers work. The **authlib-injector** jar (the "Ely.by patch") is downloaded automatically: during setup when an ely.by account is active, again before Play if it's missing, and on demand via **Settings → Download Ely.by patch** (it always grabs the newest release from `yushijinhun/authlib-injector`, with a pinned v1.2.8 fallback).

## Build

Needs Rust (stable) and MinGW-w64 (`gcc`, `windres`) on `PATH`, plus JDK 17 — only for compiling `KmstrPatcher`, the launcher itself runs on the system WebView2.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

The binary ends up at `dist\kamasutra.exe` (WebView2Loader.dll is embedded into the exe, so it's a single file). `scripts\build.ps1 -Debug` makes a debug build.

**Vendor jars** (embedded patcher + payload):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-vendor.ps1              # patcher + payload
powershell -ExecutionPolicy Bypass -File scripts\build-vendor.ps1 -SkipPayload # patcher only
```

`build-vendor.ps1` compiles `tools\java\KmstrPatcher.java` and takes the payload from `work\kmstr-official.jar` in `KMSTR_CLIENT_DIR` (default `%USERPROFILE%\kmstr-client`). It also picks up JDK 17 from `KMSTR_JDK` or the Adoptium install. `scripts\build.ps1 -Vendor` rebuilds the vendor jars and then the exe, since they're baked in with `include_bytes!`.

**CI** — `.github/workflows/build.yml` builds the exe on `windows-latest` and uploads it as an asset of the `launcher-windows` prerelease. Workflow artifacts aren't used because the account ran out of artifact quota; releases don't count against it.

## Data layout

`%APPDATA%\kmstr-launcher` (`KMSTR_DATA_DIR` overrides it):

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

`config.json` keys: `username`, `xmsMb`, `xmxMb`, `width`, `height`, `javaPath`, `gameDir`, `assetsDir`, `clientDir`. Empty values mean "auto":

- `javaPath` — autodetect;
- `clientDir` — `KMSTR_CLIENT_DIR` or `%USERPROFILE%\kmstr-client`; its `libs\cef` supplies the CEF jars and `libs\authlib-injector.jar` is the ely.by patch (auto-downloaded when needed);
- `assetsDir` — first folder with `indexes\5.json` (Prism/ElyPrism `assets` or `.minecraft\assets`), otherwise `<data>\assets`;
- `gameDir` — `<data>\game`.

On first run the launcher also tries to import the old `run.cfg` from `%USERPROFILE%\kmstr-client\launch\run.cfg`.

## Where things live

```
src-tauri/src/main.rs      Tauri commands: get_state, save_config, start_prepare, play, download_ely_patch, open_game_folder, window_*
src-tauri/src/config.rs    Config, paths, data dir, legacy run.cfg import
src-tauri/src/state.rs     shared state, Snapshot, log ring buffer, "state" events
src-tauri/src/pipeline.rs  the setup pipeline
src-tauri/src/mojang.rs    version.json, Windows rules, libraries
src-tauri/src/net.rs       HTTP (native-tls, schannel on Windows), SHA-1
src-tauri/src/patch.rs     tool selection, stamp, running KmstrPatcher
src-tauri/src/java.rs      finding and probing Java
src-tauri/src/launch.rs    classpath, JVM flags, accounts.txt, ely.by, spawning the game
src-tauri/src/authlib.rs   authlib-injector (Ely.by patch) download into <clientDir>\libs
src-tauri/vendor/          kmstr-patcher.jar, kmstr-payload.jar, patched webview2-com-sys (include_bytes!)
tools/java/KmstrPatcher.java  patcher source
ui/                        frontend: index.html, app.css, app.js (no build step)
scripts/                   build.ps1, build-vendor.ps1, make-icons.ps1, preview tooling
```

## Frontend without the app

`ui/index.html` opens in any browser. Without Tauri it falls back to a scripted mock selected by query string: `?mock=ready|downloading|patching|assets|error|running`, plus `&view=settings` and `&modal=log`. Handy with `scripts/serve.js` and `scripts/shot.ps1`. For devtools in the real window, set `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9401` and drive it with `scripts/cdp.js`.

## When something's off

- **"No Java 17+ runtime found"** — install a JDK 17 (Temurin works) or point `javaPath` in Settings → Java runtime at the `bin` folder/`java.exe`.
- **"CEF runtime jar is missing"** — `clientDir\libs\cef` should hold the CEF jars: `jcef-api.jar`, `jcefmaven-132.jar`, `commons-compress-1.27.1.jar`, `commons-io-2.18.0.jar`, `gson-2.11.0.jar` and `jcef-natives-windows-amd64.jar`.
- **Autopatch failed** — hit Retry setup; if it fails again, the log says which hook choked. View log copies the whole log ring buffer.
