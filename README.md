# Rust ClipCascade

В библиотечной части Rust crate реализованы синхронное состояние legacy JSON P2S
и выбор получателей: входы, соединения, поколения, подписки, отзыв и эффекты
Deliver/Close. Обычная сборка и Verus используют одни исполняемые тела;
runtime/property-based тесты сравнивают переходы с независимой моделью.
Сохранены общий внешний контракт
и изолированный стенд Java-эталона. **Сетевой Rust-сервер ещё не реализован:** `cargo run -p clipcascade-server`
печатает пояснение и завершается с кодом 1, не открывая порт.

## Карта проекта

```text
Cargo.toml, Cargo.lock       Rust workspace
rust-toolchain.toml          закреплённый Rust для сборки и Verus
AGENTS.md                   правила работы и выбор проектных skills
.agents/skills/             перенос Java, Verus, HTML-объяснение diff
server/
  Cargo.toml
  src/main.rs               минимальная точка входа
  src/lib.rs                библиотечная часть
  src/recipients.rs          выбор получателей и спецификации Verus
  src/state.rs               состояние, переходы, эффекты и спецификации Verus
  tests/recipients.rs        runtime- и property-based проверки selector
  tests/state.rs             сценарии и независимая модель последовательностей
tests/
  contract/                 общие внешние сценарии Java/Rust (22 проверки)
  support/                  независимый HTTP/STOMP-клиент и fixtures
  harness/                  проверки самого клиента (4 проверки)
  conftest.py               регистрация общего pytest-плагина
reference/java/
  manifest.json             upstream, source commit, release, URL и SHA-256 JAR
  upstream/                 неизменённый Git submodule на закреплённом commit
  artifacts/                локальный JAR, исключённый из Git
tools/
  fetch_reference.py        получение и проверка JAR
  reference.py              чтение manifest и проверка SHA-256
  run_reference.py          временный Java-стенд и запуск общих проверок
  verify_verus.py           установка закреплённого Verus и проверка библиотеки
  check_verus_mutations.py  две изолированные негативные проверки selector
  check_state_mutations.py  пять изолированных негативных проверок состояния
  verus-toolchain.json       версии, targets и SHA-256 инструментов
docs/
  structure.md              границы компонентов и будущие области crate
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
Docker не требуется. Rust-зависимости `vstd` и `proptest` закреплены в Cargo;
сетевые библиотеки пока не подключены.

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements-test.txt
python3 tools/verify_verus.py --install
cargo check --workspace --locked
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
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
портом и отдельной временной БД, ждёт `/health`, затем выполняет все 26 проверок.
При необходимости путь к тому же закреплённому JAR задаётся через `--jar PATH`.
Процесс останавливается в `finally`, временные данные удаляются. Каждый запуск
сохраняет `java-server.log`, `java.xml` и `java-reference.json` в новом каталоге
`reports/java-*/`; предыдущие результаты остаются на месте. JSON содержит SHA-256,
release, source commit, Java version, URL стенда, профиль, настройки запуска и
код завершения pytest. Пароль в metadata не записывается.

Профиль: P2S, встроенный брокер, сессии в памяти, 1 MiB, signup выключен.
Runner использует только свой одноразовый экземпляр, не рабочие серверы.

## Те же сценарии по URL будущего Rust-сервера

Когда Rust-сервер будет реализован, отдельно запустите его с согласованным
профилем на одноразовой БД и создайте тестового администратора. Текущий бинарник
этого ещё не делает. Затем выполните общий контракт:

```sh
export CC_TEST_ADMIN_PASSWORD='password-of-disposable-test-admin'
.venv/bin/python -m pytest tests/contract --base-url http://127.0.0.1:8081 \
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

Внутренние Rust-проверки находятся в `server/tests/recipients.rs` и
`server/tests/state.rs`; модель последовательностей не вызывает selector.
Общие Python-сценарии не импортируют сервер и не читают БД.
Подробности: [структура](docs/structure.md), [правила совместимости](docs/compatibility.md),
[стратегия тестирования](docs/testing-strategy.md) и [архитектура/стек](docs/architecture.md).
В частности, запрещённый STOMP destination не обязан вызывать `ERROR`/закрытие
сокета: проверяется отсутствие доступа к чужой очереди. Отрицательные проверки
доставки ограничены окном наблюдения 0.5 s и не исключают любую позднюю доставку.

## Зафиксированное направление разработки

Общие тесты развиваются на Python + pytest + Hypothesis с независимой моделью
протокола и воспроизводимыми сценариями. Внутри Rust выбраны proptest и cargo-fuzz.
Существуют исходные 22 контрактных и 4 проверки клиента, а также 9 конкретных
Rust-сценариев selector и 4 property-based проверки по 512 случаев, а также
6 сценариев переходов и 256 генерируемых последовательностей команд. Внешние Hypothesis
проверки, fuzzing и JSON replay ещё не реализованы.

В Verus доказаны soundness, completeness и отсутствие дубликатов при уникальных
входных ID для реального выбора получателей legacy JSON. Проверены начальное
состояние, сохранение инвариантов переходами, построение снимка, устаревшие
поколения и актуальность эффектов после отзыва. Следующие этапы — HTTP/auth,
затем STOMP; Kani, TLA+/TLC и Loom остаются вариантами
по необходимости. Подробности — в [документе верификации](docs/verification.md).

Для сервера выбран курс на Axum/Tokio, tower-sessions + axum-login, SQLx/SQLite,
Serde, Bytes и tracing. Конкретные совместимые версии ещё не подобраны; crate
пока не содержит этих зависимостей. Готовый STOMP-кодек выбирается после проверки
1.0/1.1/1.2 и бинарных кадров, CSRF-библиотека — после проверки форм и заголовков.
Собственными остаются правила ClipCascade, адаптация контракта и координация
сессий/соединений. Ядро уже не выполняет сетевой I/O; ограниченные очереди
соединений ещё предстоит реализовать. Обещаний выигрыша производительности нет.

## Проверенный результат подготовки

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
