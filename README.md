<p align="center"><img src="src-tauri/icons/icon.png" width="88" alt="kamasutra"></p>

<h1 align="center">kamasutra launcher</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Minecraft-1.20.1-0b0c0e?style=flat-square&logo=minecraft&logoColor=white" alt="Minecraft 1.20.1">
  <img src="https://img.shields.io/badge/Rust%20%2B%20Tauri-v2-0b0c0e?style=flat-square&logo=tauri&logoColor=white" alt="Rust + Tauri v2">
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-0b0c0e?style=flat-square" alt="Windows, Linux, macOS">
  <img src="https://img.shields.io/badge/patch-45%20hooks-0b0c0e?style=flat-square" alt="45 hooks">
  <img src="https://img.shields.io/badge/license-private-0b0c0e?style=flat-square" alt="private">
</p>

<p align="center">
  <a href="https://github.com/uglyaz0tix/kmstr-launcher/actions/workflows/build.yml"><img src="https://github.com/uglyaz0tix/kmstr-launcher/actions/workflows/build.yml/badge.svg" alt="build-launcher"></a>
  <a href="https://github.com/uglyaz0tix/kmstr-launcher/releases"><img src="https://img.shields.io/badge/patch%20releases-GitHub-0b0c0e?style=flat-square&logo=github&logoColor=white" alt="patch releases"></a>
</p>

This is the launcher for the **kamasutra** Minecraft 1.20.1 client. It's a Rust + Tauri v2 app, so it uses the WebView that's already on the system instead of shipping a browser. The job is simple: fetch vanilla 1.20.1 from Mojang, patch it with our own ASM patcher, and keep the patch fresh from GitHub Releases.

## What it does

On startup the setup pipeline runs through these steps:

1. **Java runtime** — looks for a JDK 17+ in this order: `javaPath` from settings, `JAVA_HOME`, usual vendor folders (Adoptium, Microsoft, Zulu, Corretto, BellSoft... on Linux `/usr/lib/jvm`, on macOS `/Library/Java/JavaVirtualMachines` + Homebrew), then `PATH`.
2. **Version manifest** — pulls `1.20.1` from `launchermeta.mojang.com` (or reuses the cached `version.json` when offline).
3. **Client jar** — downloads vanilla `client.jar` and checks its SHA-1.
4. **Autopatch** — checks GitHub Releases for a newer patch, then patches `client.jar` in a single pass with `KmstrPatcher` (ASM + tiny-remapper, 45 hooks). Output is `client.kmstr.jar` plus `patch.stamp.json`. If the jar was already built from the same vanilla jar, payload and patcher, this step takes about a second.
5. **Libraries** — downloads the needed jars and verifies their SHA-1.
6. **Natives** — unpacks LWJGL/GLFW/OpenAL natives (`.dll`, `.so` or `.dylib`, depending on the OS) into `<data>/natives`.
7. **Assets** — grabs the asset index (`5.json`) and only the objects it references, SHA-1 checked.

**Play** then starts `net.minecraft.client.main.Main` with the CEF jars from `<clientDir>/libs/cef`, the patched jar and the Minecraft libraries. JVM flags match `run.bat`; stdout/stderr go to `<gameDir>/logs/launcher-game.log` so a crash before log4j wakes up still leaves a trace.

The client picks its own account from `<gameDir>/kmstr/accounts.txt`, and the launcher shows the same one. The launcher reads that file too, so it can pass the right UUID/access token to Java and add the authlib-injector agent for ely.by accounts.

## Accounts

- **Offline** — added right in the client menu (Add account → nickname). The launcher just follows whichever account is active in `accounts.txt`.
- **ely.by** — the client logs in with email/nickname + password (and the 2FA code if the account has 2FA enabled) against `authserver.ely.by` and saves the access token. Before launching, the launcher refreshes the token through `/auth/refresh`, passes the real UUID and token to the game, and adds `-javaagent:<clientDir>/libs/authlib-injector.jar=ely.by`. That's what makes ely.by skins and online servers work. If `authlib-injector.jar` is missing, Play stops with a clear error instead of starting a half-working session.

## Patch updates

The client patch lives in GitHub Releases. `.github/workflows/release-patch.yml` runs on a `patch-*` tag and attaches two assets:

- `kmstr-payload.jar` — our classes, CEF bridge and UI resources
- `kmstr-patcher.jar` — the patcher (`KmstrPatcher`)

During the Autopatch step the launcher calls `repos/<repo>/releases/latest`, compares asset ids against `<data>/tools/update.json`, and downloads only what changed. The download goes through the API (`Accept: application/octet-stream`), so it works for private repos too. Before saving, the jar is checked for `net/kmstr/KmstrHook.class` (or `KmstrPatcher.class`). Anything downloaded this way beats the other copies:

```
GitHub update  >  client checkout (work/kmstr-official.jar)  >  embedded in the exe
```

If GitHub is unreachable, rate-limits us or simply has no release yet, the launcher writes `update check skipped: ...` to the log and carries on with whatever is already on disk. A failed update check never blocks setup.

Environment variables:

| variable | what for |
|---|---|
| `KMSTR_UPDATE_REPO` | `owner/repo` to pull releases from (default `uglyaz0tix/kmstr-launcher`) |
| `KMSTR_UPDATE_TOKEN` | GitHub token with `Contents: Read`, needed for a private repo or to avoid the 60 req/h limit |
| `KMSTR_NO_UPDATE=1` | turns the check off while developing |

To ship an update, refresh the jars and push a tag:

```powershell
cd C:\Users\egop\kmstr-client
powershell -ExecutionPolicy Bypass -File patch.ps1

cd C:\Users\egop\kmstr-launcher
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Vendor -SkipPayload
git add -A; git commit -m "patch: ..."; git push
git tag patch-2; git push origin patch-2
```

A few seconds after the tag lands, the release is public and the next client picks it up. You can also run the `release-patch` workflow by hand and type the tag.

## Build

**Windows** needs Rust (stable) and MinGW-w64 (`gcc`, `windres`) on `PATH`, plus JDK 17 — only for compiling `KmstrPatcher`, the launcher itself runs on the bundled system WebView2.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

The binary ends up at `dist\kamasutra.exe` (WebView2Loader.dll is embedded into the exe, so it's a single file). `scripts\build.ps1 -Debug` makes a debug build.

**Linux / macOS** — see [CROSSPLATFORM.md](CROSSPLATFORM.md). Short version:

```bash
./scripts/build-linux.sh    # -> dist/linux/kmstr-launcher
./scripts/build-macos.sh    # -> dist/macos/kmstr-launcher
```

**CI** — `.github/workflows/build.yml` builds all three platforms on push. The binaries are uploaded as assets of small prereleases (`launcher-windows`, `launcher-linux`, `launcher-macos`). They are prereleases on purpose: `releases/latest` has to stay pointed at the newest `patch-*` release for auto-update. Workflow artifacts aren't used because the account ran out of artifact quota; releases don't count against it.

**Vendor jars** (embedded patcher + payload):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-vendor.ps1              # patcher + payload
powershell -ExecutionPolicy Bypass -File scripts\build-vendor.ps1 -SkipPayload # patcher only
```

`build-vendor.ps1` compiles `tools\java\KmstrPatcher.java` and takes the payload from `work\kmstr-official.jar` in `KMSTR_CLIENT_DIR` (default `%USERPROFILE%\kmstr-client`). It also picks up JDK 17 from `KMSTR_JDK` or the Adoptium install. `scripts\build.ps1 -Vendor` rebuilds the vendor jars and then the exe, since they're baked in with `include_bytes!`.

## Homebrew and MacPorts

The repo carries packaging definitions for the macOS/Linux binaries, and CI bumps their version and checksums after every successful build (the `packaging` job in `build.yml`):

- `Formula/kamasutra-launcher.rb` — Homebrew formula for macOS (Apple Silicon / Intel) and Linux x64.
- `macports/Portfile` — MacPorts port for Apple Silicon.

Homebrew (macOS/Linux):

```bash
brew tap uglyaz0tix/kmstr-launcher https://github.com/uglyaz0tix/kmstr-launcher
brew install kamasutra-launcher
```

Or from a checkout without a tap: `brew install --formula ./Formula/kamasutra-launcher.rb`.

MacPorts (macOS arm64) — drop the Portfile into a local ports tree:

```bash
sudo mkdir -p /opt/local/var/macports/sources/local/ports/games
sudo cp -R macports /opt/local/var/macports/sources/local/ports/games/kamasutra-launcher
echo "file:///opt/local/var/macports/sources/local/ports" | sudo tee -a /opt/local/etc/macports/sources.conf
sudo portindex /opt/local/var/macports/sources/local/ports
sudo port install kamasutra-launcher
```

Both fetch binaries from the `launcher-macos` / `launcher-linux` prereleases. **Note:** the repository is private, so Homebrew/MacPorts can only download those assets if they can authenticate (a public mirror/release repo works without extra setup). The launcher still needs Java 17+ and a client folder with `libs/cef` (and `libs/authlib-injector.jar` for ely.by) — set `KMSTR_CLIENT_DIR` or pick it in Settings.

## Data layout

`%APPDATA%\kmstr-launcher` on Windows, `~/.local/share/kmstr-launcher` on Linux, `~/Library/Application Support/kmstr-launcher` on macOS. `KMSTR_DATA_DIR` overrides all of that.

```
config.json
versions/1.20.1/version.json
versions/1.20.1/client.jar
versions/1.20.1/client.kmstr.jar
versions/1.20.1/patch.stamp.json
libraries/...
natives/...
tools/kmstr-patcher.jar, kmstr-payload.jar, update.json
```

`config.json` keys: `username`, `xmsMb`, `xmxMb`, `width`, `height`, `javaPath`, `gameDir`, `assetsDir`, `clientDir`. Empty values mean "auto":

- `javaPath` — autodetect;
- `clientDir` — `KMSTR_CLIENT_DIR` or `%USERPROFILE%\kmstr-client`; its `libs\cef` supplies the CEF jars;
- `assetsDir` — first folder with `indexes\5.json` (Prism/ElyPrism `assets` or `.minecraft\assets`), otherwise `<data>\assets`;
- `gameDir` — `<data>\game`.

On first run the launcher also tries to import the old `run.cfg` from `%USERPROFILE%\kmstr-client\launch\run.cfg`.

## Where things live

```
src-tauri/src/main.rs      Tauri commands: get_state, save_config, start_prepare, play, open_game_folder, window_*
src-tauri/src/config.rs    Config, paths, data dir, legacy run.cfg import
src-tauri/src/state.rs     shared state, Snapshot, log ring buffer, "state" events
src-tauri/src/pipeline.rs  the setup pipeline
src-tauri/src/update.rs    GitHub releases check + patch download
src-tauri/src/mojang.rs    version.json, OS rules, libraries
src-tauri/src/net.rs       HTTP (native-tls, schannel on Windows), SHA-1
src-tauri/src/patch.rs     tool selection, stamp, running KmstrPatcher
src-tauri/src/java.rs      finding and probing Java
src-tauri/src/launch.rs    classpath, JVM flags, accounts.txt, ely.by, spawning the game
src-tauri/vendor/          kmstr-patcher.jar, kmstr-payload.jar, patched webview2-com-sys (include_bytes!)
tools/java/KmstrPatcher.java  patcher source
ui/                        frontend: index.html, app.css, app.js (no build step)
scripts/                   build.ps1, build-vendor.ps1, build-linux.sh, build-macos.sh, preview tooling
```

## Frontend without the app

`ui/index.html` opens in any browser. Without Tauri it falls back to a scripted mock selected by query string: `?mock=ready|downloading|patching|assets|error|running`, plus `&view=settings` and `&modal=log`. Handy with `scripts/serve.js` and `scripts/shot.ps1`. For devtools in the real window, set `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9401` and drive it with `scripts/cdp.js`.

## When something's off

- **"No Java 17+ runtime found"** — install a JDK 17 (Temurin works) or point `javaPath` in Settings → Java runtime at the `bin` folder/`java.exe`.
- **"CEF runtime jar is missing"** — `clientDir\libs\cef` should hold the CEF jars: `jcef-api.jar`, `jcefmaven-132.jar`, `commons-compress-1.27.1.jar`, `commons-io-2.18.0.jar`, `gson-2.11.0.jar` and the natives jar for your OS (`jcef-natives-windows-amd64.jar`, `jcef-natives-linux-amd64.jar` or `jcef-natives-macosx-*.jar`).
- **Autopatch failed** — hit Retry setup; if it fails again, the log says which hook choked. View log copies the whole log ring buffer.
- **Patch update didn't arrive** — check the log for `update check skipped: ...`; usually it's a missing `KMSTR_UPDATE_TOKEN`, a 404 (no release/tag yet) or GitHub being unreachable from your network.
