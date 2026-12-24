# Автообновление патча через GitHub Releases

## Как это работает

1. В репозитории обновлений (по умолчанию `uglyaz0tix/kmstr-launcher`, меняется
   переменной окружения `KMSTR_UPDATE_REPO`) публикуется GitHub Release с тегом
   `patch-*` и двумя ассетами:
   - `kmstr-payload.jar` — наши классы `net/kmstr/**`, CEF-мост и UI
     (в клиенте это `work/kmstr-official.jar`);
   - `kmstr-patcher.jar` — однопроходный ASM-патчер `KmstrPatcher`.
2. При каждом запуске setup-пайплайна лаунчер (шаг **Autopatch**, прямо перед
   `ensure_tools`) вызывает `update::refresh()`:
   - `GET https://api.github.com/repos/<repo>/releases/latest`;
   - сравнивает `id` ассетов с сохранёнными в `<data>/tools/update.json`;
   - если что-то изменилось — скачивает ассет через GitHub API
     (`Accept: application/octet-stream`), проверяет, что это настоящий jar
     (`net/kmstr/KmstrHook.class` / `KmstrPatcher.class`) и атомарно кладёт в
     `<data>/tools/`;
   - любые ошибки (нет сети, 404, rate limit) не ломают запуск: пишется
     `update check skipped: ...`, используются ранее скачанные / из checkout
     клиента / встроенные джарки.
3. `patch::ensure_tools` выбирает payload по приоритету:
   **GitHub-обновление → `work/kmstr-official.jar` из папки клиента → встроенный
   vendor**. Патчер — скачанный с GitHub, иначе встроенный.
4. Дальше всё уже работает само: пайплайн считает SHA-1 payload и патчера,
   сравнивает со `patch.stamp.json` и при отличии перепатчивает `client.jar`
   (45 хуков) — в логе появляется `client patch updated to patch-N` и
   `autopatch finished: ...`. Кнопка **Play** тоже проверяет актуальность через
   `patch::effective_tool_sha1` и при расхождении сама запускает перепатч.

## Как выпустить обновление

На машине, где собран клиент:

```powershell
cd C:\Users\egop\kmstr-client
powershell -File .\patch.ps1            # свежий work\kmstr-official.jar
cd C:\Users\egop\kmstr-launcher
powershell -File .\scripts\build.ps1 -Vendor -SkipPayload   # vendor\kmstr-patcher.jar + payload
git add src-tauri/vendor && git commit -m "patch: ..." && git push
git tag patch-1 && git push origin patch-1
```

Workflow `.github/workflows/release-patch.yml` создаст Release `patch-1` с двумя
ассетами. Через несколько секунд после тега клиенты увидят обновление.
Вручную: Actions → **release-patch** → Run workflow (поле `tag`).

## Приватный репозиторий и лимиты API

- Публичный репозиторий: ничего настраивать не нужно (60 запросов/час на IP,
  лаунчеру хватает одного запроса на запуск).
- Приватный репозиторий: задай в окружении лаунчера
  `KMSTR_UPDATE_TOKEN=<fine-grained PAT>` с правом **Contents: Read** на этот
  репозиторий (ассеты скачиваются через API с заголовком
  `Authorization: Bearer ...`, поэтому токен работает и для приватных релизов).
- Отключить проверку (разработка): `KMSTR_NO_UPDATE=1`.
- Указать другой репозиторий: `KMSTR_UPDATE_REPO=owner/repo`.

## Что можно добавить дальше

- **Самообновление самого лаунчера**: в тот же Release класть
  `kmstr-launcher.exe` / linux / macos бинарники и `launcher.json` с версией;
  лаунчер сравнивает версию, скачивает новый exe в `*.new` и подменяет при
  следующем запуске (на Windows — через `.bat`, который ждёт выхода процесса).
- **Канал beta/stable**: `releases` вместо `releases/latest` + выбор по тегу.
- **Прогресс-бар скачивания**: `update::download` сейчас читает ассет целиком
  (≈0.5–0.8 МБ); при желании можно стримить с колбэком в `set_step`.
