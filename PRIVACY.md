# Приватность и защита данных игроков — samp.my

Документ описывает, как в [samp.my](https://samp.my) устроена обработка сетевого трафика, паролей, игровых диалогов, пользовательских сборок и Lua-скриптов, а также как любой пользователь может самостоятельно проверить, что его данные не перехватываются.

---

## 1. Режим «Свой IP» (`samp-bridge`) — техническая невозможность перехвата

При игре через локальный мост `samp-bridge`:

```text
Браузер (https://samp.my)
   │  ws://127.0.0.1:8789/samp/live   (только внутри вашего ПК, loopback)
   ▼
samp-bridge (ваш компьютер)
   │  UDP напрямую на IP выбранного сервера SA-MP
   ▼
Игровой сервер (Arizona RP / Evolve / Samp-RP / Advance / Monser и др.)
```

- **Ни один игровой пакет не проходит через серверы `samp.my`.** Веб-сайт загружает в браузер только клиентские файлы (HTML/JS/WASM/ресурсы), а всё игровое соединение (логин, пароль, коды VK/TG/2FA, диалоги, чат, действия персонажа) идёт напрямую с вашего ПК на игровой сервер.
- **Мы технически не можем увидеть или перехватить ваши пароли и диалоги в этом режиме**, потому что игровой трафик физически не попадает на нашу инфраструктуру.
- **Как проверить самостоятельно:**
  1. Откройте в браузере `DevTools → Network → WS` — во время игры открыто соединение только на `ws://127.0.0.1:8789/samp/live`.
  2. Откройте `Wireshark`, `TCPView` или `Монитор ресурсов (Windows)` — процесс `samp-bridge.exe` общается по UDP **только** с IP-адресом вашего игрового сервера и не открывает исходящих соединений к `samp.my`.
  3. Сравните SHA-256 бинарника с контрольными суммами в [README.md](README.md) и проверьте открытый исходный код хост-оболочки (`src/ws.rs`, `src/security.rs`, `src/autostart.rs`, `src/win_bypass.rs`).

---

## 2. Браузерный режим без моста (облачный шлюз WebSocket ↔ UDP)

Браузеры не поддерживают прямые UDP-сокеты из JavaScript/WASM. Поэтому при входе без установки `samp-bridge` (например, с телефона) пакеты транзитом пересылаются через WebSocket ↔ UDP шлюз `samp.my`.

- **Мы не сохраняем и не собираем пароли, коды и личные данные:**
  - Шлюз работает без базы данных аккаунтов игроков (`stateless` в оперативной памяти на время активной сессии).
  - Содержимое `DialogResponse`, полей ввода паролей (`DIALOG_STYLE_PASSWORD`), CEF-авторизации, кодов подтверждения (VK/TG/email/2FA) и игрового чата **не логируется на диск и не сохраняется**.
  - Клиент не использует сторонние рекламные/аналитические трекеры и не читает cookies других сайтов или файлы вашего компьютера.
- Если вам важна **100% физическая гарантия отсутствия промежуточного узла**, используйте режим **«Свой IP» (`samp-bridge`)** — в нём весь игровой трафик идёт напрямую с вашего устройства.

---

## 3. Защита пользовательских сборок и Lua-скриптов

### Сборки GTA SA (папки, `.zip`, `.img`)
- Вся распаковка и применение сборок происходят **на 100% локально в браузере** — файлы сборки хранятся в локальном `IndexedDB` / `localStorage` и **никогда не отправляются на сервер `samp.my`**.
- Исполняемые бинарники и скомпилированные скрипты (`.asi`, `.dll`, `.exe`, `.cs`, `.sf`, `.cleo`, `.luac`, `.bat`, `.cmd`, `.vbs`) **никогда не запускаются**.

### Песочница `.lua`-скриптов
- Текстовые `.lua`-скрипты выполняются исключительно локально в **изолированном Blob Web Worker** браузера через чистый JS-интерпретатор (без `eval` / `new Function` над пользовательским кодом) и никогда не загружаются на сервер `samp.my`.
- Внутри воркера удалены `fetch`, `XMLHttpRequest`, `WebSocket`, `EventSource`, `importScripts`, `indexedDB`, `WebAssembly`, `navigator` и системные библиотеки (`io`, `os.execute`, `os.getenv`, `debug`, `require`, `ffi`) — скрипт **не может отправить ваши данные злоумышленнику (RAT/стиллер невозможен)**.
- Пароли, диалоги `DIALOG_STYLE_PASSWORD` и сообщения с кодами подтверждения (VK/TG/2FA/PIN) **не передаются** в Lua.
- Чтобы вредоносный `.lua` из чужой сборки не смог тайно слить имущество или подставить аккаунт игрока:
  - отправка сообщений в чат (`sampSendChat`) по умолчанию **выключена** для каждого скрипта;
  - даже при ручном включении чата для скрипта действует rate-limit и встроенный запрет на отправку чувствительных команд от имени скрипта (`/rcon`, `/ban`, `/kick`, `/pay`, `/transfer`, `/sell*`, `/trade`, `/accepttrade`, `/donate`, `/passwd`, `/pin`, `/vk`, `/tg`, `/mail`, `/code`, `/auth`, `/login` и др.).
  - *Важно:* это ограничение действует **только на автоматические вызовы из Lua-скриптов** — сам игрок в обычном чате вводит любые команды без каких-либо ограничений.

---

# Privacy & Zero-Interception Guarantee — samp.my (EN)

- **Own IP mode (`samp-bridge`):** Game traffic flows strictly `Browser → ws://127.0.0.1:8789 (local loopback) → UDP directly to the SA-MP server`. Zero game packets, passwords, 2FA codes, dialogs, or chat messages ever touch `samp.my` servers. Verifiable via browser DevTools (`WS`), Wireshark, and the auditable host shell in this repository.
- **Browser relay mode (without `samp-bridge`, e.g., mobile):** Acts as an in-memory WebSocket ↔ UDP translator only; no player account database, no disk logging of `DialogResponse`, password dialogs, auth payloads, 2FA codes, or chat. For zero intermediary traffic on desktop, always prefer **Own IP (`samp-bridge`)**.
- **Modpacks & Lua Sandbox:** Modpacks and `.lua` scripts are processed and stored 100% locally in the browser (never uploaded to `samp.my`). `.asi`/`.dll`/`.exe`/`.luac` binaries never execute. Text `.lua` scripts run inside a network-less, storage-less Blob Web Worker with password/2FA redaction, opt-in chat permission (default OFF), and a script-only blocklist preventing malicious third-party `.lua` scripts from silently running `/pay`, `/trade`, `/passwd`, `/rcon`, etc.
