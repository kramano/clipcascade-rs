# Rust ClipCascade

## Лицензия и происхождение

Проект распространяется под **GNU GPL версии 3, только эта версия**
(`GPL-3.0-only`); полный текст — [LICENSE](LICENSE).
Copyright (C) 2026 Rust ClipCascade contributors.

Это отдельный Rust-порт сервера [ClipCascade](https://github.com/Sathvik-Rao/ClipCascade)
автора Sathvik Rao Poladi, исходный проект также распространяется под GPLv3.
Перенос и изменения выполнены в ноябре–декабре 2026 года: Rust-реализация,
Verus-спецификации, совместимые сетевые адаптеры, тесты и инструменты измерения.
Это не официальный релиз upstream. Закреплённый Java-эталон сохраняется отдельно
и не изменяется. Происхождение и отдельные лицензии сторонних файлов описаны в
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Исходный пакет сервера имеет собственный [README](server/README.md), копию GPLv3
и уведомления для включённых assets. Публикация на crates.io пока отключена
через `publish = false`; наличие локального `.crate` не означает опубликованный релиз.

В библиотечной части Rust crate реализованы синхронное состояние legacy JSON P2S
и выбор получателей: входы, соединения, поколения, подписки, отзыв и эффекты
Deliver/Close. Обычная сборка и Verus используют одни исполняемые тела;
runtime/property-based тесты сравнивают переходы с независимой моделью.
Работает HTTP-сервер с SQLite-пользователями, библиотечными сессиями в памяти,
login/CSRF, ролями, минимальными admin-операциями и отзывом HTTP-входов через Core.
Сохранены общий внешний контракт и изолированные стенды Java/Rust.
**Реализованы HTTP, legacy/targeted JSON и CCB1 WebSocket/STOMP в `p2s-memory-sessions`.**
[Сетевой контракт](docs/legacy-websocket.md), [бюджеты и отзыв](docs/legacy-delivery-internals.md),
[эксперимент с кодеками](docs/stomp-codec-evaluation.md),
[фактические проверки](docs/legacy-websocket-results.md).
Capabilities, discovery и recipient updates работают через тот же Core и bounded writer.
[Контракт расширений](docs/p2s-extensions.md), [проверки сети](docs/p2s-network-results.md),
[доказательства](docs/p2s-verification.md), [полный отчёт этапа](docs/p2s-validation.md).
[Независимое review и повторные проверки](docs/p2s-review.md).
P2P, persistent sessions и production readiness остаются вне этапа.
Endpoints, конфигурация, версии и конкурентные границы —
[HTTP/auth](docs/http-auth.md). Независимое review, исправления и повторные проверки —
[отчёт review](docs/http-auth-review.md). Ошибки Java не считаются требованиями:
регистрация Rust отклоняет имена, с которыми затем невозможно войти;
намеренное отклонение и его проверки описаны в отчёте.

## Карта проекта

```text
Cargo.toml, Cargo.lock       Rust workspace
rust-toolchain.toml          закреплённый Rust для сборки и Verus
AGENTS.md                   правила работы и выбор проектных skills
.agents/skills/             перенос Java, Verus, HTML-объяснение diff
server/
  Cargo.toml
  src/main.rs               запуск HTTP и завершение процесса
  src/lib.rs                проверяемое синхронное ядро
  src/config.rs             env-конфигурация и приватный bootstrap-файл
  src/auth.rs               SQLite/Argon2, роли, сессии и owner-задача Core
  src/http.rs               HTTP, HTML, CSRF/form и библиотечные middleware
  src/stomp.rs              bounded byte codec STOMP 1.0/1.1/1.2
  src/websocket.rs          авторизованный протокольный адаптер
  src/legacy.rs             JSON envelope и wire-нормализация
  src/ccb1.rs               bounded CCB1 envelope; payload остаётся opaque bytes
  src/routing.rs            адресная политика и discovery, реальные тела с Verus
  src/delivery.rs           writer-очереди, budgets и transport admission
  migrations/               SQLite-схема пользователей и credential version
  assets/                   браузерный login и js-sha3 с MIT attribution
  src/recipients.rs          выбор получателей и спецификации Verus
  src/state.rs               состояние, переходы, эффекты и спецификации Verus
  tests/recipients.rs        runtime- и property-based проверки selector
  tests/state.rs             сценарии и независимая модель последовательностей
  tests/extensions.rs        независимая модель capabilities/snapshots/targets
tests/
  contract/                 общий HTTP, legacy STOMP и расширенный P2S контракт
  regressions/              negotiation и правила старых версий STOMP при дефектах Java
  support/                  независимый HTTP/STOMP-клиент и fixtures
  harness/                  независимые проверки клиента, выбора subsets и runners
  conftest.py               регистрация общего pytest-плагина
reference/java/
  manifest.json             upstream, source commit, release, URL и SHA-256 JAR
  upstream/                 неизменённый Git submodule на закреплённом commit
  artifacts/                локальный JAR, исключённый из Git
tools/
  fetch_reference.py        получение и проверка JAR
  reference.py              чтение manifest и проверка SHA-256
  run_reference.py          временный Java-стенд и запуск общих проверок
  run_rust.py               временный Rust-стенд и выбор http/legacy/extended/all/regressions
  check_http_lifecycle.py   bootstrap, HTTP drain и shutdown активных/pre-CONNECT сокетов
  check_login_asset.cjs     независимые SHA3-векторы браузерного asset
  verify_verus.py           установка закреплённого Verus и проверка библиотеки
  check_verus_mutations.py  две изолированные негативные проверки selector
  check_state_mutations.py  пять изолированных негативных проверок состояния
  check_extended_mutations.py  негативные проверки новых свойств
  verus-toolchain.json       версии, targets и SHA-256 инструментов
docs/
  structure.md              границы компонентов и будущие области crate
  http-auth.md              HTTP-контракт, bootstrap, сессии и границы отзыва
  compatibility.md          профиль, покрытие и ограничения контракта
  testing-strategy.md        pytest/Hypothesis, proptest, fuzzing и replay
  architecture.md            план Rust-сервера, стек и открытые решения
  verification.md            доказательства, команды, границы и дальнейший план
  legacy-recipient-selection.md правила Java и контракт снимка состояния
  legacy-state-core.md        команды, идентичности и доверенные границы ядра
reports/                    локальные логи, JUnit и идентичность эталона
```

## Проектные skills

Инструкции лежат в `.agents/skills/`, выбор по задаче описан в
[AGENTS.md](AGENTS.md). Они используют документы и команды этого репозитория:

- [port-from-java](.agents/skills/port-from-java/SKILL.md) — перенос поведения
  с сохранением Java-эталона и общего HTTP/WebSocket/STOMP-контракта.
- [verus-verification](.agents/skills/verus-verification/SKILL.md) — доказательства
  реального кода ядра, полнота спецификаций и явные доверенные границы.
- [explain-diff-html](.agents/skills/explain-diff-html/SKILL.md) — по запросу
  автономная HTML-страница с контекстом, схемами, разбором кода и квизом.
  Сгенерированные объяснения по умолчанию сохраняются вне checkout в `/tmp/`.

Примеры запросов:

```text
Используй $port-from-java для переноса /health с проверкой общего контракта.
Используй $verus-verification для первого доказательства выбора получателей.
Используй $explain-diff-html, чтобы объяснить изменения последнего коммита.
```

Источники и версии адаптируемых skills указаны в их `SKILL.md`, лицензии первых
двух сохранены рядом. Третий skill написан по идее Geoffrey Litt. Наличие skill
не устанавливает Verus; установка и проверки выполняются явными командами ниже.

## Установка и проверка Rust-ядра

Команды выполняются из корня репозитория. Нужны rustup и закреплённый Rust 1.100.0,
Python 3.9+ (предпочтительно 3.11+ с OpenSSL), Git и Java 21+ для эталона.
Docker не требуется. Rust-зависимости, включая сетевые библиотеки, закреплены
в Cargo manifest/lockfile. Для проверки браузерного SHA3-asset нужен Node.js.

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements-test.txt
python3 tools/verify_verus.py --install
cargo check --workspace --locked
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
node tools/check_login_asset.cjs
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
python3 tools/check_extended_mutations.py
```

`--install` получает официальный архив Verus с проверкой SHA-256 и нужный Rust;
последующий запуск верификатора работает без загрузок. Команды, версии, результаты
и доверенные границы описаны в [verification.md](docs/verification.md).
Доказательства синхронного ядра не являются проверкой HTTP/STOMP-сервера.

## Получение эталона

```sh
git submodule update --init --recursive
.venv/bin/python tools/fetch_reference.py
```

Submodule закреплён на `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
Отдельно закреплён релиз `v3.5.1`, JAR `ClipCascade-Server-JRE_21.jar`,
локально сохраняемый как `reference/java/artifacts/ClipCascade-Server-v3.5.1.jar`.
SHA-256: `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
Воспроизводимость сборки этого JAR из этого commit **не установлена**.

Получение JAR — отдельный явный шаг: файл устанавливается только после проверки
SHA-256. Если файл уже есть, команда проверяет его без повторной загрузки.
Несовпадение checksum завершает команду ошибкой; manifest автоматически не меняется.

## Прогон Java-эталона

```sh
.venv/bin/python tools/run_reference.py
```

Runner повторно проверяет checksum, запускает Java на `127.0.0.1` со свободным
портом и отдельной временной БД, ждёт `/health`, затем выполняет полный текущий
контракт и проверки клиента. Для HTTP-поднабора используйте `--http-only`:
он явно выбирает HTTP cases из `tests/contract`, без WebSocket и harness,
без автоматических skip.
При необходимости путь к тому же закреплённому JAR задаётся через `--jar PATH`.
Процесс останавливается в `finally`, временные данные удаляются. Каждый запуск
сохраняет `java-server.log`, `java.xml` и `java-reference.json` в новом каталоге
`reports/java-*/`; предыдущие результаты остаются на месте. JSON содержит SHA-256,
release, source commit, Java version, URL стенда, профиль, настройки запуска и
код завершения pytest. Пароль в metadata не записывается.

Профиль: P2S, встроенный брокер, сессии в памяти, 1 MiB, signup выключен.
Runner использует только свой одноразовый экземпляр, не рабочие серверы.

## Один HTTP-поднабор на Java и Rust

```sh
.venv/bin/python tools/run_reference.py --http-only
.venv/bin/python tools/run_rust.py --http-only
.venv/bin/python tools/check_http_lifecycle.py
```

Обе команды запускают `tests/contract -m http`. Rust runner сначала делает
`cargo build --workspace --locked`, затем создаёт отдельную SQLite и случайный
bootstrap-пароль в файле `0600` внутри приватного временного каталога. Пароль
не попадает в аргументы процесса или reports; pytest получает его через env.
Готовность определяется по `/health`, teardown выполняется через SIGTERM.
Ненулевое завершение сервера и принудительный kill приводят к ошибке runner.
Временные секреты/БД удаляются, отчёты сохраняются в `reports/rust-http-*`.

Полный сетевой контракт, выбор поднабора и отдельные регрессии дефектов Java:

```sh
.venv/bin/python tools/run_reference.py --suite all
.venv/bin/python tools/run_rust.py --suite all
# --suite http|legacy|extended выбирает соответствующий поднабор.
.venv/bin/python tools/run_rust.py --suite regressions
# Java --suite regressions намеренно воспроизводит дефекты reference; это отдельный failing-набор.
```

Для самостоятельного запуска задайте `CLIPCASCADE_BIND`,
`CLIPCASCADE_DATABASE_URL` и, для пустой БД, `CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE`.
Файл содержит точные UTF-8 bytes сырого пароля, включая whitespace; runner
пишет без завершающего newline. Bootstrap создаёт администратора только
в пустой БД, не сбрасывает существующие credentials. Полная конфигурация и
ограничения — в [http-auth.md](docs/http-auth.md).

По URL уже запущенного одноразового сервера используется тот же контракт:

```sh
export CC_TEST_ADMIN_PASSWORD='password-of-disposable-test-admin'
.venv/bin/python -m pytest tests/contract -m http --base-url http://127.0.0.1:8081 \
  --admin-user admin --profile p2s-memory-sessions \
  --junitxml reports/rust.xml
```

Для внешнего одноразового Java-сервера команда такая же — меняются URL и
credentials. Пароль передаётся окружением, не аргументом командной строки.
`--profile` обозначает согласованный профиль, но не конфигурирует чужой процесс.
Отсутствующий `--base-url` приводит к ошибке, а не пропуску контрактных тестов.
Fixtures создают пользователей `contract_*` и удаляют их в teardown; использовать
рабочие пользовательские серверы нельзя.

Проверки тестового клиента не требуют сервера:

```sh
.venv/bin/python -m pytest tests/harness
```

Внутренние Rust-проверки ядра находятся в `server/tests/recipients.rs` и
`server/tests/state.rs`; модель последовательностей не вызывает selector.
Тесты auth и HTTP-композиции находятся рядом с модулями бинарника. Они проверяют
реальные SQLite/backend/middleware и управляемый порядок событий отзыва,
не подменяя доказательство гонки случайными задержками.
Общие Python-сценарии не импортируют сервер и не читают БД.
Подробности: [структура](docs/structure.md), [правила совместимости](docs/compatibility.md),
[стратегия тестирования](docs/testing-strategy.md) и [архитектура/стек](docs/architecture.md).
В частности, запрещённый STOMP destination не обязан вызывать `ERROR`/закрытие
сокета: проверяется отсутствие доступа к чужой очереди. Отрицательные проверки
доставки ограничены окном наблюдения 0.5 s и не исключают любую позднюю доставку.

## Зафиксированное направление разработки

Общие тесты развиваются на Python + pytest + Hypothesis с независимой моделью
протокола и воспроизводимыми сценариями. Внутри Rust выбраны proptest и cargo-fuzz.
Набор включает прежние HTTP/legacy/расширенные WebSocket cases и новые проверки
capabilities, адресации, recipient updates, CCB1 framing/limits. Фактические
количества и команды после независимого review — в [отчёте](docs/p2s-review.md).
Внутренние proptest проверяют независимые модели последовательностей и произвольные
CCB1 bytes. Внешние Hypothesis проверки, cargo-fuzz и JSON replay ещё не реализованы.

Verus проверяет реальные legacy/extended selectors, discovery, переходы Core и
актуальность эффектов. Новые свойства и негативные мутации описаны в
[p2s-verification.md](docs/p2s-verification.md). HTTP/auth, STOMP/CCB1-парсинг,
очереди и writer остаются за границей доказательства; их проверяют сеть и управляемые
interleaving tests. Kani, TLA+/TLC и Loom не запускались.

Для HTTP подключены Tokio 1.54.1, Axum 0.8.9, tower-sessions 0.15.0,
axum-login 0.19.0, SQLx 0.9.1/SQLite и Argon2 0.6.0. Сессии в памяти используют
MokaStore 0.16.0 с библиотечной expiry; CSRF 0.1.4 дополнен form/header-адаптером.
Два готовых STOMP-кодека проверены исполняемым экспериментом; конкретные
дефекты обосновывают собственный bounded version-aware framing adapter.
Собственными остаются правила ClipCascade, wire-адаптация и координация отзыва.
Ядро не выполняет I/O. Auth-владелец ждёт только локальную SQLite, hash-работа
с лимитом concurrency выполняется отдельно. Сетевые writer/очереди ограничены count/bytes; освобождение
истории Core и общий RSS budget остаются отдельными задачами; экономия RAM/CPU не заявляется.

## Проверенный результат подготовки

Актуальные результаты законченного сетевого этапа после review —
[p2s-review.md](docs/p2s-review.md). Ниже сохранена история.

Независимое review 5 декабря: **51/51 HTTP** на Java и Rust, **39 Rust-тестов**,
**19 harness**, **5 lifecycle**, **3 SHA3**, Verus **66/0** и **7/7** мутаций.
Исправления и воспроизведение — [отчёт review](docs/http-auth-review.md).

Первоначальный HTTP-этап, 5 декабря 2026 (до независимого review): общий HTTP subset прошёл на Java — **40 passed,
11 deselected**, `reports/java-80zudbfu/`, включая browser-session cookie.
Отдельный Rust-прогон дал те же
**40 passed, 11 deselected**, `reports/rust-http-7qalfe4j/`, с чистым завершением
сервера. Это результат HTTP-поднабора; WebSocket-сценарии на Rust не запускались.
Финальный Cargo test прошёл **35 тестов**: 20 core, 10 auth, 5 HTTP/router;
check/build/fmt/Clippy — exit 0, Verus — **66/0**, негативные мутации — **7/7**.
Команды, отчёты и границы — в [http-auth.md](docs/http-auth.md)
и [verification.md](docs/verification.md).
Lifecycle smoke прошёл **5 сценариев**, браузерный SHA3-asset — **3 вектора**.

4 декабря 2026: Rust-ядро прошло **20 тестов** (13 selector + 7 state),
Verus — **66 verified, 0 errors** на `aarch64-apple-darwin`, включая `Core::default()`.
Все семь негативных мутаций компилируются, демонстрируют ошибку в runtime
и отвергаются нужными обязательствами Verus.
Это локальная проверка состояния и снимка, без сетевой доставки
и атомарности отзыва относительно writer.
Подробные результаты текущей реализации — в [verification.md](docs/verification.md).

25 ноября 2026: `cargo check --workspace --locked` и `cargo fmt --all -- --check`
прошли на Rust/Cargo 1.97.1; Java-эталон на OpenJDK 25.0.2 дал **26 passed**
(22 контрактных + 4 проверки клиента). Тела сценариев и fixtures сверены с
исходными: assertions сохранены, код HTTP/STOMP-клиента не изменён.
Проверены получение JAR с сервера релизов, SHA-256 и повторное использование
локального файла. Старые отчёты сохранены; новый прогон —
`reports/java-dy6o48rv/` (локальный, исключён из Git).

Существующая `.venv` использует Python 3.9 с LibreSSL 2.8.3: urllib3 выдаёт
`NotOpenSSLWarning`. Это не помешало данному прогону по loopback HTTP;
для нового окружения рекомендуется Python с OpenSSL.
