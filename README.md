# samp-bridge

Официальный репозиторий локального моста **«Свой IP»** для [samp.my](https://samp.my).

Official source shell, security verification, and release checksums for the local **Own IP** bridge of [samp.my](https://samp.my).

---

## Что опубликовано в этом репозитории

В этом репозитории открыт **весь код локального хоста и взаимодействия с ОС** (чистый Rust `std`, без внешних зависимостей), чтобы любой пользователь или аудитор мог проверить, что делает программа на компьютере:

| Файл | Назначение |
|---|---|
| `src/main.rs` | CLI-аргументы (`--local-bridge`, `--port`, `--no-autostart`, `--uninstall-autostart`) и запуск только на `127.0.0.1` |
| `src/ws.rs` | Локальный HTTP/WebSocket-сервер (`127.0.0.1:8789`), `/samp/health`, `/samp/live`, RFC 6455 рукопожатие (SHA-1 + Base64) |
| `src/security.rs` | Проверка `Origin` (`https://samp.my`), защита от DNS rebinding (`Host`), блокировка LAN/loopback/CGNAT IPv4 и `.local`/`.lan` хостов |
| `src/autostart.rs` | Пользовательский автозапуск без прав администратора (Windows `HKCU\...\Run`, Linux XDG autostart, macOS LaunchAgents) и его удаление |
| `src/win_bypass.rs` | Определение физического Ethernet/Wi-Fi адаптера через `iphlpapi.dll` для обхода VPN на Windows |
| `src/lib.rs` | Граница интерфейса `SessionBackend`, отделяющая публичную оболочку от закрытого сетевого ядра |

### Что остаётся закрытым

Сетевой протокол игры, транспортный движок и серверная инфраструктура `samp.my` являются закрытой интеллектуальной собственностью и подключаются к `SessionBackend` на этапе сборки официальных релизов. Публичный крейт содержит заглушку `AuditStubBackend`.

---

## Безопасность и контроль

- Слушает **только локальный адрес `127.0.0.1:8789`** (из интернета и локальной сети недоступен).
- Принимает WebSocket-подключения только от `https://samp.my` (и локальных адресов при разработке).
- Запрещает любые подключения к приватным/локальным адресам (RFC 1918, loopback, link-local, CGNAT, `.local`/`.lan`).
- Не требует прав администратора, не читает файлы компьютера и не отправляет телеметрию.
- **Удалить из автозапуска (Windows):**
  ```powershell
  .\samp-bridge.exe --uninstall-autostart
  ```
  *(или отключить запись `SampMyBridge` в Диспетчере задач → Автозагрузка).*

Подробности: [SECURITY.md](SECURITY.md).

## Проверка и тесты

```sh
cargo test
```

## Проверка контрольных сумм (SHA-256)

Официальные сборки с `https://samp.my/dl/`:

| Файл | SHA-256 |
|---|---|
| `samp-bridge.exe` (Windows x64) | `0acfc0829e5cdfdcdf6e0ef65d76e29585d11468697874df805fe1e4f55c8e5f` |
| `samp-bridge-linux` (Linux x64) | `60e926850b2e9c67fd58d27d24c57eb76a566af1bfb2471204da626249f57fa6` |

Проверить в PowerShell:
```powershell
Get-FileHash .\samp-bridge.exe -Algorithm SHA256
```
