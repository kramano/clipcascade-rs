# Rust ClipCascade

Репозиторий подготовлен для реализации ClipCascade Server на Rust. Сейчас здесь
компилируемый каркас одного crate, общий внешний контракт и изолированный стенд
Java-эталона. **Rust-сервер ещё не реализован:** `cargo run -p clipcascade-server`
печатает пояснение и завершается с кодом 1, не открывая порт.

## Карта проекта

```text
Cargo.toml, Cargo.lock       Rust workspace
AGENTS.md                   правила работы и выбор проектных skills
.agents/skills/             перенос Java, Verus, HTML-объяснение diff
server/
  Cargo.toml
  src/main.rs               минимальная точка входа
  tests/                    будущие внутренние интеграционные Rust-тесты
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
docs/
  structure.md              границы компонентов и будущие области crate
  compatibility.md          профиль, покрытие и ограничения контракта
  testing-strategy.md        pytest/Hypothesis, proptest, fuzzing и replay
  architecture.md            план Rust-сервера, стек и открытые решения
  verification.md            план локальных доказательств и проверки модели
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
не устанавливает Verus и не означает, что сервер или доказательства реализованы.

## Установка и проверка каркаса

Команды выполняются из корня репозитория. Нужны Rust 1.85+ с Cargo/rustfmt,
Python 3.9+ (предпочтительно 3.11+ с OpenSSL), Git и Java 21+ для эталона.
Docker не требуется. Rust-каркас не имеет внешних crate-зависимостей.

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements-test.txt
cargo check --workspace --locked
cargo fmt --all -- --check
```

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
профилем на одноразовой БД и создайте тестового администратора. Текущий каркас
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

Rust unit-тесты будут рядом с реализацией, внутренние интеграционные —
в `server/tests/`. Общие Python-сценарии не импортируют сервер и не читают БД.
Подробности: [структура](docs/structure.md), [правила совместимости](docs/compatibility.md),
[стратегия тестирования](docs/testing-strategy.md) и [архитектура/стек](docs/architecture.md).
В частности, запрещённый STOMP destination не обязан вызывать `ERROR`/закрытие
сокета: проверяется отсутствие доступа к чужой очереди. Отрицательные проверки
доставки ограничены окном наблюдения 0.5 s и не исключают любую позднюю доставку.

## Зафиксированное направление разработки

Общие тесты развиваются на Python + pytest + Hypothesis с независимой моделью
протокола и воспроизводимыми сценариями. Внутри Rust выбраны proptest и cargo-fuzz.
Сейчас существуют только исходные 22 контрактных и 4 проверки клиента;
property-based проверки, fuzzing и JSON replay ещё не реализованы.

Добавлен [план формальной верификации](docs/verification.md): начать с Verus
для реальной функции выбора получателей, затем доказать инварианты переходов
состояния ядра. Kani, TLA+/TLC и Loom остаются вариантами по необходимости.
Доказательства пока не запускались.

Для сервера выбран курс на Axum/Tokio, tower-sessions + axum-login, SQLx/SQLite,
Serde, Bytes и tracing. Конкретные совместимые версии ещё не подобраны; каркас
пока не содержит этих зависимостей. Готовый STOMP-кодек выбирается после проверки
1.0/1.1/1.2 и бинарных кадров, CSRF-библиотека — после проверки форм и заголовков.
Собственными остаются правила ClipCascade, адаптация контракта и координация
сессий/соединений. Планируется ядро переходов состояния без сетевого I/O и
ограниченные очереди соединений; обещаний выигрыша производительности пока нет.

## Проверенный результат подготовки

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
