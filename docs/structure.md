# Структура и границы

Архитектурное направление и выбранные/открытые библиотеки описаны в
[architecture.md](architecture.md), развитие тестов — в
[testing-strategy.md](testing-strategy.md). Перечисленные ниже модули не означают
собственную реализацию стандартной инфраструктуры: сессии, авторизация,
транспорт и хранение опираются на библиотеки.

Корневой Cargo workspace содержит единственный серверный crate
`clipcascade-server` в `server/`. `Cargo.lock` хранится в Git как lockfile
приложения. `publish = false` исключает случайную публикацию crate в registry.
Библиотечная часть `server/src/lib.rs` экспортирует `recipients`, `routing` и `state`.
`server/src/recipients.rs` выбирает получателей legacy JSON по явному снимку.
`server/src/state.rs` владеет историей входов, соединений и подписок, выполняет
синхронные переходы, строит снимок для selector и возвращает `Deliver`/`Close`.
Live-индекс по пользователю, direct targeted lookup и cached readiness описаны
в [user-routing.md](user-routing.md); снимки больше не обходят весь сервер.
Чистая проверка актуальности эффекта относится к текущему состоянию ядра;
его исполнение принадлежит `delivery.rs` с отдельной границей допуска записи.

Исполняемый код и спецификации Verus находятся в тех же файлах; отдельной
доказанной копии алгоритма нет. Runtime/property-based тесты располагаются
в `server/tests/`. Контракты модулей — [выбор получателей](legacy-recipient-selection.md)
и [переходы состояния](legacy-state-core.md). HTTP-бинарник запускается из
`server/src/main.rs`; `auth`, `config`, `http` принадлежат бинарнику и не входят
в Verus-библиотеку. Он вызывает те же `Core::register_login`, `revoke_login`
и `revoke_user`, что проверяются Verus; условной подмены тел нет.

Области внутри crate и их текущий статус:

| Область | Ответственность и статус |
| --- | --- |
| `config` | env-параметры и приватный bootstrap-файл, реализовано |
| `auth` | backend axum-login, Argon2, роли, SQLite, owner-задача и связь входов с Core, реализовано |
| `http` | HTTP-маршруты, HTML, CSRF/form-адаптер, библиотечные сессии, реализовано |
| `server/migrations/` | SQLite-схема пользователей и credential version, исполняется SQLx |
| `server/assets/` | браузерная форма: js-sha3 и небольшой login adapter |
| `stomp` | bounded byte framing/encoding и версии 1.0/1.1/1.2 |
| `websocket` | handshake, STOMP-команды JSON/CCB1, capabilities, heartbeat и destinations |
| `legacy` | JSON envelope и нормализация внешних размеров |
| `ccb1` | ограниченный разбор envelope, пересылка исходных opaque bytes |
| `routing` | реальные чистые правила targeted JSON/CCB1/discovery с Verus |
| `delivery` | ограниченные writer-очереди, effects, admission gate и cleanup |

CCB1/capabilities/recipient updates реализованы; [wire-контракт](p2s-extensions.md).
`routing` и расширенный `state` входят в proof target; JSON/CCB1/STOMP codecs,
auth и writer — нет. Admission update проверяет revision, установку подписки,
Core token и сроки авторизации всех перечисленных peers.

Пустые модули и фиктивные тесты не создаются. Rust unit-тесты размещаются рядом
с кодом; внутренние интеграционные тесты — в `server/tests/`. HTTP/auth-сценарии
рядом с модулями бинарника проверяют реальный backend и композицию middleware.
Границы отзыва, хранение и endpoints описаны в [http-auth.md](http-auth.md).

`tests/contract/` — единая спецификация наблюдаемого поведения. Она использует
независимый клиент `tests/support/client.py` и fixtures из
`tests/support/fixtures.py`, подключённые через `tests/conftest.py`.
`tests/harness/` проверяет клиент отдельно, без работающего сервера.
Pytest discovery ограничен `tests/contract` и `tests/harness`, поэтому исходники
upstream и внутренние Rust-тесты не попадают в Python-набор.

`tools/` содержит управление эталоном и стендом. В сценариях нет адаптации
под Java или Rust. `run_reference.py --http-only` и `run_rust.py --http-only`
поднимают одноразовые экземпляры и выбирают один `tests/contract -m http`;
`--suite legacy` выбирает общий сетевой legacy-поднабор, `--suite all`
запускает полный общий Java/Rust-набор. `--suite extended` выбирает новые сетевые случаи. `--suite regressions` отдельно воспроизводит
случаи ошибок Java negotiation/старых версий STOMP, discovery readiness и CCB1 envelope и проверяет правильное поведение Rust. Тот же HTTP-контракт можно
вызывать по URL через pytest. WebSocket-тесты этим subset не запускаются.

`tools/verify_verus.py` устанавливает закреплённый Verus и проверяет библиотечный
crate. Версии, targets и SHA-256 архивов — в `tools/verus-toolchain.json`,
Rust закреплён в `rust-toolchain.toml`, зависимости — в Cargo manifest/lockfile.
Инструменты скачиваются в исключённый из Git `target/verus/`.
`tools/check_verus_mutations.py` проверяет ошибки soundness/completeness
в удаляемых временных копиях; `check_state_mutations.py` проверяет пять ошибок
переходов. Копируется настоящий пакет `server/`, включая compile-time migrations
и assets; runtime witnesses не используют упрощённую копию ядра. Логи сохраняются
в `reports/`.
Команды, свойства и доверенные границы — в [verification.md](verification.md).

`reference/java/upstream/` — оригинальные исходники как Git submodule;
`reference/java/manifest.json` — независимые привязки исходников и бинарника;
`reference/java/artifacts/` — локальные проверенные бинарники, исключённые из Git.
Submodule нельзя редактировать при разработке Rust-сервера. Обновление эталона
требует отдельного решения, новых проверок и явного изменения закреплений.

`reports/`, `target/`, `.venv/`, caches, `.env*`, локальные runtime-данные и БД
исключены из Git. Корневой репозиторий локальный; удалённый origin не требуется.
