# samp.my Self-Hosted Relay (Docker) — для владельцев серверов open.mp / SA-MP

Полностью **открытый и аудируемый** легковесный контейнер (**аналог EaglerXBungee** из Minecraft) на чистом Rust, позволяющий принимать игроков с **[samp.my](https://samp.my/)** напрямую на ваш игровой сервер **без прохождения трафика через сервера samp.my**.

---

## Что это даёт вашему проекту

1. **Прямой трафик «Игрок ↔ Ваш сервер» (нулевая зависимость от IP samp.my)**
   - Игроки заходят через браузер (`https://samp.my`), но весь игровой трафик идёт напрямую на ваш сервер (`127.0.0.1:7777`), минуя шлюзы и пулы IP samp.my.
   - Никаких проблем с лимитами «сколько игроков с одного IP», анти-DDoS фильтрами или блокировками чужих прокси — сервер сам полностью контролирует подключения.

2. **Настоящий UDP поверх WebRTC DataChannel (меньше лагов на мобильном интернете)**
   - Основной транспорт — **WebRTC unreliable/unordered DataChannel** (`ordered: false, maxRetransmits: 0`, один UDP-порт `8791`).
   - Убирает TCP head-of-line blocking: при потере пакета на 4G/LTE игра не «фризит» и не телепортирует персонажа, как бывает на обычном TCP WebSocket.
   - Если у игрока провайдер режет UDP, браузер за доли секунды автоматически откатывается на бинарный WebSocket (`/samp/udp`).

3. **Минимальная нагрузка на железо (~0% CPU, ~12 КБ RAM на игрока)**
   - Весь протокол RakNet 3.x и SA-MP 0.3.7 работает **внутри браузера игрока** (`samp_proto.wasm`).
   - Этот контейнер не парсит RPC, не хранит мир и не дешифрует игру — он просто пересылает сырые байты `WebRTC UDP / WS ⇄ 127.0.0.1:7777`. Спокойно держит тысячи одновременных игроков на одном ядре CPU.

4. **Полная безопасность и открытый исходный код (`src/main.rs`)**
   - `SAMP_FIXED_TARGET` жёстко фиксирует релей **только на ваш `127.0.0.1:7777`** — контейнер физически невозможно использовать как открытый прокси к чужим серверам.
   - `SAMP_ALLOWED_ORIGINS=https://samp.my` разрешает запросы только с официального домена `samp.my`.
   - Встроенные лимиты подключений (`SAMP_MAX_CLIENTS`, `SAMP_MAX_PER_IP`), авто-очистка неактивных сессий и плавное завершение по `SIGTERM`.
   - Весь исходный код релея открыт прямо здесь ([`src/main.rs`](src/main.rs)) — администратор может проверить каждую строчку до запуска.

5. **Удобный вход для игроков с телефона и ПК без установки GTA/лаунчера**
   - Вы можете разместить на сайте, форуме, в ВК или Telegram одну прямую ссылку — игрок кликает и сразу попадает на ваш сервер прямо из браузера через ваш релей.

---

## Быстрый запуск (1 команда)

### Требования
- Linux-сервер с установленным **Docker** и `docker compose`.
- Поддомен с **A-записью** на IPv4 вашего сервера (например, `play.myserver.ru → 1.2.3.4`).
- Открытые порты в файрволе:
  - `80/tcp` и `443/tcp` — автоматический HTTPS-сертификат Let's Encrypt (Caddy) + WebRTC сигналинг + `/samp/udp`;
  - `8791/udp` — WebRTC DataChannel (UDP).

### Установка и старт

```bash
git clone https://github.com/vit4likpr0/samp-bridge.git
cd samp-bridge/relay-docker

RELAY_DOMAIN=play.myserver.ru \
PUBLIC_IP=1.2.3.4 \
SAMP_TARGET=127.0.0.1:7777 \
docker compose up -d --build
```

> **Важно для серверов с несколькими IPv4:** укажите `SAMP_RTC_LISTEN=1.2.3.4:8791` (тот же IP, что и `PUBLIC_IP`), чтобы STUN/DTLS ответы уходили строго с нужного сетевого интерфейса.

### Проверка

```bash
curl -s https://play.myserver.ru/samp/health
```

Ожидаемый ответ:
```json
{"bridge_version":2,"clients":0,"fixed_target":true,"max_clients":5000,"ok":true,"raw_udp":true,"rtc_clients":0,"webrtc":true}
```

---

## Как игрокам зайти через ваш релей

### Вариант 1: Прямая ссылка (рекомендуется для сайта / ВК / Telegram)
```text
https://samp.my/?relay=https://play.myserver.ru#server=1.2.3.4:7777
```
При переходе по этой ссылке `samp.my` автоматически сохранит ваш релей (режим **WebRTC UDP + WASM** уже включён на `samp.my` по умолчанию) и выберет ваш сервер.

### Вариант 2: Вручную в интерфейсе `samp.my`
Кнопка **«Свой IP»** в шапке → вкладка **«WebRTC / Релей»** → вставить `https://play.myserver.ru` → **«Подключить релей»**.

---

## Если у вас уже есть свой Nginx / Caddy на 443 порту

Запустите только контейнер релея без встроенного Caddy:

```bash
docker build -t samp-my-relay .
docker run -d --name samp-my-relay --restart unless-stopped --network host \
  -e SAMP_LISTEN=127.0.0.1:8789 \
  -e SAMP_FIXED_TARGET=127.0.0.1:7777 \
  -e SAMP_ALLOWED_ORIGINS=https://samp.my \
  -e SAMP_RTC_LISTEN=0.0.0.0:8791 \
  -e SAMP_RTC_PUBLIC=1.2.3.4:8791 \
  samp-my-relay
```

И добавьте проксирование в ваш Nginx:

```nginx
location ~ ^/samp/(rtc|udp|health)$ {
    proxy_pass http://127.0.0.1:8789;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_read_timeout 3600s;
}
```

---

## Переменные окружения

| Переменная | По умолчанию | Описание |
|---|---|---|
| `SAMP_LISTEN` | `127.0.0.1:8789` | Внутренний адрес HTTP/WS для прокси (Caddy/Nginx) |
| `SAMP_FIXED_TARGET` | `127.0.0.1:7777` | Адрес вашего игрового сервера (`IPv4:порт`) |
| `SAMP_ALLOWED_ORIGINS` | `https://samp.my` | Разрешённые домены (`Origin`) через запятую |
| `SAMP_RTC_LISTEN` | `0.0.0.0:8791` | Локальный UDP-адрес для WebRTC (на multi-IP сервере укажите ваш публичный IP) |
| `SAMP_RTC_PUBLIC` | *(пусто)* | Публичный `IPv4:8791` вашего сервера; если пусто — работает только `/samp/udp` |
| `SAMP_MAX_CLIENTS` | `5000` | Общий лимит одновременных игроков на релее |
| `SAMP_MAX_PER_IP` | `8` | Лимит одновременных подключений с одного IP игрока |
