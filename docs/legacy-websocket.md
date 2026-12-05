# Авторизованный legacy WebSocket/STOMP

Этот документ фиксирует legacy-поднабор и границы первоначального этапа.
Текущая реализация дополнена [capabilities/targeted JSON/CCB1](p2s-extensions.md);
новые свойства Core и актуальные проверки — [в документе верификации](p2s-verification.md)
и [результатах этапа](p2s-validation.md). Указания ниже «вне этапа» относятся
к исходному legacy-этапу, а не к отсутствию расширений в текущем сервере.

Реализован сетевой legacy-поднабор `p2s-memory-sessions`: HTTP login →
`/clipsocket` → CONNECT → SUBSCRIBE → SEND JSON → MESSAGE, включая echo,
несколько входов одного пользователя, receive limits и отзыв сокетов.
Синхронные `state.rs`/`recipients.rs` не изменены: сетевой адаптер вызывает тот
же Core и selector, которые проверяет Verus. Async-интеграция проверяется
управляемыми runtime-тестами и отдельными Java/Rust black-box прогонами.

## Аутентификация и handshake

`GET /clipsocket` использует тот же `JSESSIONID` и `axum-login`, что HTTP.
Отсутствующий/отозванный вход не проходит upgrade. Владелец повторно проверяет
вход и регистрирует транспорт **до** upgrade; регистрация уже видна отзыву,
даже если CONNECT ещё не пришёл. На CONNECT проверка повторяется. При отмене
или провале upgrade RAII-регистрация освобождается. Ожидание первого CONNECT ограничено
10 секундами; heartbeats и частичный кадр deadline не продлевают. Этот таймер
ограничивает ожидание входных bytes, не полное время команды в owner mailbox.

`login`, `passcode`, `user_id`, `login_valid` и похожие клиентские поля не являются
источником identity. Origin проверяется по `CLIPCASCADE_ALLOWED_ORIGINS`:
список точных origins через запятую, default `*`, как у закреплённого Java.
Отсутствующий Origin допускается для native clients. Отдельного CONNECT-CSRF
нет: reference не включает Spring WebSocket Security и штатные клиенты его
не отправляют. HTTP logout/password/admin mutations сохраняют свою проверку
CSRF. Проверка Origin не заменяет проверку сессии.

Socket traffic (включая server heartbeat) не продлевает срок HTTP-входа.
Только HTTP-доступ продлевает согласованные session/registry сроки.
Истёкший вход не допускает новую запись: deadline повторно проверяется
самим ticket при `start_send`. Полностью idle transport может закрыться
на следующем 60-секундном sweep при условии прогресса owner; это не разрешает доставку.

WebSocket subprotocol выбирается из `v12.stomp`, `v11.stomp`, `v10.stomp`;
отсутствие subprotocol не запрещено. Версия STOMP отдельно согласовывается по
`accept-version`: наибольшая общая 1.2/1.1/1.0, отсутствие означает 1.0,
отсутствие пересечения даёт ERROR с поддержанными версиями. CONNECTED содержит
версию, информационный session ID и heartbeat advertisement.

## Поддержанный протокольный поднабор

Выбор кодека и воспроизводимый эксперимент с двумя библиотеками находятся в
[stomp-codec-evaluation.md](stomp-codec-evaluation.md). Собственный кодек
работает с bytes: частичные и несколько кадров, LF/CRLF, первые значения
повторных заголовков, byte `content-length`, NUL и non-UTF-8 тела. CRLF также
принимается в 1.0/1.1 как расширение совместимости; escaping зависит от версии.
В 1.0 escapes буквальные, в 1.1 определены `\\`, `\n`, `\c`, в 1.2 также `\r`;
CONNECT/CONNECTED сохраняют буквальные заголовки. Ошибочный escape отклоняется.
В 1.0/1.1 внутренний literal CR в заголовке сохраняется. Принятое расширение
CRLF неоднозначно с CR на конце значения: такой последний CR трактуется как
часть перевода строки; encoder отклоняет значения с завершающим CR в этих версиях.
Бинарный framing не означает поддержку CCB1 или бинарного clipboard delivery.

| Команда | Поддержка |
| --- | --- |
| CONNECT / STOMP | Один успешный CONNECT на транспорт, согласование версии и immutable options |
| SUBSCRIBE | Только `/user/queue/cliptext`, `ack:auto`; несколько IDs дают отдельный MESSAGE на подписку |
| UNSUBSCRIBE | Снимает конкретную установку; повторный внешний ID после unsubscribe получает новую внутреннюю identity |
| SEND | Только `/app/cliptext`, JSON envelope без transaction/target recipients |
| DISCONNECT | При receipt — RECEIPT перед закрытием; без receipt — закрытие |
| RECEIPT | Для успешно обработанных SEND/SUBSCRIBE/UNSUBSCRIBE; это допуск команды, не подтверждение получения адресатами |
| Heartbeat | Входящие LF/CRLF принимаются; outgoing ≥20 секунд при запросе клиента; incoming heartbeat не требуется |
| ACK/NACK, BEGIN/COMMIT/ABORT | Не поддерживаются; ERROR и закрытие |

SUBSCRIBE без ID в 1.0 использует identity destination; в 1.1/1.2 ID обязателен.
Тело SUBSCRIBE в 1.0 игнорируется, в 1.1/1.2 запрещено.
Повтор активного ID идемпотентен. Разрешённые destinations сравниваются до любой
маршрутизации; клиент не может подписаться или публиковать в raw queue,
`/user/{name}/…`, `/topic/…` или чужую очередь. Недопустимая команда вызывает
ERROR и завершение; Java иногда только пишет отказ в лог. Общий тест требует
изоляцию, не идентичную форму ответа при запрещённом destination.

Это не полный STOMP broker: нет manual ACK, transactions, durable queues,
redelivery или exactly-once. Отправленные ранее bytes нельзя отозвать.

## Legacy envelope

`payload` — строка или null; `type` — строка или null, отсутствующий/null type
становится `text`; `metadata` — объект или null. Неизвестные верхние поля не
передаются. Пустой payload, Unicode и NUL внутри строки сохраняются. Metadata
хранится как raw JSON values, чтобы не округлять большие integers и не путать
обычные объекты с внутренними тегами serde_json. Нестроковые payload/type
отклоняются; coercion произвольных JSON scalars не входит в клиентский контракт.

Нормализация `contentSizeBytes` и receive limit соответствует
[legacy-recipient-selection.md](legacy-recipient-selection.md): целые
`0..2^53-1`, неизвестный размер не фильтрует, sender echo освобождён от своего
receive limit. Opt-out включается только точным `true`. Размер объявлен
отправителем и не удостоверяется сервером. Selector не продублирован в адаптере.

MessageId выделяется монотонно владельцем. Каждая доставка удерживает своё
неизменяемое `Bytes` напрямую, а не запись изменяемого lookup по ID. Backend
проверяет принадлежность handle своему каналу, поэтому handle другого Core
с совпадающим числовым ID не принимается. Cleanup не меняет тела сообщений.

## Writer, лимиты и отзыв

Подробная граница допуска, бюджеты и внутренние сценарии описаны в
[legacy-delivery-internals.md](legacy-delivery-internals.md).
Один writer владеет sink. Очереди ограничены одновременно числом сообщений
и логическими bytes на соединение, пользователя и процесс; переполнение
закрывает соединение, чья постановка не удалась. Замены последним сообщением нет.
Close/revoke обходят очередь через отдельный watch-сигнал. Slow write не
удерживает Core и не задерживает постановку другим получателям.

Проверка `delivery_is_current` выдаёт одноразовый revision-ticket. Перед
синхронным `Sink::start_send` writer под коротким gate проверяет revision;
каждое изменение допуска Core инвалидирует tickets под тем же gate.
После ответа logout/password/delete нельзя допустить новую запись через
отозванного отправителя или адресата. Уже допущенная в sink запись и bytes
в транспорте могли попасть в сеть раньше или прийти клиенту позже. `poll_ready`
и `flush` выполняются вне gate; отзыв самого сокета отменяет ожидание.
Отзыв отправителя не отменяет уже допущенный flush другого получателя. В Axum SplitSink
точка допуска — принятие кадра в slot sink, не момент системного TCP write.

Wire limit равен `min(2 * CLIPCASCADE_MAX_MESSAGE_SIZE_MIB MiB, 16 MiB)`;
default 2 MiB. Он применяется отдельно к WebSocket message/frame и к
накопленному STOMP frame. До 128 headers, строка заголовка ≤8 KiB,
subscription ID ≤256 bytes, до 64 активных подписок. HTTP body limit остаётся
64 KiB. Один writer имеет 10-секундный deadline всей записи, включая ready,
admission и flush. Это явно отличается от Java progress-based stall timeout.
Увеличение wire limit не увеличивает выходящий бюджет 4 MiB на соединение:
одиночный envelope, превышающий его с framing, также закрывает адресата.
Buffers кодека/JSON/WebSocket и история Core не входят в queue byte budget;
общие Bytes уменьшают копии, но не делают весь путь zero-copy.

## Воспроизведение

```sh
cargo check --workspace --locked
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
.venv/bin/python tools/run_reference.py --suite legacy
.venv/bin/python tools/run_rust.py --suite legacy
.venv/bin/python tools/run_reference.py --suite http
.venv/bin/python tools/run_rust.py --suite http
.venv/bin/python -m pytest tests/harness -q
.venv/bin/python tools/check_http_lifecycle.py
node tools/check_login_asset.cjs
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
```

`--http-only` остаётся alias для `--suite http`. Общий legacy fixture не
запрашивает recipient updates: готовность подтверждается наблюдаемым clipboard
probe/echo, а при no-self-echo — обменом через witness. Нет произвольного sleep.
Отрицательное ожидание ограничено 0.5 секунды и не доказывает вечную тишину.
`--suite all` сохраняет расширенные CCB1/capabilities/updates сценарии Java;
их прохождение на Rust в этом этапе не заявляется. Runners проверяют exit code,
JUnit без skips и clean shutdown, удаляют временные credentials/БД.

Фактические результаты и известные расхождения записаны отдельно в
[legacy-websocket-results.md](legacy-websocket-results.md).
Исправления и повторные независимые проверки — в
[legacy-websocket-review.md](legacy-websocket-review.md).

Вне этапа: CCB1 delivery, capabilities/recipient updates, targeted JSON, P2P,
persistent sessions, полный admin API, signup/CAPTCHA, миграция старой БД,
ресурсные benchmarks и production readiness. Реальные desktop/mobile E2E,
TLS/reverse proxy, системное насыщение памяти и долговременная нагрузка не
проверялись. История Core остаётся дополняемой; лимиты очередей не ограничивают
всю память процесса. Verus не доказывает async/network/lib dependency stack.
