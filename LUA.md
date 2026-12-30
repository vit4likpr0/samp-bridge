# Lua-песочница в браузерном клиенте — samp.my

В [samp.my](https://samp.my) встроена безопасная клиентская поддержка пользовательских `.lua`-скриптов (аналог базовых helper-скриптов MoonLoader), полностью изолированная внутри браузера игрока.

---

## Как устроена архитектура безопасности

1. **100% локальное исполнение в браузере (zero server-side)**
   - Скрипты хранятся только локально в `localStorage` браузера (`samp.lua.scripts.v1`, до 16 скриптов, до 512 КБ на файл, общий лимит 2 МБ).
   - Код скриптов **никогда не отправляется** на серверы `samp.my` и не исполняется на VPS/шлюзе.

2. **Изолированный Blob Web Worker + чистый JS-интерпретатор Lua 5.3**
   - Пользовательский Lua-код разбирается собственным лексером/парсером и исполняется по AST-дереву без `eval()` и `new Function()`.
   - Lua-таблицы используют изолированные `Map` (без доступа к `Object.prototype`, конструкторам JS и DOM).
   - При старте воркера принудительно удаляются и блокируются все опасные API браузера:
     `fetch`, `XMLHttpRequest`, `WebSocket`, `EventSource`, `importScripts`, `BroadcastChannel`, `caches`, `indexedDB`, `navigator`, `WebAssembly`, `SharedArrayBuffer`, `Atomics`, `crypto`, `Worker`, `FileReader`, `eval`, `Function`.
   - Внутри Lua отсутствуют `io`, `os.execute`, `os.getenv`, `os.remove`, `debug`, `load`, `loadstring`, `dofile`, `ffi`, `socket`, `ssl`, `requests`, `lfs`, `memory`, доступ к `window`, `document`, `cookies`, `localStorage`, сырым пакетам и CEF.
   - `require(name)` работает строго в изолированной песочнице: поддерживает безопасные встроенные библиотеки и чистые `.lua`-модули из `moonloader/lib/`, но **жёстко блокирует** нативные/сетевые/файловые модули (`ffi`, `socket.*`, `ssl.*`, `io`, `requests`, `lfs`, `memory`, `winapi` и т.д.).

3. **Защита от зависаний, байткода и памяти**
   - Скомпилированный байткод `.luac` (`\x1bLua`) и файлы с NUL-байтами жёстко отклоняются — допускаются только открытые текстовые `.lua`.
   - Лимиты виртуальной машины:
     - `200 000` операций на инициализацию, `60 000` на каждый коллбэк;
     - максимальная глубина стека вызовов — `64`;
     - максимум `16 384` записей на таблицу, максимум `256 КБ` на строку;
     - внешний watchdog `1.8 с`: если воркер не отвечает, он немедленно завершается (`worker.terminate()`), а скрипты отключаются без зависания игры.

4. **Защита аккаунта и чата от вредоносных скриптов из чужих сборок**
   - Диалоги с паролями (`DIALOG_STYLE_PASSWORD`) и сообщения с паролями, PIN и кодами подтверждения (VK/TG/email/2FA) **не передаются** в Lua.
   - `sampSendChat(text)` **выключен по умолчанию** для каждого скрипта (нужно вручную включить галочку «Чат» во вкладке «Скрипты»).
   - Даже при включённом чате для скрипта действуют:
     - лимит частоты: не чаще `1 сообщения / 0.6 с` и не более `20 сообщений / мин`;
     - жёсткий блэклист опасных команд **только для вызовов из Lua** (`/rcon`, `/ban`, `/kick`, `/warn`, `/jail`, `/mute`, `/admin`, `/pay`, `/transfer`, `/give`, `/sell*`, `/trade`, `/accepttrade`, `/donate`, `/passwd`, `/pin`, `/vk`, `/tg`, `/mail`, `/code`, `/auth`, `/login`, `/q`, `/scripts`, `/lua` и др.), а также запрет перехвата этих команд через `sampRegisterChatCommand`.
     - Сам игрок в обычном чате вводит любые команды без ограничений.
   - Локальные сообщения (`sampAddChatMessage`) и HUD-тексты (`hudSetText`) рендерятся строго через `textContent` (защита от XSS) и не уходят в сеть.

---

## Как добавить `.lua`-скрипт

1. **Вручную или через встроенный редактор:** нажмите `Esc` → вкладка **«Скрипты»** (или введите в чате `/lua`) → **«Загрузить .lua»** или **«Написать скрипт»**.
2. **Вместе со сборкой:** выберите папку сборки GTA SA, `.zip`-архив или перетащите `.lua` в меню настроек — текстовые `.lua` из `moonloader/` автоматически подтянутся в песочницу (с выключенным чатом по умолчанию), чистые `.lua`-библиотеки из `moonloader/lib/` сохранятся как подключаемые модули для `require()`, а `.luac`/`.asi`/`.dll`/`.exe` будут проигнорированы.

---

## Поддерживаемый API

### Чат и команды
- `sampRegisterChatCommand(cmd, fn)` — зарегистрировать клиентскую команду `/cmd` (`fn(arg)`).
- `sampUnregisterChatCommand(cmd)` — удалить команду.
- `sampAddChatMessage(text, color)` — вывести локальное сообщение в чат игрока (например `0x38bdf8ff` или `"#38bdf8"`).
- `sampSendChat(text)` — отправить сообщение в чат (требует включённой галочки «Чат» у скрипта; защищено rate-limit и блэклистом).
- `print(...)` — запись в консоль логов во вкладке «Скрипты».

### События и таймеры
- `onServerMessage(function(color, text) ... end)` — входящее сообщение чата от сервера (кроме паролей/2FA).
- `onTick(function(dt) ... end)` — периодический вызов (~10 раз в секунду).
- `onKeyDown(function(vk, code) ... end)` — нажатие клавиши (когда не открыт чат/диалог).
- `setTimer(ms, fn)` / `wait(ms, fn)` / `clearTimer(id)` — отложенный вызов (`50..60000 мс`).
- `lua_thread.create(fn)` — совместимость с базовыми MoonLoader-скриптами.

### Состояние персонажа и HUD
- `getCharCoordinates()` → `x, y, z`
- `getCharHealth()`, `getCharArmour()`, `getPlayerMoney()`, `getCurrentCharWeapon()`
- `isCharInAnyCar()`, `getCarSpeed()` (км/ч)
- `getPlayerName()`, `getPlayerId()`, `getOnlineCount()`, `getInterior()`, `getServerAddress()`
- `isKeyDown(vk)`, `isSampAvailable()`, `isSampfuncsLoaded()`
- `hudSetText(id, text, xPct, yPct, color)` / `hudClear(id)` — текстовый оверлей на экране (до 8 на скрипт, координаты `0..95%`).

### Стандартные библиотеки Lua 5.3 и `require()`
- Базовые: `pairs`, `ipairs`, `next`, `pcall`, `xpcall`, `error`, `assert`, `type`, `tonumber`, `tostring`, `select`, `unpack`, `rawget`, `rawset`, `rawequal`, `rawlen`, `setmetatable`, `getmetatable`, `encodeJson`, `decodeJson`.
- `string.*` (включая Lua-паттерны `find`, `match`, `gmatch`, `gsub`, `format`), `table.*`, `math.*`, `bit.*` / `bit32.*`, безопасный `os.time()` и `os.clock()`.
- **Встроенные безопасные библиотеки для `require(...)`:**
  - `require 'vkeys'` — таблица кодов клавиш (`VK_A..VK_Z`, `VK_F1..VK_F12`, `VK_RETURN`, `VK_SPACE`, `id_to_name`, `name_to_id`).
  - `require 'lib.samp.events'` / `require 'samp.events'` — обработчик `sampev.onServerMessage(color, text)` (пароли и 2FA-коды по-прежнему не передаются).
  - `require 'encoding'` — `encoding.default = 'CP1251'`, `encoding.UTF8` / `u8(...)` / `u8:decode(...)` / `u8:encode(...)`.
  - `require 'json'` / `'dkjson'` / `'cjson'` — `encode(tbl)` и `decode(str)`.
  - `require 'inicfg'` — изолированное локальное сохранение/загрузка настроек скрипта (`inicfg.load`, `inicfg.save`) в песочнице браузера (без доступа к диску).
  - `require 'moonloader'` — константы `font_flag`, `download_status`, `audiostream_state`, `load_state`.
  - `require 'vector3d'` — 3D-векторы (`length`, `normalize`, `dot`, `cross`, `+`, `-`, `*`).
- **Пользовательские библиотеки из сборки (`moonloader/lib/*.lua`):** чистые `.lua`-модули из `moonloader/lib/` автоматически импортируются вместе со сборкой (до 64 модулей, 2 МБ) и выполняются внутри той же изолированной песочницы с общим лимитом операций и полным запретом сети/файлов/FFI.

---

## Пример безопасного скрипта

```lua
script_name("Pos & PayDay Helper")

-- Команда /mypos: вывести координаты и показать HUD-виджет
sampRegisterChatCommand("mypos", function()
    local x, y, z = getCharCoordinates()
    local msg = string.format("Позиция: %.1f, %.1f, %.1f | HP: %d", x, y, z, getCharHealth())
    sampAddChatMessage(msg, 0x38bdf8ff)
    hudSetText("pos", msg, 2, 45, 0x38bdf8ff)
end)

-- Подсветка PayDay из чата сервера
onServerMessage(function(color, text)
    if string.find(text, "PayDay", 1, true) then
        sampAddChatMessage("Наступил PayDay! Баланс: $" .. tostring(getPlayerMoney()), 0xfacc15ff)
    end
end)
```

---

# Browser Lua Sandbox — samp.my (EN)

`samp.my` runs user `.lua` scripts exclusively client-side inside an isolated **Blob Web Worker** using a pure-JS Lua 5.3 AST interpreter (zero `eval`/`new Function`, zero network/storage/DOM/FFI/OS access, `.luac` bytecode rejected, strict op/stack/memory budgets + 1.8s watchdog). Modpack `.lua` files from `moonloader/` import automatically with `allowChat = false` by default, password/2FA messages are redacted, and sensitive commands (`/rcon`, `/ban`, `/pay`, `/trade`, `/passwd`, etc.) are hard-blocked for script-initiated chat calls while remaining unrestricted for manual player input.
