# Сетевые проверки расширенного P2S

Ниже сохранены результаты реализации до review. Последующее исправление CCB1
и новые полные прогоны описаны в [независимом review](p2s-review.md).

Проверки выполнены 5 декабря 2026 в профиле `p2s-memory-sessions`: одноразовые
Java/Rust процессы, SQLite/H2 и тестовые аккаунты, P2S, сессии в памяти, базовый
лимит 1 MiB и транспортный лимит 2 MiB. Контракт —
[p2s-extensions.md](p2s-extensions.md). Состояние `CONNECTED` и готовая подписка
проверяются отдельно. Серверный код не импортируется из общего pytest-набора.

## Общие сценарии

Старые HTTP, legacy и 11 расширенных сценариев сохранены с прежними assertions.
Общий сетевой набор содержит **198** cases: HTTP 51, legacy 58, прежние
расширенные 11 и новые расширенные 78. Вместе с 67 harness cases runner `all`
собирает 265 проверок. Новый файл `tests/contract/test_extended.py` содержит
78 общих сценариев:

- HTTP discovery: аутентификация, `no-store`, пустой список, готовые соединения и
  изоляция пользователей.
- Точные значения capabilities/defaults, отсутствие неожиданных updates без
  opt-in, первый повторяющийся header в STOMP 1.0/1.1/1.2.
- Полные snapshots с валидными уникальными ID, `epoch`, возрастающим `revision`,
  connect/subscribe/дополнительной подпиской/последним unsubscribe/disconnect/
  reconnect, logout одного входа и периодическим refresh без clipboard-трафика.
- Адресный JSON: legacy-получатель, чужой/неизвестный target, дедупликация,
  включённый/исключённый sender, no-self-echo и исключение sender из receive limit.
- Отсутствующая/неподдержанная capability отправителя, обязательные targets для
  CCB1, невалидные списки целиком, 256 повторяющихся targets без двойной доставки,
  предел количества отдельно от предела 32768 bytes и first-header semantics.
- CCB1: exact opaque bytes, пустой payload, NUL/non-UTF-8 payload, неизвестные
  поля envelope, Unicode, серии/части кадров и все три версии STOMP.
- Receive limit: отсутствующее/ошибочное значение, zero, включённая граница,
  unlimited и `2^53-1`; размер content отличается от размера wire/payload.
- Невалидные magic/length/envelope/type/encrypted/content size, усечение,
  non-UTF-8 header, запрещённая фрагментация, length `0xffffffff`, 65536/65537-byte
  envelope и превышение транспортного лимита при объявленном content size zero.
- Устаревший target после unsubscribe/reconnect; binary capability отправителя
  позволяет отправлять без собственной receive-подписки.

Драйвер умеет отправлять упорядоченные повторяющиеся headers. Отдельный harness
сравнивает его с независимо записанным wire fixture. Snapshot — наблюдаемое
подтверждение готовности подписки, а не обещание будущего разрешения доставки.
Отрицательные проверки наблюдают отсутствие clipboard в течение **0.5 s**;
это конечный deadline, не формальное обещание отсутствия любой поздней доставки.
Проверка refresh ожидает реальное сообщение до 25 s и никогда не принимает сам
факт истечения времени за подтверждение готовности.

## Команды и результаты

```sh
.venv/bin/python tools/run_reference.py --suite all
.venv/bin/python tools/run_rust.py --suite all
.venv/bin/python tools/run_reference.py --suite extended
.venv/bin/python tools/run_rust.py --suite extended
.venv/bin/python tools/run_reference.py --suite regressions
.venv/bin/python tools/run_rust.py --suite regressions
.venv/bin/python -m pytest tests/harness -q
```

`all` включает весь `tests/contract` и `tests/harness`; `extended` явно выбирает
новые 78 сценариев. `http` и `legacy` остаются отдельными поднаборами; отдельный
`regressions` не входит в `all`. Runners проверяют exit code, непустой JUnit,
отсутствие failure/error/skip, readiness и чистое завершение сервера. Полный
набор получил timeout 600 s (остальные 300 s): измеренный прогон с 72 новыми
cases уже занимал 267.57 s, до шести заключительных проверок target headers. Никаких
условных assertions по языку сервера, `xfail` или скрытых пропусков не добавлено.

| Прогон | Результат | Локальный отчёт |
| --- | --- | --- |
| Java исходный полный набор до новых тестов | 176 passed, 0 skips, 123.20 s, exit 0 | `reports/java-7jov_ewm/java.xml` |
| Java первые 66 новых extended cases | 66 passed, 120 deselected, 112.69 s, exit 0 | `reports/java-_wu2miqu/java.xml` |
| Java промежуточный полный набор с 72 новыми cases | 259 passed, 0 skips, 267.57 s, exit 0 | `reports/java-8oz7o5k4/java.xml` |
| Java полный окончательный набор | **265 passed: 198 contract + 67 harness**, 0 skips, 264.15 s, exit 0 | `reports/java-whasqeb5/java.xml` |
| Rust полный окончательный набор | 265 passed, 0 skips, 248.84 s, exit 0 | `reports/rust-all-h3241en1/rust.xml` |
| Harness после нового runner selection и driver fixture | 67 passed, exit 0 | `.venv/bin/python -m pytest tests/harness -q` |
| Java отдельные правильные регрессии | 10 failed, 0 skips, 21.76 s, exit 1 | `reports/java-q1h5vmer/java.xml` |
| Rust отдельные правильные регрессии | 10 passed, 0 skips, 7.05 s, exit 0 | `reports/rust-regressions-9yacm9rs/rust.xml` |

Java reference: release `v3.5.1`, JAR SHA-256
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`, source commit
`2f027d88b2a6b4f77d2b100840072df17343d3d8`; воспроизводимая сборка JAR из этого
commit не заявляется. Runtime — Homebrew OpenJDK 25.0.2. Во всех завершённых
Java-прогонах metadata подтверждает `server_stopped=true`,
`shutdown_clean=true`, `forced_kill=false`, exit 143 после SIGTERM.

Локальный Python 3.9/urllib3 печатает предупреждение `NotOpenSSLWarning` из-за
LibreSSL 2.8.3. Проверки работают по loopback HTTP/WS и проходят; предупреждение
не подавлялось. Оно не является Rust lint warning или результатом проверки TLS.

## Намеренные отличия от закреплённого Java

Шесть существующих регрессий STOMP сохранены. Четыре новых правильных assertions
вынесены отдельно и воспроизведены как реальные отказы Java, а не `skip/xfail`:

1. `tests/regressions/test_discovery_readiness.py`: после `CONNECTED`, до
   `SUBSCRIBE`, Java HTTP discovery возвращает `{id, binary:false}`, хотя тот же
   connection отсутствует в recipient updates и ещё не может получить clipboard.
   Rust возвращает только авторизованные receive-ready connections; HTTP fallback
   и control snapshot согласованы по членству. Это также исключает устаревшую
   запись после последней отмены подписки. Java-реализация использует
   `SimpUser.getSessions()` для HTTP и отдельный `subscribers` для updates:
   `P2SDeliveryService.java:140-171`.
2. `tests/regressions/test_ccb1_envelope.py` проверяет три отдельных envelope:
   валидный JSON плюс второй `{}`, валидный JSON плюс `garbage`, и UTF-16 с BOM.
   Java реально доставляет все три как `MESSAGE`: `BinaryClipboardController`
   использует `ObjectMapper.readTree` по declared length без проверки полного
   потребления UTF-8 JSON. Rust требует ровно один UTF-8 JSON object внутри
   declared envelope; все bytes после объявленной границы остаются opaque payload.
   Stock desktop `utils/binary_protocol.py:13-28` явно кодирует/декодирует UTF-8
   и использует `json.loads` всего header slice. Такой отказ сохраняет wire-формат
   штатного клиента и не пересылает envelope, который клиент не может разобрать.

Это не утверждение об обходе авторизации в Java: найденные случаи относятся
к готовности discovery и синтаксису envelope. Reference не исправлялся.
Правильные assertions одинаковы для обеих реализаций; Java failures остаются
видимым результатом отдельной команды `--suite regressions`.

## Границы свидетельства

Сетевые тесты дополняют внутренние runtime/property/controlled-interleaving
проверки и Verus, но не заменяют их. Они не проверяют end-to-end GUI штатного
клиента, клиентское шифрование, P2P, production deployment или произвольное
расписание async-задач. Они также не обещают отменить bytes уже допущенного
в transport sink кадра после завершившегося отзыва.
