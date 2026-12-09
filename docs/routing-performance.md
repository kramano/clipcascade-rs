# Маршрутизация пользователя: проверка и release A/B

Дата: 9 декабря 2026. Реализация: `3f2ea9aef93be537e4be94ed38f76c53f0bb503d`,
ветка `codex/user-routing`, база `685597d271ad70b225326c7e9c4db1f3badc5476`.
Устройство индексов, доказательства и оставшиеся общие расходы:
[user-routing.md](user-routing.md).

Последующее [review](user-routing-review.md) исправило отмену pending SocketOpen
и усилило проверку внутренних target IDs. A/B ниже относится именно к `3f2ea9a`;
после review измерение производительности не повторялось.

## Что проверено

| Проверка на новой реализации | Фактический результат |
| --- | --- |
| `cargo test --workspace --locked` | 123 passed: 2 library, 97 binary, 4 extensions, 13 recipients, 7 state |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| Verus `--no-cheating` | 99 verified, 0 errors |
| Негативные мутации | 23/23: state 8, extended 13, legacy selector 2; runtime witness и целевой proof failure у каждой |
| Общий HTTP/STOMP/extended сетевой контракт | 202 passed |
| Harness в том же прогоне | 73 passed, включая 6 проверок перенесённого benchmark runner |
| Отдельные Rust-регрессии намеренных отличий от Java | 10 passed |

Все тесты прошли без skip/xfail. Оба временных сетевых сервера завершились
штатно, без forced kill. Сетевой набор запускался до коммита, с теми же итоговыми
production sources; launcher metadata честно сохраняет тогдашний dirty HEAD.
[Свежий validation summary](performance-data/2026-12-09-routing/validation/summary.json)
связывает его с SHA-256 файлов реализации. Рядом — Cargo/Clippy/build logs,
summary всех мутаций и сжатые runtime/Verus diagnostics. Старые результаты
Java не выдаются за новый прогон: Java в этой задаче не изменялся и не запускался.

После исходной реализации отдельно исправлена немедленная постановка revoked
socket IDs в очередь cleanup, чтобы следующий connect не ждал планирования
writer ради освобождения лимита. Regression заполняет user cap, отзывает
подключённые и ожидающие CONNECT sockets, сохраняет их handles и проверяет
освобождение slots на следующей owner-команде. Дополнительная регрессия
отменяет writer future ещё до первого poll при живом reader-handle. Основная A/B-серия перезапущена
с этим финальным B; прерванная серия не включена в результаты.

## Эксперимент

A и B собраны **отдельно**, из чистой базы и коммита реализации, с независимыми
`CARGO_TARGET_DIR`. Команда для обеих:
`cargo build --release --workspace --locked --offline`, без дополнительных
RUSTFLAGS, без смены allocator/runtime threads/JSON serialization/лимитов.
Rust `1.100.0`, `aarch64-apple-darwin`, один Cargo.lock. Mac `Mac16,12`,
24 GiB RAM, 10 logical CPUs; питание от батареи, частота и размещение на ядрах
не фиксировались. Полное окружение, power/thermal status до и после каждого
запуска сохранены в identity/run JSON.

| Бинарник | SHA-256 |
| --- | --- |
| A | `fa2da61d639ae8b8da044c458363db462f33a94890e36597e33dda961758e928` |
| B | `622b4ac37a4f351a62ea990ff82c6db653bfc0326c9a94b378f7c693d36765b3` |

Runner `tools/routing_scaling.py` использует без изменения `tools/benchmark.py`
из `codex/java-rust-benchmark@092ebe7` и тот же `tests/support/client.py`.
Сохранены health readiness, subscription barrier **на всех** устройствах,
Python 3.9 system-wide monotonic clock, Mach ticks conversion и wsaccel 0.6.7.
`rusage_info_v4` instructions/cycles взяты из существующего profiling runner;
раскладка сверена с локальным macOS SDK `sys/resource.h`. Вся нагрузка — loopback,
синтетические аккаунты и bytes, отдельный процесс генератора. Desktop/clipboard
не использовались. Каждый запуск создаёт новую временную SQLite DB и bootstrap
secret, останавливает только свои процессы и удаляет runtime directory.

Основная серия: 4/64/256 подключений, 1/16/64 пользователя, по 4 устройства
на пользователя. Все подключены и подписаны; **один** активный пользователь,
один sender, fanout=3. No-self-echo включён. Три режима: legacy JSON без targets,
targeted JSON, CCB1. Во всех — 256 bytes исходного synthetic payload,
100 publications/s, 2 s прогрева + 6 s измерения на режим. JSON payload —
base64, поэтому wire body больше 256 bytes; CCB1 сохраняет opaque bytes.
Все типы используют один и тот же bounded клиентский scheduler.

Перед нагрузкой — отдельные 22 s idle при всех подключённых клиентах. Heartbeat
20 s и opt-in recipient updates включены. Для каждого уровня три пары;
порядок A→B, B→A, A→B, каждый сервер/генератор запускается заново. Между
процессами 5 s пауза. Короткий предварительный pilot 4/256 имел 2 s idle,
1 s warm + 2 s measurement; он не смешан с основной выборкой. Pilot использовал B `01706f5` до последнего
исправления cleanup; его identity сохранена отдельно.

Ресурсы сервера и генератора: CPU seconds, utilization (100%=одно ядро),
RSS, physical footprint, instructions/cycles, samples каждые 0.2 s и на границах.
Latency — от отправки клиентом до разбора кадра receiver; scheduled latency
также включает опоздание генератора. p50/p95/p99 — nearest rank.
JSON oracle проверяет все значения envelope и точную base64 payload;
CCB1 oracle сравнивает **весь** binary body byte-for-byte. Проверены sequence IDs,
recipient IDs, число доставок, отсутствие повторов и сообщений у foreign users.
После нагрузки остаётся конечное окно 0.6 s для поздних нарушений.

## Результаты

Медиана **[min–max]** трёх отдельных запусков; CPU — µs/доставку,
instructions — тыс./доставку. Это полная измеренная цена relay, без вычитания idle.

| Connections | Режим | CPU A | CPU B | Instructions A → B | p99 latency A → B, ms |
| ---: | --- | ---: | ---: | ---: | ---: |
| 4 | legacy | 118.5 [118.2–119.6] | 124.2 [121.7–124.9] | 108.8 [106.0–109.0] → 110.3 [110.0–110.7] | 1.97 [1.82–2.20] → 1.97 [1.89–2.01] |
| 4 | targeted_json | 119.8 [118.5–123.9] | 122.3 [120.9–125.7] | 110.7 [109.4–110.9] → 111.8 [111.7–112.7] | 1.89 [1.80–2.58] → 1.97 [1.73–2.74] |
| 4 | ccb1 | 124.8 [124.6–129.2] | 127.9 [124.2–128.6] | 116.7 [116.5–118.1] → 120.1 [118.8–120.4] | 2.12 [2.08–3.60] → 1.99 [1.75–2.21] |
| 64 | legacy | 130.2 [125.4–133.6] | 125.5 [121.2–131.4] | 121.6 [121.6–122.8] → 110.7 [110.2–111.6] | 1.90 [1.83–2.60] → 2.00 [1.98–13.15] |
| 64 | targeted_json | 129.6 [128.9–129.9] | 123.8 [118.9–143.4] | 124.2 [124.1–125.0] → 111.6 [111.1–116.5] | 1.94 [1.91–3.56] → 1.96 [1.95–2.03] |
| 64 | ccb1 | 135.6 [130.5–138.4] | 132.7 [121.9–149.4] | 130.9 [129.2–131.2] → 119.1 [118.3–124.5] | 2.08 [1.90–2.17] → 1.91 [1.84–2.00] |
| 256 | legacy | 161.0 [160.2–164.1] | 124.3 [122.1–125.5] | 211.3 [210.1–211.7] → 109.7 [108.8–110.0] | 2.59 [2.25–3.31] → 2.54 [2.15–2.95] |
| 256 | targeted_json | 166.7 [162.6–168.0] | 125.1 [124.1–127.5] | 218.0 [217.0–218.7] → 113.1 [112.5–113.1] | 2.29 [2.13–2.46] → 2.76 [2.17–3.09] |
| 256 | ccb1 | 161.7 [160.6–171.6] | 129.4 [127.9–130.1] | 219.8 [218.8–222.6] → 117.4 [115.4–118.2] | 3.36 [3.12–3.45] → 2.36 [2.02–2.77] |

Для уровня 256 парные отношения B/A (A и B одного repeat), медиана [min–max]:

| Режим | CPU B/A | Instructions B/A |
| --- | ---: | ---: |
| legacy | 0.758 [0.758–0.783] | 0.518 [0.515–0.524] |
| targeted_json | 0.763 [0.745–0.765] | 0.519 [0.514–0.521] |
| ccb1 | 0.791 [0.754–0.810] | 0.531 [0.525–0.537] |

Idle измерен отдельно при том же числе подписанных устройств:

| Connections | Idle CPU A/B, % ядра | Control messages A/B |
| ---: | ---: | ---: |
| 4 | 0.008 [0.007–0.008] / 0.008 [0.008–0.008] | 4 [4–4] / 4 [4–4] |
| 64 | 0.067 [0.065–0.069] / 0.070 [0.066–0.071] | 64 [64–64] / 64 [64–64] |
| 256 | 0.354 [0.351–0.362] / 0.251 [0.240–0.265] | 256 [256–256] / 256 [256–256] |

Ресурсы в `load_targeted_json`: медианы трёх запусков; память в MiB.
Все остальные режимы, sampled peaks, CPU seconds/cycles и scheduled latency
сохранены в JSON/CSV.

| Connections | A/B | Server CPU, % | Server RSS / footprint | Generator CPU, % | Generator RSS / footprint | Send lag p99, ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 4 | A | 3.59 | 26.19 / 22.05 | 12.24 | 30.53 / 24.80 | 2.43 |
| 4 | B | 3.67 | 26.17 / 21.97 | 12.02 | 30.45 / 24.67 | 2.41 |
| 64 | A | 3.89 | 28.77 / 24.63 | 12.97 | 32.89 / 27.74 | 2.45 |
| 64 | B | 3.71 | 28.70 / 24.53 | 13.04 | 32.93 / 27.79 | 4.72 |
| 256 | A | 5.00 | 35.83 / 31.72 | 15.54 | 41.55 / 38.27 | 2.45 |
| 256 | B | 3.75 | 35.66 / 31.49 | 15.56 | 41.25 / 37.94 | 4.76 |

Основные load-фазы: **97 200 доставок**, **42 199 380 bytes STOMP body**;
потери/дубли/foreign deliveries — 0 по wire oracle. Все 18 server/generator
процессных запусков завершились штатно; каждый режим дал 1800 доставок за фазу.
В измеряемые load-фазы попало 0 управляющих MESSAGE; idle/warm фазы
также сохраняют их собственные counts. Heartbeat оставался включён во всём опыте.

При 256 соединениях медианные парные снижения CPU составили 24.2% для legacy,
23.7% для targeted JSON и 20.9% для CCB1; instructions уменьшились на 46.9–48.2%.
Для targeted JSON рост connections 4→256 увеличил медиану instructions у A
110.7→218.0 тыс., у B — 111.8→113.1 тыс. Это согласуется с устранением общих
обходов в routing, но не доказывает постоянную стоимость остальных частей сервера.

На 4 connections CPU B на 2–5% выше по медианам; выигрыша для личного сервера
этот опыт не показал. На 64 CPU B менялся сильнее: targeted JSON 118.9–143.4 µs,
хотя instructions оставались ниже A. Latency не улучшилась во всех режимах:
targeted JSON на 256 дал p99 2.29→2.76 ms, а один legacy B на 64 — 13.15 ms.
Ни один выброс не исключён. У генератора на 256 targeted JSON также выросла
медиана send-lag p99 2.45→4.76 ms; эти данные не позволяют приписать всю
разницу задержки непосредственно серверному selector.

RSS/footprint A и B близки: например targeted JSON на 256 — 35.83/31.72 против
35.66/31.49 MiB. Это не измерение отрицательной цены индекса: отдельные его
аллокации не изолированы, а ожидаемая добавленная память описана в
[user-routing.md](user-routing.md). Idle CPU растёт с числом подключений в обеих
версиях; служебный трафик сохранён и посчитан отдельно.

## Как читать числа

Полная CPU/delivery включает parsing, serialization, очереди, admission, socket
writes, runtime и попавший в фазу служебный трафик. Это не таймер одного selector.
Idle-adjusted величина вычитает средний idle CPU/instructions rate × длительность
load; она приведена в raw summary, но не является точным отделением фона:
20-секундные события приходят пачками и короткая фаза может захватить другую
часть периода. Счётчики control messages сохраняются для каждой фазы.

Три пары на одном Mac дают локальную оценку и видимый разброс, не доверительный
интервал для production. Планировщик, частота CPU и другие задачи могут менять
CPU-time при близком числе instructions. Дополнительные idle sockets сами
потребляют память, heartbeat и контрольный трафик. Результат не обещает
ускорение больших payload, массового revoke, reconnect churn или многих активных
пользователей: эти сценарии здесь не измерялись. Source-level O(D)/O(T²) и
counts-регрессии установлены отдельно от wall-clock/CPU эффекта.

## Воспроизведение

```sh
# В своём checkout. База и B — разные build directories.
git worktree add --detach /tmp/cc-routing-a 685597d271ad70b225326c7e9c4db1f3badc5476
git worktree add --detach /tmp/cc-routing-b 3f2ea9aef93be537e4be94ed38f76c53f0bb503d
CARGO_TARGET_DIR=/tmp/cc-routing-a-target cargo build --manifest-path /tmp/cc-routing-a/Cargo.toml --release --workspace --locked --offline
CARGO_TARGET_DIR=/tmp/cc-routing-b-target cargo build --manifest-path /tmp/cc-routing-b/Cargo.toml --release --workspace --locked --offline
python3 -m venv .venv
.venv/bin/pip install -r requirements-benchmark.txt
.venv/bin/python tools/routing_scaling.py \
  --a /tmp/cc-routing-a-target/release/clipcascade-server \
  --b /tmp/cc-routing-b-target/release/clipcascade-server \
  --a-commit 685597d271ad70b225326c7e9c4db1f3badc5476 \
  --b-commit 3f2ea9aef93be537e4be94ed38f76c53f0bb503d \
  --output reports/my-routing-scaling
.venv/bin/python tools/summarize_routing_scaling.py reports/my-routing-scaling
```

Для pilot добавить `--levels 4 256 --repeats 1 --idle 2 --warm 1 --seconds 2`
и отдельный output. Collector рассчитан на macOS; приложение не меняет лимиты
соединений. На другой системе нужен подходящий resource collector, без подмены
единиц CPU и без отключения wire oracle.

Raw JSON/CSV (доставки и resource samples сжаты gzip), hashes, настройки и
окружение: [основная серия](performance-data/2026-12-09-routing/scaling/identity.json),
[pilot](performance-data/2026-12-09-routing/pilot/identity.json),
[итоговая сводка](performance-data/2026-12-09-routing/scaling/summary.json).
В raw нет паролей, cookies, private runtime DB, clipboard или серверных логов
с auth-содержимым. Идентификаторы доставки — только synthetic sequence/recipient
numbers; случайные wire session IDs проверялись в памяти клиента.
