# Независимое review расширенного P2S

5 декабря 2026. Проверен весь diff от `main`
`a270a5afb1db95c440bab81888bb1fe1bc26bec6` до
`codex/p2s-targeted-ccb1` `57c7d58d312622794454c923faf6935269209733`,
включая контракт, Core/Verus, адаптер, тесты и runners. Отчёты автора этапа
использованы как указатели; результаты ниже получены заново при review.

## Замечания и исправления

Найден дефект совместимости CCB1: неизвестный ключ объекта или metadata с
экранированным одиночным surrogate (`"\ud800"` / `"\udc00"`) отклонялся при
декодировании всех ключей в Rust `String`. Это валидные UTF-8 bytes и JSON escapes:
штатный mobile `BinaryProtocol.encodeFrame` создаёт такой ключ, а его decoder,
desktop decoder и Java его принимают. Ограничение мешало relay разрешённых
дополнительных metadata.

Исправление читает ключи через Serde `RawValue` и интерпретирует только
распознаваемые имена. Неизвестные ключи остаются непрозрачными. Полная проверка
UTF-8/JSON, обязательные поля, escaped aliases известных имён, last-value
семантика дублей и пересылка исходных bytes сохраняются. Добавлены внутренние
регрессии и четыре общих Java/Rust случая: high/low surrogate в root/metadata.
До исправления новая Rust-регрессия воспроизводит отказ; логи сохранены в
`reports/p2s-review-final/ccb1-key-fix/`.

Также исправлены расхождения документации с текущим состоянием:

- README описывал `--http-only` как исключающий только 11 WebSocket cases.
  Collection до исправления содержал 198 сетевых cases: 51 HTTP и 147 остальных.
  Описание теперь задаёт точный selection без устаревающего количества.
- `verification.md` называл интеграцию STOMP будущей работой и описывал
  Hypothesis/fuzzing как уже действующие проверки. STOMP/JSON/CCB1 реализованы;
  Hypothesis и fuzzing по-прежнему остаются планом.
- Описание внутренних тестов называло сетевой адаптер будущим. Уточнена
  существующая граница core-тестов и нормализации wire-полей.

Proof obligations, правила маршрутизации, прежние contract assertions, test
selection и Java reference при review не изменялись. Отдельно перепроверена
чувствительность существующей TTL-регрессии. Других дефектов в проверенных
исполняемых путях и доказательствах не обнаружено.

## Проверенные пути

**Capabilities и адресация.** Первое значение duplicate headers, точные значения
и defaults проверены для STOMP 1.0/1.1/1.2. Binary capability, готовность подписки
и действительность входа остаются отдельными условиями. HTTP discovery и updates
строятся по текущему пользователю; updates получают только подписчики с opt-in.
Внешний ID содержит namespace экземпляра и непереиспользуемый socket counter.
Resolver переводит ID в полный key; Core применяет owner, generation, readiness,
capabilities, echo и limit. Targeted JSON допускает legacy targets и условный
self echo; CCB1 требует размер и binary обеих сторон, всегда исключая sender.

**CCB1 и STOMP.** Проверены magic, BE длина, предел 65536 bytes, один UTF-8 JSON
object, поля и Jackson coercions `isFragmented`. Opaque payload пересылается
исходными bytes. Transport length, STOMP content-length, envelope length и
объявленный original content size не смешиваются. Проверка длины предшествует
индексированию и не выделяет память по непроверенной длине. Предел 32768 bytes
расширяет только target header; прежний предел остальных headers сохранён.

**Writer и отзыв.** JSON, CCB1 и updates используют bounded очередь и reservations,
которые живут через flush. Revoke передаётся вне очереди. Gate охватывает только
проверку revision и `start_send`; ожидания сети под ним нет. Admission повторно
проверяет оба конца доставки, точную установку подписки и revision snapshot.
TTL update ticket ограничен сроками всех перечисленных peers. Управляемые Sink
interleavings проверяют queued/in-flight, logout/password/delete, resubscribe,
overflow, cancellation и shutdown; время TTL управляется через paused time.

**Core, модели и доказательства.** Проверяются реальные тела `routing.rs` и
`state.rs`, используемые бинарником. Declarative spec задаёт допустимость и
полноту независимо от обхода; Core обеспечивает уникальность snapshot keys.
Новых `assume`, `external_body`, аксиом, proven-copy или cfg-подмен нет.
Map/set модель отдельно вычисляет ожидаемые множества и проверяет сохранённые
snapshots/effects после последовательностей переходов. Все отрицательные
контроли имеют runtime witnesses и требуют связанного proof failure.

**Runners и reference.** Проверены явный selection, readiness, exit codes,
непустой JUnit, отсутствие скрытых skips и cleanup. Только `all` имеет 600 s
timeout; остальные наборы сохраняют 300 s. Рост полного набора и свежие
длительности оправдывают этот предел. Общие assertions не ветвятся по языку.

## Свежие проверки

Финальные команды выполнены на исправлении `c4831f0`; полные логи, exit codes,
длительности, hash исходников и ссылки на JUnit сохранены в
`reports/p2s-review-final/reviewed/`. Изменения после этого коммита касаются
документации. Исходные прогоны до исправления — Java 265/265, Rust 265/265,
Cargo 114, Verus 93/0 — сохранены отдельно в `reports/p2s-review-baseline/`
и родительском `reports/p2s-review-final/`; они не подменяют финальные результаты.

| Проверка | Фактический результат | Отчёт / лог |
| --- | --- | --- |
| `.venv/bin/python tools/run_reference.py --suite all` | 269 passed, 0 skips, exit 0; pytest 263.81 s | `reports/java-06qzev7c/java.xml` |
| `.venv/bin/python tools/run_rust.py --suite all` | 269 passed, 0 skips, exit 0; pytest 254.24 s | `reports/rust-all-fwdaijrm/rust.xml` |
| `.venv/bin/python tools/run_rust.py --suite regressions` | 10 passed, 0 skips, exit 0; pytest 7.02 s | `reports/rust-regressions-jmu2uq2a/rust.xml` |
| `.venv/bin/python tools/run_reference.py --suite regressions` | 10 ожидаемых содержательных failures, 0 errors/skips, exit 1; pytest 23.85 s | `reports/java-ugan9m7u/java.xml` |
| `cargo test --workspace --locked` | 117 passed: 93 binary + 24 core; 0 failed/ignored, exit 0 | `cargo-test.log` |
| `cargo check --workspace --locked` | exit 0 | `cargo-check.log` |
| `cargo build --workspace --locked` | exit 0 | `cargo-build.log` |
| `cargo fmt --all -- --check` | exit 0 | `cargo-fmt.log` |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0, без предупреждений | `cargo-clippy.log` |
| `.venv/bin/python -m pytest tests/harness -q` | 67 passed, exit 0 | `harness.log` |
| `.venv/bin/python tools/check_http_lifecycle.py` | 6 passed, exit 0 | `lifecycle.log` |
| `node tools/check_login_asset.cjs` | 3 независимых SHA3-вектора, exit 0 | `sha3.log` |
| `python3 tools/verify_verus.py` | 93 verified, 0 errors, exit 0 | `verus.log` |
| `python3 tools/check_verus_mutations.py` | 2/2, exit 0 | `reports/verus-mutations-besravfx/summary.json` |
| `python3 tools/check_state_mutations.py` | 5/5, exit 0 | `reports/state-mutations-ub77rm_v/summary.json` |
| `python3 tools/check_extended_mutations.py` | 13/13, exit 0 | `reports/extended-mutations-3l_41h4c/summary.json` |

Короткие имена логов в таблице относятся к `reports/p2s-review-final/reviewed/`.
Общий набор: 202 сетевых cases (51 HTTP, 58 legacy, 11 прежних extended,
82 новых extended) и 67 harness. Все четыре новые положительные проверки
surrogate keys присутствуют в обоих JUnit. Все четыре сетевых процесса
завершились штатно: `server_stopped=true`, `shutdown_clean=true`,
`forced_kill=false`; Rust exit 0, JVM exit 143 после SIGTERM.

Все 20 mutant witnesses дали 1 passed / exit 0; Verus отклонил каждый mutant
с 92 verified / 1 failing function / exit 1 на требуемом обязательстве.
`proof-audit.json` проверяет индивидуальные logs, а `source-audit.json` фиксирует
hash 63 файлов кода/тестов/tools/config. Аудит подтвердил соответствие коммиту
`c4831f0` и неизменность после проверок. `audit.py` сверяет JUnit, exit codes,
cleanup, hashes, proof results и Java reference; итог — `summary.json`.

Дополнительные пробы сохранены в `reports/p2s-review-final/jackson-probe/`:
17 случаев Jackson coercion из закреплённого release JAR, 8 исходных RawValue
проверок и воспроизведение surrogate keys штатными mobile/desktop codecs.
В `writer-expiry-mutation/` baseline TTL-теста проходит; удаление только
min-peer-deadline успешно компилируется и вызывает именно
`expired peer snapshot entered sink`, exit 101. Проверенный `auth.rs` совпадает
с финальным кодом; финальный workspace-прогон повторно прошёл эту регрессию.

Python/urllib3 печатает прежний `NotOpenSSLWarning` для LibreSSL 2.8.3;
предупреждение не подавлялось. Стенды используют loopback HTTP/WS, TLS не проверялся.
`git diff --check` прошёл. Непроведённых обязательных проверок и внешних блокеров нет.

## Локальная интеграция

Исправление поведения сохранено коммитом `c4831f0`. Документация и этот отчёт
сохраняются отдельным review-коммитом. После проверки чистоты дерева и неизменности
исходной `main` выполняется локальный `merge --no-ff` с сохранением feature-ветки.
Фактические refs, родители merge-коммита, равенство итогового дерева reviewed
feature и повторная проверка Java reference сохраняются в
`reports/p2s-review-final/reviewed/merge.json`. Push, публикация и удаление веток
не входят в эту интеграцию.

## Намеренные отличия и границы

Отдельный `regressions` сохраняет правильные assertions для обеих реализаций.
Шесть STOMP-случаев относятся к negotiation и поведению старых версий.
Ready-only HTTP discovery согласует fallback со списком пригодных для доставки
подключений. Java HTTP использует `SimpUser.getSessions()`, тогда как updates
используют `subscribers`. CCB1 отклоняет trailing JSON, trailing garbage и
UTF-16+BOM: штатный desktop-клиент декодирует UTF-8 и разбирает весь header slice,
а Java `readTree(bytes, offset, length)` не требует полного потребления JSON.
Эти основания сверены с закреплёнными исходниками, а ошибки JAR воспроизведены
отдельным прогоном; они не скрыты в общем наборе как skip/xfail.

Java source остаётся `2f027d88b2a6b4f77d2b100840072df17343d3d8`, release JAR
SHA-256 `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
Воспроизводимая сборка JAR из source commit не заявляется.

Core readiness — существование текущей подписки; точный SubscriptionId,
snapshot revision, clocks, parser и async writer остаются вне Verus.
Уже допущенный в sink кадр может прийти после отзыва. Отрицательные сетевые
наблюдения ограничены 0.5 s, не обещают отсутствие любой поздней доставки.
История Core остаётся append-only; очередные бюджеты не являются RSS-бюджетом.
P2P, persistent sessions, штатный клиентский E2E, production deployment,
нагрузочные benchmarks и следующий этап не выполнялись.
