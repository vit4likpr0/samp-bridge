# samp.my — документация, открытый мост `samp-bridge` и Docker-релей для серверов

Официальный публичный репозиторий проекта **[samp.my](https://samp.my/)** — браузерного клиента **GTA San Andreas / SA-MP 0.3.7 / open.mp** для ПК и телефонов (без установки GTA и сторонних лаунчеров).

Official public repository for **[samp.my](https://samp.my/)** — browser SA-MP / open.mp client documentation, auditable local **Own IP** bridge (`samp-bridge`), and open-source self-hosted **WebRTC/WS Docker relay** for server owners.

---

## Навигация по документации

| Документ / Папка | Что внутри |
|---|---|
| **[GUIDE.md](GUIDE.md)** | Полное руководство по `samp.my`: быстрый старт, лаунчеры, «Свой IP», WebRTC UDP + WASM, управление на ПК и телефоне, сборки |
| **[relay-docker/](relay-docker/README.md)** | Открытый self-hosted Docker-контейнер **`samp-my-relay`** (WebRTC UDP + `/samp/udp`) для владельцев серверов open.mp / SA-MP |
| **[PRIVACY.md](PRIVACY.md)** | Приватность и защита паролей: браузерный WASM-протокол, режим «Свой IP», self-hosted релей, изоляция сборок и Lua |
| **[LUA.md](LUA.md)** | Песочница Lua-скриптов: поддерживаемые модули, `samp*` API, импорт со сборкой и гарантии защиты от RAT/стиллеров |
| **[SECURITY.md](SECURITY.md)** | Граница безопасности локального моста `samp-bridge`, защита от DNS rebinding и удаление автозапуска |

---

## Возможности `samp.my` (актуально на декабрь 2026)

- **Игра прямо в браузере** на Windows, macOS, Linux, Android и iOS — без скачивания GTA San Andreas.
- **Поддержка лаунчерных проектов:** **Arizona RP** (автоматически, включая Vice City), **Evolve RP**, **Samp-RP**, **Advance RP**, а также **Trinity RP**, **Monser DM** и любые классические SA-MP 0.3.7 / open.mp сервера.
- **Браузерный RakNet/SA-MP движок (`samp_proto.wasm`) + WebRTC UDP по умолчанию:**
  - Протокол игры работает локально в браузере (WASM), а пакеты передаются по **WebRTC DataChannel (`ordered: false, maxRetransmits: 0`)** — без TCP head-of-line blocking на мобильном интернете.
  - Автоматический каскад отказоустойчивости: `WebRTC UDP → бинарный WebSocket (/samp/udp) → классический шлюз (/samp/live)` с авто-перебором egress-IP.
- **Гибкие режимы подключения («Свой IP»):**
  1. **`SOCKS5 прокси`** — свой UDP-прокси прямо в браузере (ПК и телефон, без скачивания).
  2. **`samp-bridge`** — локальный мост на ПК (`127.0.0.1:8789`), отправка пакетов напрямую с домашнего IP (с обходом VPN на Windows).
  3. **`WebRTC / Релей`** — настройка WebRTC UDP + WASM и подключение к собственному Docker-релею сервера (`?relay=https://...`).
- **Мобильная версия:** сенсорное управление, полная виртуальная клавиатура и мышь (включая **`ПКМ`** пешком без оружия для квестов), настройка дальности прорисовки и оптимизация памяти под мобильные устройства.
- **Свои сборки и Lua-скрипты:** хранятся 100% локально в браузере; `.lua` выполняются в изолированном Web Worker без доступа к сети и паролям.

---

## Открытый код в этом репозитории

### 1. Локальный мост `samp-bridge` (`src/`)
Открыт **весь код локального хоста и взаимодействия с ОС** (чистый Rust `std`, без внешних зависимостей):

| Файл | Назначение |
|---|---|
| `src/main.rs` | CLI-аргументы (`--local-bridge`, `--port`, `--no-autostart`, `--uninstall-autostart`) и запуск строго на `127.0.0.1` |
| `src/ws.rs` | Локальный HTTP/WebSocket-сервер (`127.0.0.1:8789`), `/samp/health`, `/samp/live`, RFC 6455 рукопожатие |
| `src/security.rs` | Проверка `Origin` (`https://samp.my`), защита от DNS rebinding (`Host`), блокировка LAN/loopback/CGNAT и `.local`/`.lan` |
| `src/autostart.rs` | Пользовательский автозапуск без прав администратора (Windows `HKCU\...\Run`, Linux XDG, macOS LaunchAgents) и его удаление |
| `src/win_bypass.rs` | Определение физического Ethernet/Wi-Fi адаптера через `iphlpapi.dll` для обхода VPN на Windows |
| `src/lib.rs` | Граница интерфейса `SessionBackend`, отделяющая публичную оболочку от закрытого сетевого ядра |

### 2. Self-hosted Docker-релей `samp-my-relay` (`relay-docker/`)
Полностью открытый stateless-релей (`relay-docker/src/main.rs`, `Dockerfile`, `docker-compose.yml`, `Caddyfile`) для владельцев серверов open.mp / SA-MP — принимает WebRTC UDP (`POST /samp/rtc` + UDP `:8791`) и бинарный WebSocket (`GET /samp/udp`), жёстко фиксируя цель на `SAMP_FIXED_TARGET=127.0.0.1:7777`.

### Что остаётся закрытым
Клиентский движок рендера, закрытая реализация игровых протоколов и серверная инфраструктура `samp.my` являются закрытой интеллектуальной собственностью. Публичный крейт `samp-bridge` содержит заглушку `AuditStubBackend`.

---

## Безопасность и проверка `samp-bridge`

- Слушает **только `127.0.0.1:8789`** (недоступен из сети), не требует прав администратора, не читает файлы и не отправляет телеметрию.
- **Удалить из автозапуска (Windows):**
  ```powershell
  .\samp-bridge.exe --uninstall-autostart
  ```
- **Запуск тестов:**
  ```sh
  cargo test
  cd relay-docker && cargo test
  ```

## Контрольные суммы (SHA-256)

Актуальные официальные сборки с `https://samp.my/dl/`:

| Файл | SHA-256 |
|---|---|
| `samp-bridge.exe` (Windows x64) | `ac6965d797a78a267550d2b5959bb7176301768fe05793ea6092cb102b6434d0` |
| `samp-bridge-linux` (Linux x64) | `bf12e5f8aa02a6908410145a119ca813addaebb39df589bb38f941f7cbe65d18` |

Проверить в PowerShell:
```powershell
Get-FileHash .\samp-bridge.exe -Algorithm SHA256
```
