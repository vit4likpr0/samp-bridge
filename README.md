# samp-bridge

Официальная страница проверки и релизов локального моста **«Свой IP»** для [samp.my](https://samp.my).

Official verification & release notes for the local **Own IP** bridge of [samp.my](https://samp.my).

---

## Зачем нужен `samp-bridge`

Браузер не умеет отправлять сырые UDP/RakNet-пакеты напрямую на серверы SA-MP. Без моста трафик идёт через серверный релей `samp.my`, из-за чего игровой сервер видит IP релея вместо вашего.

`samp-bridge` запускается локально на вашем компьютере и пересылает игровой трафик между вкладкой `samp.my` и выбранным сервером SA-MP напрямую с вашего IP.

## Безопасность и контроль

- Слушает **только локальный адрес `127.0.0.1:8789`** (из интернета недоступен).
- Принимает WebSocket-подключения только от `https://samp.my`.
- Не требует прав администратора, не читает файлы компьютера и не отправляет телеметрию.
- **Удалить из автозапуска (Windows):**
  ```powershell
  .\samp-bridge.exe --uninstall-autostart
  ```
  *(или отключить запись `SampMyBridge` в Диспетчере задач → Автозагрузка).*

Подробности: [SECURITY.md](SECURITY.md).

## Проверка контрольных сумм (SHA-256)

Официальные сборки с `https://samp.my/dl/`:

| Файл | SHA-256 |
|---|---|
| `samp-bridge.exe` (Windows x64) | `2b119d579c11abc69718cf0a83407ee0601a0f1bd2bcc573a0a5d76a5349c808` |
| `samp-bridge-linux` (Linux x64) | `094a572d787f0a5c1a6912409122327460328bfad2fd34e174ac6e389fe2e4e3` |

Проверить в PowerShell:
```powershell
Get-FileHash .\samp-bridge.exe -Algorithm SHA256
```

---

> Исходный код сетевого протокола и серверной инфраструктуры `samp.my` является закрытым.
