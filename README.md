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
| `samp-bridge.exe` (Windows x64) | `c09712f045f7992ae52e6b496d494a6aa5afd030619d50e96d4ecf1f8bfc2578` |
| `samp-bridge-linux` (Linux x64) | `9f46762e664d19e3c487717c79e6e8bb085ca560ff8cbc9b21f1bd555e90fadc` |

Проверить в PowerShell:
```powershell
Get-FileHash .\samp-bridge.exe -Algorithm SHA256
```

---

> Исходный код сетевого протокола и серверной инфраструктуры `samp.my` является закрытым.
