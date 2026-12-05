# Проверки законченного legacy WebSocket-этапа

Это исходный отчёт реализации. Последующие исправления, независимые повторные
прогоны и результат локального слияния — в [отчёте review](legacy-websocket-review.md).

5 декабря 2026, `aarch64-apple-darwin`, Rust/Cargo 1.100.0, Verus
0.2026.11.29.f823b28. Ветка `codex/legacy-stomp-delivery`, исходная чистая `main`
`8c235e27a0a9fb0adf00857173ee330084d26738`. Этап подготовлен к отдельному review;
merge/push не выполнялись. Код Java reference и тела `state.rs`/`recipients.rs`
не изменены. [Реализованный контракт](legacy-websocket.md),
[бюджеты/допуск записи](legacy-delivery-internals.md),
[эксперимент с кодеками](stomp-codec-evaluation.md).

## Независимые сетевые и HTTP-проверки

| Фактическая команда | Результат | Локальный отчёт |
| --- | --- | --- |
| `.venv/bin/python tools/run_reference.py --suite all` | **173 passed**: 58 legacy + 51 HTTP + 11 прежних расширенных WS + 53 harness | `reports/java-jwqyquu6/java.xml` |
| `.venv/bin/python tools/run_rust.py --suite legacy` | **58 passed**, 62 deselected | `reports/rust-legacy-z8f46gdb/rust.xml` |
| `.venv/bin/python tools/run_rust.py --suite http` | **51 passed**, 69 deselected | `reports/rust-http-u_0y4bqi/rust.xml` |
| `.venv/bin/python tools/run_rust.py --suite regressions` | **2 passed** | `reports/rust-regressions-o28ouwgh/rust.xml` |
| `.venv/bin/python tools/run_reference.py --suite regressions` | **2 failed**, воспроизведённые дефекты negotiation ниже | `reports/java-tm5jgwlo/java.xml` |

Один и тот же legacy/HTTP-код и assertions выполнены на двух реализациях.
Нет чтения БД сервера, импорта Rust/Java или ветвлений по реализации.
Общий legacy-набор включает явные 1.0/1.1/1.2 и negotiated highest-common,
LF/CRLF, byte lengths, repeated headers, partial/multiple frames, escapes,
outgoing heartbeat, порядок, echo/opt-out, limits и их границы, metadata,
несколько HTTP-входов/подписок, изоляцию, forbidden destinations, spoofed
identity, logout, self/admin password change, delete и upgrade-before-revoke.

Готовность подписок — наблюдаемый обмен probe; fixture не включает updates.
Отрицательные доставки наблюдаются 0.5 секунды; это не доказательство вечной
тишины. Heartbeat положительно ожидается не более 45 секунд. Старые CCB1,
capabilities и recipient updates тесты не ослаблены и прошли на Java;
`--suite all` на Rust не объявляется пройденным. Он включает следующие этапы.

У всех успешных прогонов pytest exit 0, failures/errors/skips = 0; исключённые
scenarios показаны явным selection. Все процессы завершились штатно:
Rust exit 0, Java SIGTERM exit 143, `shutdown_clean=true`, `forced_kill=false`.
Временные DB/credentials удалены runner. Metadata рядом с XML содержит
идентичность бинарника, settings и результат lifecycle. В Java `all` проверены
все 51 HTTP case; дополнительный отдельный повтор Java HTTP после него не нужен.

Финальные Rust HTTP/legacy/regressions использовали один binary SHA-256:
`8dc063f434a695c6c47d4fe7b93894663b273c445c5bdd7d511d44fcc9ce73e5`.
Cargo.lock SHA-256:
`7ece66b595f34d6bd7d2061bb751f515e05e800fd8f8729ea28dd63649589eb5`.
Прогоны сделаны до commit реализации (`bf0bcd2` + dirty working tree);
`reports/legacy-websocket-validation/summary.json` фиксирует SHA-256 каждого
Cargo/Rust source, чтобы сопоставить проверенный код с локальным коммитом.

Java: release JAR v3.5.1, SHA-256
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`, OpenJDK
25.0.2. Source pin отдельно — `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
Воспроизводимая сборка этого JAR из source pin не утверждается.

## Два подтверждённых расхождения Java со STOMP

[Спецификация negotiation](https://stomp.github.io/stomp-specification-1.2.html#Protocol_Negotiation)
определяет fallback 1.0 при отсутствии `accept-version` и ERROR/close при
отсутствии общей версии. На закреплённом Java:

1. Явный `accept-version:1.0` получает CONNECTED, отсутствие header — тишину.
2. `accept-version:9.9` также не получает ERROR.

Это отдельно воспроизведено прямым `ws.recv_data`, без pytest STOMP parser:
`reports/java-negotiation-raw.json`, соседние `.py` и server log; наблюдение
6 секунд в каждом отрицательном случае. Регрессии в
`tests/regressions/test_stomp_negotiation.py` сохраняют правильные assertions
с пятисекундными deadlines. Они проходят на Rust и падают на Java, без
xfail/skip и без замены критериев на ожидание Java-тишины. Причина внутри
Spring/reference не исправлялась и не объявляется установленной по одному логу.
Этот результат означает нарушение проверяемого bounded negotiation contract;
окно не доказывает отсутствие любого ответа через произвольно долгое время.

## Runtime, properties, harness и lifecycle

| Команда | Фактический результат |
| --- | --- |
| `cargo test --workspace --locked` | **80 passed**: 20 core, 13 auth, 9 Router, 21 delivery, 9 codec, 4 envelope, 4 WebSocket adapter |
| `.venv/bin/python -m pytest tests/harness -q` | **53 passed**, 0 skips |
| `.venv/bin/python tools/check_http_lifecycle.py` | **6 passed**, в том числе активный/pre-CONNECT socket shutdown и stalled HTTP body |
| `node tools/check_login_asset.cjs` | **3** независимых SHA3-512 вектора |
| `cargo check --workspace --locked` | exit 0 |
| `cargo build --workspace --locked` | exit 0 |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0, без lint suppressions |
| `git diff --check` | exit 0 |

Codec: 6 deterministic scenarios + 3 properties по 256 случаев. Независимые
literal byte fixtures дополняют encoder/decoder roundtrip: несколько кадров,
произвольные разбиения, Unicode/NUL/non-UTF-8, точные длины, некорректный ввод
и ограниченный buffer. Старые selector/state properties сохранены.

21 delivery-тест использует реальный owner, Core, queues и `run_writer` с
управляемым Sink: ticket-before-revoke/start-after, ready/flush stall,
sender/recipient revoke, expiry, cancel, count/byte overflow, user/process
budgets, resubscribe identity, namespace и immutable bodies. Тест двух writers
останавливает readiness медленного, доводит его до overflow и наблюдает все
65 кадров быстрого через настоящий `start_send` в порядке публикации, затем
следующий кадр после отключения медленного. Случайных sleeps для гонок нет.

Во время review исправлены и покрыты регрессиями: budget reset при reconnect
со старыми permits, handle другого Backend с совпадающим ID, ticket после
expiry, cleanup отменённого upgrade, продление HTTP-входа исходящим heartbeat
и подмена metadata object внутренним number-token serde_json. Для последнего
сохранён красный→зелёный regression; raw JSON values теперь сохраняют тип и
большие numbers. Это исправления Rust, не объявленные ошибками Java.

Полные локальные runtime/lifecycle/Verus логи и агрегированная проверка XML:
`reports/legacy-websocket-validation/`. Python 3.9/LibreSSL окружение выдаёт
прежний `urllib3 NotOpenSSLWarning`; предупреждение не подавлялось. Эти прогоны
проверяют loopback HTTP, а не TLS. Cargo/Clippy предупреждений нет.

## Verus и негативные мутации

| Команда | Результат |
| --- | --- |
| `python3 tools/verify_verus.py` | **66 verified, 0 errors**, exit 0 |
| `python3 tools/check_verus_mutations.py` | **2/2** intended failures с успешными runtime witnesses |
| `python3 tools/check_state_mutations.py` | **5/5** intended failures с успешными runtime witnesses |

Отчёты: `reports/verus-mutations-b4_8ei4k/summary.json`,
`reports/state-mutations-675tybej/summary.json`. Каждая ошибка отвергнута нужным
обязательством, не compilation error/timeout. Production core hashes неизменны.
Proof target остаётся `server/src/lib.rs`, реальные тела не подменены через
cfg/external_body, доказанная копия не создана. Последующее исправление TTL
касалось только бинарного auth/network слоя; доказанные тела остались теми же.

Verus покрывает selector/Core, не HTTP/SQLite/Tokio, codec, очереди или транспорт.
Допуск записи и отзыв проверены отдельно управляемыми interleavings.

## Ограничения и готовность к review

Поддержан legacy STOMP subset с auto ACK, receipts и ограниченным writer.
Нет manual ACK/transactions/durability/exactly-once. После отзыва запрещён
новый допуск через старый вход; ранее принятый sink frame/bytes могут прийти
позже. Writer timeout абсолютный 10 секунд, в отличие от Java progress timeout.
Очереди ограничены, но их бюджеты не являются общим RSS limit; история Core
дополняется. Полностью idle transport может ждать sweep до 60 секунд после
expiry, без права на новые записи. Политика origins default `*` сохранена.

Не заявлены CCB1 delivery, targeted JSON, recipient updates/capabilities, P2P,
persistent sessions, полный admin/signup/CAPTCHA, миграция старой БД, нагрузочные
benchmarks, штатные GUI-клиенты E2E, TLS/reverse proxy или production readiness.
Обязательных непроведённых проверок в рамках этого этапа и внешнего блокера нет.
Два провала Java negotiation явно сохранены выше; они не скрыты общим success.

## Локальные коммиты

- `bf0bcd2` — исполняемый эксперимент STOMP-кодеков и его результаты.
- `fbff928` — реализация, общий контракт Java/Rust, регрессии и документация.
- Итоговый отчёт сохранён отдельным следующим коммитом; полный diff ветки
  подготовлен к отдельному review.
