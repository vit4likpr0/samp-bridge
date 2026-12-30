# Приватность и защита данных игроков — samp.my

Документ описывает, как в [samp.my](https://samp.my) устроена обработка сетевого трафика, паролей, игровых диалогов, пользовательских сборок и Lua-скриптов, а также как любой пользователь может самостоятельно проверить, что его данные не перехватываются.

---

## 1. Режимы с нулевым прохождением трафика через `samp.my`

### А. Локальный мост «Свой IP» (`samp-bridge`, ПК)

```text
Браузер (https://samp.my)
   │  ws://127.0.0.1:8789/samp/live   (только внутри вашего ПК, loopback)
   ▼
samp-bridge (ваш компьютер)
   │  UDP напрямую на IP выбранного сервера SA-MP
   ▼
Игровой сервер (Arizona RP / Evolve / Samp-RP / Advance / Monser и др.)
```

- **Ни один игровой пакет не проходит через серверы `samp.my`.** Веб-сайт загружает только клиентские файлы (HTML/JS/WASM/ресурсы), а всё игровое соединение (логин, пароль, коды VK/TG/2FA, диалоги, чат) идёт напрямую с вашего ПК на игровой сервер.
- **Как проверить самостоятельно:**
  1. Откройте `DevTools → Network → WS` — открыто соединение только к `ws://127.0.0.1:8789/samp/live`.
  2. Откройте `Wireshark` / `TCPView` — процесс `samp-bridge.exe` общается по UDP **только** с IP вашего игрового сервера.
  3. Сверьте SHA-256 бинарника с контрольными суммами в [README.md](README.md) и изучите открытый код хост-оболочки (`src/`).

### Б. Self-hosted Docker-релей владельца сервера (`relay-docker/`)
Если проект поднял собственный открытый контейнер [`samp-my-relay`](relay-docker/README.md), игровой трафик идёт напрямую:
```text
Браузер (samp_proto.wasm) ── WebRTC UDP / WSS ──▶ Docker-релей проекта ──▶ 127.0.0.1:7777
```
Серверы `samp.my` в передаче игровых пакетов вообще не участвуют.

---

## 2. Браузерный режим по умолчанию (WASM в браузере + stateless WebRTC UDP / WS)

Браузеры не позволяют открывать сырые UDP-сокеты напрямую из JavaScript/WASM. Поэтому при игре без `samp-bridge` и без собственного релея сервера (например, с телефона) пакеты проходят транзитом через релей `samp.my`:

- **По умолчанию весь RakNet/SA-MP протокол выполняется в вашем браузере (`samp_proto.wasm`):**
  - В режиме **WebRTC UDP** (`/samp/rtc`) и **Raw Binary WS** (`/samp/udp`) шлюз `samp.my` работает как **stateless-пересылатель сырых зашифрованных RakNet UDP-байтов** — он даже не разбирает RPC, диалоги, пароли и сообщения чата.
- **При автоматическом откате на классический `/samp/live`:**
  - Шлюз работает строго в оперативной памяти на время активной сессии, без базы данных аккаунтов игроков.
  - Содержимое `DialogResponse`, полей ввода паролей (`DIALOG_STYLE_PASSWORD`), CEF-авторизации, кодов подтверждения (VK/TG/email/2FA) и игрового чата **не логируется на диск и не сохраняется**.
- **Свой SOCKS5-прокси:** строка прокси хранится только локально в `localStorage` вашего браузера и используется лишь для открытия UDP-ассоциации в текущей сессии.
- **Нет сторонних трекеров:** клиент не использует рекламные/аналитические трекеры и не читает cookies других сайтов или файлы на вашем устройстве.

---

## 3. Защита пользовательских сборок и Lua-скриптов

### Сборки GTA SA (папки, `.zip`, `.img`)
- Распаковка и применение сборок происходят **100% локально в браузере** (IndexedDB / OPFS) — файлы **никогда не отправляются на сервер `samp.my`**.
- Исполняемые бинарники и скомпилированные скрипты (`.asi`, `.dll`, `.exe`, `.cs`, `.sf`, `.cleo`, `.luac`, `.bat`, `.cmd`, `.vbs`) **никогда не запускаются**.

### Песочница `.lua`-скриптов
- Текстовые `.lua`-скрипты выполняются локально в **изолированном Blob Web Worker** браузера через чистый JS-интерпретатор (без `eval` / `new Function` над пользовательским кодом) и никогда не загружаются на сервер `samp.my`.
- Внутри воркера удалены `fetch`, `XMLHttpRequest`, `WebSocket`, `EventSource`, `importScripts`, `indexedDB`, `WebAssembly`, `navigator` и системные библиотеки (`io`, `os.execute`, `os.getenv`, `debug`, `ffi`, `socket`, `ssl`) — скрипт физически не может отправить данные наружу (RAT/стиллер невозможен).
- Пароли, диалоги `DIALOG_STYLE_PASSWORD` и сообщения с кодами подтверждения (VK/TG/2FA/PIN) **не передаются** в Lua. Подробнее — в [LUA.md](LUA.md).

---

# Privacy & Zero-Interception Guarantee — samp.my (EN)

- **Own IP mode (`samp-bridge`) & Server-hosted Docker relay (`relay-docker/`):** Zero game packets, passwords, 2FA codes, dialogs, or chat ever touch `samp.my` servers. Traffic flows directly between the player's browser/PC and the game server.
- **Default browser mode (`samp_proto.wasm` + WebRTC UDP / `/samp/udp`):** All RakNet/SA-MP protocol logic runs locally inside the player's browser (WASM). The `samp.my` relay acts as a stateless encrypted UDP byte-forwarder without decoding RPCs, passwords, or dialogs. On classic `/samp/live` fallback, no player account database exists and no password dialogs, 2FA codes, or chat are logged to disk.
- **Modpacks & Lua Sandbox:** 100% local in-browser processing and storage. Native binaries (`.asi`/`.dll`/`.exe`/`.luac`) never execute. Text `.lua` scripts run inside a network-less, storage-less Blob Web Worker with password/2FA redaction.
