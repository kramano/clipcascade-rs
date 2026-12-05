# Результат этапа capabilities / recipient updates / targeted JSON / CCB1

5 декабря 2026, ветка `codex/p2s-targeted-ccb1`, исходная чистая `main`
`a270a5afb1db95c440bab81888bb1fe1bc26bec6`. Контракт сохранён до реализации
коммитом `210c831`. Последующие локальные коммиты отделяют Core/proofs,
сетевую интеграцию, общий контракт и отчёт. На момент этого отчёта merge/push
не выполнялись. Последующее [независимое review](p2s-review.md) содержит новые
проверки и результат локальной интеграции.

## Реализованный путь

HTTP discovery и STOMP capabilities связаны с действующим login и реальным Core.
Подписка текущего поколения устанавливает готовность; capability сама её не
создаёт. Core выбирает получателей адресного JSON и CCB1, а также peers и
назначения recipient updates. Внешние ID содержат случайный namespace экземпляра
и непереиспользуемый счётчик соединений. Передача ID не даёт полномочий.

Targeted JSON сохраняет legacy-получателей и применимые правила echo/limits.
CCB1 всегда исключает sender, требует binary-capability обеих сторон, явные
targets и объявленный размер. Codec проверяет bounded envelope, затем сервер
пересылает исходные bytes целиком. Декодирования clipboard, перекодирования
payload и серверного шифрования нет. [Полный wire-контракт](p2s-extensions.md).

Updates — полные snapshots только для opt-in подписчиков, после переходов и
с номинальным периодом 20 секунд при прогрессе owner. В очереди они имеют такие же count/byte reservations, как
clipboard; устаревшие snapshots отбрасываются при admission. Revision, конкретная
установка подписки и Core token проверяются повторно. Ticket истекает не позже
самого раннего срока авторизации любого перечисленного peer.

Все три вида сообщений используют прежний последовательный writer. Доставка
привязана к immutable bytes, sender/target key и login, типу доставки и
установке STOMP-подписки. Новое разрешение согласовано с revoke через короткий
revision gate вокруг `start_send`, без ожидания сети под gate. Уже допущенный
в sink кадр может дойти после отзыва; queued кадр не получает нового допуска.

## Сетевая проверка Java / Rust

Финальные результаты полного общего набора приведены в
[p2s-network-results.md](p2s-network-results.md). Состав: **198 сетевых cases** —
51 HTTP, 58 legacy, 11 прежних расширенных и 78 новых; плюс 67 harness.
Assertions одинаковы на обеих реализациях. Отдельные правильные регрессии
нарушений Java в `all` не входят и не прячутся как skip/xfail.

| Команда | Результат | Отчёт |
| --- | --- | --- |
| `.venv/bin/python tools/run_reference.py --suite all` | 265 passed, 0 skips, exit 0, 264.15 s | `reports/java-whasqeb5/java.xml` |
| `.venv/bin/python tools/run_rust.py --suite all` | 265 passed, 0 skips, exit 0, 248.84 s | `reports/rust-all-h3241en1/rust.xml` |
| `.venv/bin/python tools/run_rust.py --suite regressions` | 10 passed, 0 skips, exit 0 | `reports/rust-regressions-9yacm9rs/rust.xml` |
| `.venv/bin/python tools/run_reference.py --suite regressions` | 10 ожидаемых failures, exit 1; дефекты воспроизведены | `reports/java-q1h5vmer/java.xml` |

Полный runner сохраняет JUnit, hash бинарника/JAR, параметры, source HEAD и признак
незакоммиченных изменений, проверяет readiness, exit codes и skips. После
расширения набора только timeout полного `all` увеличен с 300 до 600 секунд:
промежуточный Java-прогон 259 cases занял 267.57 s. Поднаборы сохраняют 300 s.
Во время финальных прогонов код уже был неизменен; коммиты формировались после
проверок. Implementation/tests зафиксированы в `8b2904b` (Core `f1b81c6`, сеть
`bc10b9c`). Результат относится к зафиксированным файлам ветки, а не к одному
историческому HEAD из metadata dirty-прогона.

## Runtime, качество и lifecycle

| Команда | Реальный результат |
| --- | --- |
| `cargo check --workspace --locked` | exit 0 |
| `cargo build --workspace --locked` | exit 0 |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0, без подавлений |
| `cargo test --workspace --locked` | **114 passed**: 90 binary, 13 legacy selector, 7 state, 4 extensions; 0 ignored |
| `.venv/bin/python -m pytest tests/harness -q` | **67 passed** |
| `.venv/bin/python tools/check_http_lifecycle.py` | **6 passed**, в том числе активные/pre-CONNECT сокеты и зависший HTTP body |
| `node tools/check_login_asset.cjs` | **3 независимых SHA3-вектора** |
| `git diff --check` | exit 0 |

Логи и сводка с hash исходников сохранены в
`reports/p2s-extension-validation/summary.json` и соседних `.log` файлах. Два CCB1 proptest по 512
случаев проверяют произвольные bytes/объявленные длины и независимо сериализованные
envelopes с произвольным payload. Кроме roundtrip используются константный вектор
штатного desktop-клиента, отдельные ожидания размеров/границ, точные ошибки и
общие Java/Rust сетевые fixtures. Сериализатор CCB1 серверу не нужен: валидные
входящие bytes не меняются.

Новая независимая модель Core проверяет 192 последовательности по 1–99 команд
с сохранёнными snapshots/effects, capabilities, подписками, адресацией,
поколениями и отзывом. Она вычисляет множества адресатов через собственные
maps/sets, не вызывает production selectors для ожиданий.

Двенадцать управляемых writer-тестов проверяют обе новые доставки: queued и
in-flight, logout/password/delete, unsubscribe/resubscribe, устаревшие snapshots,
несколько входов, byte/count overflow, отмену task и shutdown. Барьеры задаются
состоянием Sink и сообщениями каналов; TTL — paused time. Случайные sleeps не
служат доказательством порядка. Изолированное удаление min-peer-deadline проверки
действительно нарушает TTL-регрессию: `reports/writer-expiry-mutation-5m5d06dh/`.

Первые сетевые прогоны обнаружили несовпадение resolver с новым namespace ID и
лишний update при CONNECT без подписки; исправления проверены последующим полным
прогоном. Отдельно установленная необходимость расширила только строку
`x-clipcascade-recipients` с прежних 8 KiB до контрактного значения 32768 bytes;
остальные header/transport limits сохранены. Невалидный oversized transport
может быть закрыт до окончания клиентского send; общая проверка требует отказа,
отсутствия доставки и работоспособности другого клиента.

## Verus и отрицательные контроли

`python3 tools/verify_verus.py`: **93 verified, 0 errors** на закреплённых
Verus `0.2026.11.29.f823b28`, Rust 1.100.0 и `aarch64-apple-darwin`.
`--no-cheating` включён. Реальные тела `state.rs`, `recipients.rs`, `routing.rs`
используются и Cargo, и Verus.

| Runner | Результат | Отчёт |
| --- | --- | --- |
| `python3 tools/check_verus_mutations.py` | **2/2** | `reports/verus-mutations-g2um7db1/summary.json` |
| `python3 tools/check_state_mutations.py` | **5/5** | `reports/state-mutations-8eip0554/summary.json` |
| `python3 tools/check_extended_mutations.py` | **13/13** | `reports/extended-mutations-3qfkgadm/summary.json` |

У каждого нового mutant runtime witness завершился exit 0, а нужное proof
obligation отклонено: **92 verified, 1 error**, exit 1. Ошибки компиляции,
timeouts или провалы постороннего обязательства не засчитывались. Production
proof sources проверены на неизменность.

Доказаны soundness/completeness выбора, изоляция, capabilities/readiness,
точная принадлежность target с поколением, receive limits, отсутствие дублей,
сохранение инвариантов и актуальность эффектов после отзыва. Условия уникальности
снимка обеспечены Core. [Точные свойства и предусловия](p2s-verification.md).
Core readiness означает наличие текущей подписки; привязка queued bytes к
конкретному SubscriptionId и snapshot revision/TTL проверяется адаптером.

## Намеренные отличия и границы

Сохранены шесть прежних STOMP-регрессий. Четыре новых — ready-only HTTP discovery
и отказ CCB1 envelope с trailing JSON, trailing garbage или UTF-16+BOM. Их
воспроизведение, основания и assertions описаны в
[сетевом отчёте](p2s-network-results.md). Java reference не изменён.

Proof target не включает парсинг JSON/CCB1/STOMP, HTTP/SQL/Argon2, часы,
сериализацию snapshots и async writer. Они проверены тестами, а не объявлены
формально доказанными. Отрицательная сеть наблюдается конечным deadline 0.5 s.
Не обещается доставка при overflow/disconnect или отзыв уже принятых sink bytes.

Лимиты прежние: 1024 sockets на процесс, 64 на пользователя, 64 активных подписки
на соединение; очереди 64/256/4096 сообщений и 4/16/64 MiB на connection/user/
process. Reservations удерживаются через flush. Эти бюджеты не являются общим
RSS-бюджетом; история Core остаётся append-only. P2P, persistent sessions,
полный штатный клиентский E2E, benchmarks и production readiness не входят в
этап. Следующий этап не запускался.
