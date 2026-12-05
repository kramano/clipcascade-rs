# Независимое review WebSocket/STOMP и legacy JSON

5 декабря 2026. Проверен весь diff этапа: production Rust, зависимости/lockfiles,
эксперимент выбора кодека, общий клиент, fixtures, runners, тесты и документация.
Отчёт реализации использован как перечень проверяемых утверждений. Java reference
не исправлялся; новые функции следующего этапа не добавлялись.

## Ревизии и метод

- Исходная чистая ветка: `codex/legacy-stomp-delivery`.
- Base/main: `8c235e27a0a9fb0adf00857173ee330084d26738`.
- Исходная вершина: `51b01a4c7b72e8250241f2a2680cd948ca1b60bb`.
- Исходные commits: `bf0bcd2820a46b6467d6ae45df913b14b0e9d62e`,
  `fbff928b07fb7af2c1147f6ce5a933f6cb945f18`, `51b01a4c7b72e8250241f2a2680cd948ca1b60bb`.
- Окончательная production-ревизия: `6b602030542759242a5f1f4835d058c6378bde0d`.
  Следующий коммит содержит этот отчёт, уточнения документов и удаление пустых
  строк в конце regression-файла; исполняемый код и assertions не меняются.

Прочитаны проектные инструкции, архитектура и контракты HTTP/auth, ядра,
selector, STOMP и delivery. Отдельные независимые проходы проверяли кодек,
writer/admission и Python-стенд. Исходные findings сообщены до соответствующих
правок; сводка — `reports/review-initial-findings.md`. Замороженный исходный
`stomp.rs` запускался с минимальными byte-контрпримерами. Красный тест адаптера
сохранён в `reports/review-subscribe-before.log` (exit 101), затем прошёл после fix.

`state.rs`, `recipients.rs`, proof target `lib.rs` и весь `reference/java` совпадают
с base. Verus проверяет исполняемые тела ядра, без условной подмены алгоритма.
Версии: Rust/Cargo 1.100.0, Verus 0.2026.11.29.f823b28, aarch64-apple-darwin.
Java source pin — `2f027d88b2a6b4f77d2b100840072df17343d3d8`; JAR v3.5.1,
SHA-256 `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
Source и JAR закреплены независимо; воспроизводимая сборка JAR из source не заявляется.

## Исходные findings и исправления

Строки ниже относятся к исходной вершине `51b01a4`, а не к сдвинутым после правок файлам.

| Класс и исходное место | Условие и последствие | Исправление и проверка |
| --- | --- | --- |
| P2, `stomp.rs:318,392`, `websocket.rs:356` | `SEND\nx:a\rb\n\n\0` в 1.0/1.1 отклонялся: literal CR ошибочно запрещён для всех версий. Подписка с внутренним CR также не могла работать. | Версионная проверка raw CR, включая первый CONNECT/STOMP после определения версии; нормализация subscription ID. Literal codec fixtures и два сетевых regression cases. |
| P2, `stomp.rs:252–253,353–354`, `websocket.rs:258` | `SUBSCRIBE` 1.0 с телом отвергался, хотя эта версия требует игнорировать тело. | Byte framing сохраняет тело; адаптер игнорирует его только в 1.0. Codec, adapter и сетевой тест с `content-length:3` и телом `x\0y`. В 1.1/1.2 запрет сохранён. |
| P2, `stomp.rs:177–183` | Начальный `STOMP` с `accept-version:9.9` завершался в decoder до negotiation-handler. ERROR не содержал список поддержанных версий; CONNECT работал иначе. | Неподдержанное предложение доходит до адаптера. Literal decoder regression и общий тест ERROR/version для обеих команд. |
| P2, `tests/support/client.py:80–97,135–136` | Независимый драйвер принимал и генерировал `\\r` для 1.1, поэтому мог пропустить некорректный ответ сервера. | Escapes зависят от версии; 1.1 отвергает `\\r`, 1.2 принимает. Raw CR старых версий сохраняется. Три дополнительных harness cases, без зависимости от Rust encoder. |
| Качество, `auth.rs:713–715` | SocketOpen создавал временный User с копиями username/password_hash только ради account ID. | Общий `current_account` сохраняет проверку и HTTP-touch TTL; SocketOpen копирует ID. Auth 13/13 и delivery 22/22. |
| Пробел проверки, `delivery.rs` | Формулировка об уже допущенном кадре не была проверена на настоящем SplitSink. Production safety bug не установлен. | Управляемый тест настоящего `futures_util::SplitSink`: допущенный slot проходит после revoke отправителя, следующий queued кадр отбрасывается, живой адресат получает barrier. |
| Документация | Архитектура всё ещё говорила о Python-драйвере только 1.2; sweep описан без условия прогресса owner, были слипшиеся слова/числа. | Уточнены текущая поддержка, границы допуска, sweep и ссылки на независимые результаты. |

Обоснование протокольных исправлений: [STOMP 1.0 SUBSCRIBE и grammar](https://stomp.github.io/stomp-specification-1.0.html#SUBSCRIBE),
[STOMP 1.1 Value Encoding](https://stomp.github.io/stomp-specification-1.1.html#Value_Encoding),
[negotiation](https://stomp.github.io/stomp-specification-1.2.html#Protocol_Negotiation).
Это исправления подтверждённых требований, а не смена кодека по предпочтению.

## Выбор кодека и проверенные границы

Pinned probe повторён полностью: `stomp-parser =0.8.0`, `iridium-stomp =0.6.0`,
34 wire cases и 64 split assertions. Результат совпадает с сохранённой матрицей;
отдельные fmt и Clippy также прошли. Дефекты границ, repeated headers, lengths,
CONNECT escaping и CRLF воспроизводятся на публичных API кандидатов.
Отсутствие negotiation само по себе не считается дефектом frame codec.
Собственный ограниченный scanner оправдан потерями данных/границ у этих версий;
готовый adapter потребовал бы повторного разбора. Третий broker-кандидат
не выдаётся за исполняемо проверенную библиотеку. [Полный разбор](stomp-codec-evaluation.md).

Проверены инкрементальное сканирование и limits, LF/CRLF, first repeated header,
байтовый content-length, NUL/non-UTF-8, partial/coalesced frames и ошибки/truncation.
13 codec tests включают 10 deterministic и три property-теста по 256 случаев;
literal fixtures независимы от encoder/decoder roundtrip.

HTTP principal остаётся источником identity. Owner повторно проверяет вход перед
регистрацией upgrade и CONNECT; клиентские user_id/login_valid не участвуют
в выборе владельца. Допустимые destinations проверяются до маршрутизации.
Socket lease, закрытая очередь и owner reap покрывают cancellation/open-reply
окно; shutdown запрещает новые регистрации. Socket traffic не продлевает HTTP TTL.

Core получает connect/subscribe/unsubscribe/publish/disconnect, а публикация
использует прежний selector. Внешний повтор subscription ID после unsubscribe
получает новую установку. MessageId монотонный, body хранится непосредственно
как неизменяемый Bytes; подмена через повторный lookup отсутствует. Проверены
несколько подписок, чужой Backend, старые эффекты и необратимость отзыва.
JSON metadata остаётся raw JSON, default type/limits/echo заданы контрактом.

В реальном writer poll_ready и flush находятся вне gate. Под gate происходит
только проверка revision/deadline и синхронный start_send; mutations Core
инвалидируют revision под тем же gate. В Axum SplitSink это принятие в slot,
а не системный TCP write. После ответа revoke запрещён новый допуск через старый
вход отправителя или получателя. Уже допущенный кадр живого получателя может
физически уйти после revoke отправителя — новый тест наблюдает именно этот случай.

Один writer последовательно владеет sink. Count/byte permits действуют на
connection/account/process и удерживаются до flush/отмены, включая in-flight.
Close имеет отдельный приоритетный watch; enqueue не ждёт сеть. Старые permits
не сбрасывают account budget при reconnect. Managed backpressure тест сохраняет
работу быстрого получателя при переполнении медленного. Изучены error/timeout/drop
выходы и освобождение очередей/permits; сетевого await под глобальным gate нет.
Подтверждённых неустранённых дефектов изоляции, отзыва или budgets не осталось.

## Реально выполненные проверки окончательного кода

Все успешные команды ниже имеют exit 0. Java regressions намеренно имеют exit 1
и отдельно разобраны далее; они не обозначены как успешная проверка эталона.

| Команда | Фактический результат | Лог или JUnit |
| --- | --- | --- |
| `cargo check --workspace --locked` | Успешно | `reports/review-final/cargo-check.log` |
| `cargo build --workspace --locked` | Успешно | `reports/review-final/cargo-build.log` |
| `cargo fmt --all -- --check` | Успешно | `reports/review-final/cargo-fmt.log` |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Без warnings/suppressions | `reports/review-final/cargo-clippy.log` |
| `cargo test --workspace --locked` | 86 passed: 20 core, 13 auth, 9 Router, 22 delivery, 13 codec, 4 envelope, 5 WebSocket | `reports/review-final/cargo-test.log` |
| `.venv/bin/python tools/run_rust.py --suite legacy` | 58 passed, 62 deselected | `reports/rust-legacy-5rv9pjru/rust.xml` |
| `.venv/bin/python tools/run_rust.py --suite http` | 51 passed, 69 deselected | `reports/rust-http-zm9niglr/rust.xml` |
| `.venv/bin/python tools/run_rust.py --suite regressions` | 6 passed | `reports/rust-regressions-kkw6dtza/rust.xml` |
| `.venv/bin/python tools/run_reference.py --suite legacy` | 58 passed | `reports/java-z455d3iq/java.xml` |
| `.venv/bin/python tools/run_reference.py --suite http` | 51 passed | `reports/java-wz55qh3e/java.xml` |
| `.venv/bin/python tools/run_reference.py --suite all` | 176 passed: 58 legacy + 51 HTTP + 11 прежних extended WS + 56 harness | `reports/java-ymq1l8wf/java.xml` |
| `.venv/bin/python -m pytest tests/harness -q` | 56 passed | `reports/review-java-harness-final.log` |
| `.venv/bin/python tools/check_http_lifecycle.py` | 6 passed | `reports/review-java-http-lifecycle.log` |
| `node tools/check_login_asset.cjs` | 3 SHA3-512 вектора | `reports/review-final/login-asset.log` |
| `python3 tools/verify_verus.py` | 66 verified, 0 errors | `reports/review-final/verus.log` |
| `python3 tools/check_verus_mutations.py` | 2/2 runtime witnesses + intended proof failures | `reports/verus-mutations-jt1jqrjz/summary.json` |
| `python3 tools/check_state_mutations.py` | 5/5 runtime witnesses + intended proof failures | `reports/state-mutations-xyz2hi34/summary.json` |
| `cargo run --manifest-path tools/stomp-codec-probe/Cargo.toml --locked` | 34 cases + 64 split assertions | `reports/review-codec-probe.log` |
| `cargo fmt --manifest-path tools/stomp-codec-probe/Cargo.toml -- --check` | Успешно | `reports/review-codec-probe-fmt.log` |
| `cargo clippy --manifest-path tools/stomp-codec-probe/Cargo.toml --locked -- -D warnings` | Успешно | `reports/review-codec-probe-clippy.log` |

Также проверен `git diff --check`. Исходный baseline Rust отдельно прошёл 80 тестов;
это не подменяет итоговые 86. Тесты не пропускались, JUnit failures/errors/skips
успешных наборов равны нулю. Deselection выбирает объявленный профиль, не скрывает
провалы. Старые extended CCB1/recipient-update assertions не ослаблены.
Готовность legacy-подписки подтверждается обменом probe, включая witness для
no-self-echo. Отрицательное наблюдение 0.5 s не доказывает вечное отсутствие доставки.

Все одноразовые процессы завершились штатно: Rust exit 0, Java SIGTERM exit 143,
shutdown_clean=true, forced_kill=false. Runtime-каталоги с credentials/DB удалены;
после teardown listener ports проверены закрыты. Python/LibreSSL выдаёт прежний
urllib3 NotOpenSSLWarning; он не подавлялся, эти прогоны использовали loopback HTTP.
Обязательных непроведённых проверок или внешних блокеров нет.

Cargo/Verus commands и exit codes: `reports/review-final/checks.json`.
Java/JUnit/lifecycle и Python hashes: `reports/review-java-summary.json`.
Агрегированные итоговые hashes/сверка: `reports/review-final/evidence.json`.
Все Rust сетевые прогоны и lifecycle использовали один binary SHA-256:
`00a1d4c269099de886e0f2e1c5c82d181acdd3e3ec308177bd0670d443b4a96e`;
Cargo.lock SHA-256 `7ece66b595f34d6bd7d2061bb751f515e05e800fd8f8729ea28dd63649589eb5`.
Dirty flag runner связан с редактируемыми документами и удалением пустых EOF-строк
теста; production соответствует указанному commit. Последний doc-коммит
не меняет прошедший проверки исполняемый состав.

## Намеренные отличия от Java и ограничения

`.venv/bin/python tools/run_reference.py --suite regressions` дал **6 failures**,
0 errors/skips: `reports/java-zoeic6jv/java.xml`. Три negotiation cases — fallback
1.0 без accept-version и ERROR/version для неподдержанной версии через CONNECT
и STOMP. Java не отвечает в заданные пять секунд. Ещё три — literal CR в 1.0/1.1
и SUBSCRIBE body 1.0: Java присылает ERROR, Rust принимает правильный ввод.

Новые Java-отказы повторены напрямую через WebSocket recv_data без общего STOMP
parser/encoder: `reports/review-java-raw-probe.py`, `reports/review-java-raw.json`.
Ответы сообщают требование LF после CR и запрет payload у SUBSCRIBE. Правильные
assertions сохранены в `tests/regressions`; нет xfail/skip/ветвлений по языку.
Это сознательные исправления дефектов эталона, не причина блокировать merge Rust.
Окно negotiation timeout остаётся ограниченным наблюдением.

Поддерживается явный legacy subset, auto ACK и receipts. Нет manual ACK,
transactions, durable queues или exactly-once. CRLF принимается и в старых
версиях как расширение: trailing raw CR перед LF неоднозначен и считается частью
line ending; encoder отклоняет такое конечное значение, не теряет его молча.
Writer timeout абсолютный 10 s, в отличие от progress timeout Java.
Origin default `*` сохранён по выбранному контракту. Очередные бюджеты не равны
общему RSS limit: история Core дополняется, parsing/transport allocations отдельны.
Idle expiry sweep требует прогресса owner; deadline запрещает новый допуск раньше sweep.

Verus доказывает синхронное ядро, не async adapter или библиотеки.
Не заявлены CCB1 delivery, targeted JSON, recipient updates/capabilities, P2P,
persistent sessions, полный admin/signup, production readiness, ресурсные
benchmarks, длительная нагрузка, TLS/reverse proxy или E2E штатных GUI-клиентов.

## Локальные коммиты и слияние

Исправления сохранены отдельно:

- `948c852fcb70d5a641b9716234bc7ec07c086326` — настоящий SplitSink и граница отзыва.
- `642df046192d4103f0164e704b2a73116b52f893` — независимый клиент и version-aware escapes.
- `45e034851453d854cb696e70152b159588a0c8b4` — framing старых версий, negotiation ERROR и регрессии.
- `6b602030542759242a5f1f4835d058c6378bde0d` — удаление ненужного клонирования credentials.
- Следующий коммит — этот отчёт и уточнение документации.

Локальная main до слияния: `8c235e27a0a9fb0adf00857173ee330084d26738`.
Итоговая main — вершина с этим отчётом, полученная обычным fast-forward
`git switch main` / `git merge --ff-only codex/legacy-stomp-delivery`.
Полный SHA итогового doc-коммита и post-merge audit записываются после операции
в `reports/review-final/merge.json`: HEAD совпадает с проверенной вершиной ветки,
все исходные/исправительные commits являются предками, дерево и Java submodule чисты.
Перед merge проверяется отсутствие других редакторов общего checkout.
Push, публикация, удаление веток, force/reset и переписывание истории не выполняются.
