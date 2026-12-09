# Review codex/user-routing

9 декабря 2026. Повторно проверен diff `685597d..19dcbb2` от клиентского
контракта и реальных путей `Core → Network → owner → writer`; предыдущий
отчёт о прохождении тестов не принят за доказательство корректности.
Исправления остаются в `codex/user-routing`, без merge/push.

## Найденное и исправленное

**P2 — отменённый ответ SocketOpen удерживал лимит подключений.** Owner мог
успешно отправить `OpenedSocket` через oneshot, после чего вызывающая задача
отменялась до создания `SocketHandle/Lease`. Обработчик ошибки `reply.send`
этот порядок не покрывал. Receiver очереди уничтожался, но exact-ID уведомление
не создавалось. Прежний общий `reap` на каждой команде находил такую запись;
после перехода на `reap_pending` она оставалась до периодического reap.
64 отменённых ответа исчерпывали user cap; следующий корректный upgrade
получал отказ. Это воспроизведено падающей регрессией на reviewed HEAD.

`OpenedSocket` теперь владеет `OpenReservation`: Drop ставит ID в существующий
pending-close set. При синхронном создании Socket guard снимается, ответственность
переходит Lease. Нового таймера, обхода всех sockets или ослабления лимитов нет.
Регрессия использует настоящий owner, FIFO-барьер после отправки ответов и
остановленное Tokio-время: отменяет ответы и проверяет следующий успешный open
без продвижения часов. При полном отсутствии следующих команд остаётся
периодическая страховочная уборка; незавершённая резервация ещё не имеет Core key.

**Пробел проверки cleanup.** `test_socket_absent` раньше проверял отказ в
`SocketAdmit`. Закрытая, но ещё зарегистрированная запись тоже давала отказ.
Теперь test-only owner-команда проверяет отсутствие ID одновременно в sockets
и by_connection. Реальные writer-abort/unpolled-writer тесты используют эту
проверку. Отдельная регрессия задерживает повторные уведомления старых IDs до
создания replacement: они не удаляют replacement/foreign socket и не инвалидируют
новый ticket. Условия гонки задаются порядком команд, без случайных sleeps.

**Дополнительная защита внутреннего resolver.** `u64::parse` принимал `+2`
и `+02` как `2`, хотя внутренний контракт требует точного wire ID. Это поведение
унаследовано от базы, не внесено индексами. Runtime witness через Network
подтвердил ошибку resolver; теперь leading `+` отвергается наряду с leading zero.
Внешний STOMP `requested_recipients` уже запрещал `+`, поэтому сетевого обхода
авторизации или контракта здесь не найдено. Общая JSON/CCB1-регрессия дополнительно
проверяет, что список с таким алиасом отвергается целиком, даже вместе с valid ID.
Нельзя трактовать внутренний witness как воспроизведение атаки по сети.

## Корректность индексов

- `by_user`: двухстороннее соответствие open slots и bucket membership;
  непустые buckets без повторов. Connect/reconnect, disconnect и revoke сохраняют
  инвариант; stale key не меняет ни основную таблицу, ни индекс.
- `subscribed`: равен существованию active-подписки точного текущего поколения.
  После disconnect исторический bit может оставаться true, но `live` отдельно
  запрещает доставку. Reconnect сбрасывает bit и не наследует старую подписку.
- `by_connection`: меняется тем же последовательным owner, slot lookup повторно
  сравнивает полный key. В adapter новый socket получает новый Core slot;
  старые SocketId никогда не переиспользуются. Поэтому поздний disconnect не
  снимает mapping нового соединения.
- Expiry BTreeSet обслуживается при admit/touch/revoke/account revoke вместе с
  deadlines. Renew удаляет старую пару; WS не продлевает HTTP TTL. Проверены все
  места изменения deadlines, включая истечение внутри current_account.

Новых ошибок в этих инвариантах не обнаружено. Независимые модели правил,
генерируемые последовательности переходов и детерминированные counts
на 4–1024 соединениях прошли заново.

## Гонки revoke/disconnect и admission

Core и индексы изменяет один owner. Eligibility mutations и `Ticket::start`
используют один revision gate; между созданием ticket и `start_send` отзыв
инвалидирует старый revision. Ticket также проверяет captured deadline, включая
sender и перечисленных peers для recipient updates. Close notifications лишь
назначают exact-ID cleanup; не разрешают доставку и не меняют ownership.

Проверены прерывание writer до первого poll, pending-ready/stuck-flush,
sender/target revoke, unsubscribe/resubscribe, старые queued updates, expiry
и сохранение бюджетов in-flight frames после reconnect. Повторный admission
по-прежнему проверяет точную внутреннюю подписку. Уже допущенные через
`start_send` bytes отзывом не отзываются — это существующая транспортная граница.

## Полнота доказательств

Публичные постусловия legacy publish, targeted publish и discovery сохраняют
soundness, отсутствие дублей и completeness относительно **всей** таблицы
connections. Короткий snapshot связан с ней через доказанный двусторонний индекс;
он не объявлен самостоятельным источником разрешений. Targeted_ids обязан
включать каждый requested current key; selector затем отдельно проверяет
membership, live/ownership/readiness/capabilities/limits.

Проверены `requires` и происхождение предусловий: Core создаётся проверенным
new/default, поля закрыты, все mutators сохраняют well_formed; все вызовы cache
сделаны после проверки slot/current generation. Cargo и Verus используют одни
тела. Нет новых assume/external_body, ослабленных ensures или условной подмены
production-кода. Trusted vstd HashMap specs остаются явной границей.

Сами proof sources при review не менялись. Fresh Verus и negative controls
проверяют реальный исполняемый Core; adapter maps, часы, Tokio, очереди и writer
по-прежнему проверяются runtime/network-тестами, не объявляются формально
доказанными. Полнота исполнения Close, fairness и произвольный async scheduler
не входят в формальное обещание.

## Свежие проверки

| Проверка | Результат на review-исправлениях |
| --- | --- |
| Cargo workspace tests | **125 passed**: 2 library, 99 binary, 4 extensions, 13 recipients, 7 state |
| Форматирование / strict Clippy | exit 0 / exit 0 |
| Verus `--no-cheating` | **99 verified, 0 errors** |
| Негативные мутации | **23/23**: state 8, extended 13, selector 2; у каждой runtime witness и целевой proof failure |
| Общий HTTP/STOMP/extended контракт | **204 passed** |
| Harness в том же прогоне | **73 passed** |
| Отдельные Rust-регрессии | **10 passed** |

Пропусков и xfail нет; оба завершённых сетевых стенда остановлены штатно,
без forced kill. Общий прогон: 277 passed за 234.36 s. Ранний сетевой запуск
был остановлен при уточнении ожидания новой проверки invalid syntax и
в итоговые результаты не включён. Исходный reproducer cancellation падал;
новая версия проходит с остановленными часами.

[Свежие evidence и source hashes](review-data/2026-12-09-user-routing/summary.json),
[SHA-256 архива](review-data/2026-12-09-user-routing/sha256.json).
Рядом сохранены gzip-логи Cargo, Clippy, Verus, contract/regressions,
обоих исходных runtime witnesses и всех 23 mutation controls.

Команды: `cargo test --workspace --locked`, `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`,
`python3 tools/verify_verus.py`, три `tools/check_*mutations.py`,
`.venv/bin/python tools/run_rust.py --suite all` и `--suite regressions`.
Сетевые тесты используют только loopback, временные БД и synthetic accounts.
Java reference и desktop checkout не изменялись; Java заново не запускался.

Производительность после этих исправлений не измерялась. Предыдущий
[A/B-отчёт](routing-performance.md) остаётся результатом точного коммита
`3f2ea9a`, не измерением нового HEAD. Lifecycle/global расходы и память индексов
описаны в [user-routing.md](user-routing.md).
