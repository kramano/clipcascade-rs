# Структура и границы

Архитектурное направление и выбранные/открытые библиотеки описаны в
[architecture.md](architecture.md), развитие тестов — в
[testing-strategy.md](testing-strategy.md). Перечисленные ниже модули не означают
собственную реализацию стандартной инфраструктуры: сессии, авторизация,
транспорт и хранение опираются на библиотеки.

Корневой Cargo workspace содержит единственный серверный crate
`clipcascade-server` в `server/`. `Cargo.lock` хранится в Git как lockfile
приложения. `publish = false` исключает случайную публикацию crate в registry.
Библиотечная часть `server/src/lib.rs` экспортирует `recipients` и `state`.
`server/src/recipients.rs` выбирает получателей legacy JSON по явному снимку.
`server/src/state.rs` владеет историей входов, соединений и подписок, выполняет
синхронные переходы, строит снимок для selector и возвращает `Deliver`/`Close`.
Чистая проверка актуальности эффекта относится к текущему состоянию ядра;
его исполнение принадлежит будущему адаптеру.

Исполняемый код и спецификации Verus находятся в тех же файлах; отдельной
доказанной копии алгоритма нет. Runtime/property-based тесты располагаются
в `server/tests/`. Контракты модулей — [выбор получателей](legacy-recipient-selection.md)
и [переходы состояния](legacy-state-core.md). Бинарник ещё не запускает HTTP/WebSocket.

Будущие области внутри этого crate (создаются вместе с реализацией):

| Область | Ответственность |
| --- | --- |
| `config` | параметры и проверка конфигурации |
| `auth` | аутентификация, CSRF, роли, жизненный цикл сессий |
| `http` | маршруты HTTP и переход к WebSocket |
| `stomp` | framing, протокол и разрешённые destinations |
| `relay` | доставка, изоляция пользователей, capabilities, CCB1 |
| `storage` | пользователи и хранение данных |

Пустые модули и фиктивные тесты не создаются. Rust unit-тесты размещаются рядом
с кодом; внутренние интеграционные тесты — в `server/tests/`.

`tests/contract/` — единая спецификация наблюдаемого поведения. Она использует
независимый клиент `tests/support/client.py` и fixtures из
`tests/support/fixtures.py`, подключённые через `tests/conftest.py`.
`tests/harness/` проверяет клиент отдельно, без работающего сервера.
Pytest discovery ограничен `tests/contract` и `tests/harness`, поэтому исходники
upstream и внутренние Rust-тесты не попадают в Python-набор.

`tools/` содержит управление эталоном и стендом. В сценариях нет адаптации
под Java или Rust; будущий Rust-адаптер запуска относится сюда, а контракт
уже можно вызывать по URL через pytest.

`tools/verify_verus.py` устанавливает закреплённый Verus и проверяет библиотечный
crate. Версии, targets и SHA-256 архивов — в `tools/verus-toolchain.json`,
Rust закреплён в `rust-toolchain.toml`, зависимости — в Cargo manifest/lockfile.
Инструменты скачиваются в исключённый из Git `target/verus/`.
`tools/check_verus_mutations.py` проверяет ошибки soundness/completeness
в удаляемых временных копиях; логи сохраняются в `reports/`.
Команды, свойства и доверенные границы — в [verification.md](verification.md).

`reference/java/upstream/` — оригинальные исходники как Git submodule;
`reference/java/manifest.json` — независимые привязки исходников и бинарника;
`reference/java/artifacts/` — локальные проверенные бинарники, исключённые из Git.
Submodule нельзя редактировать при разработке Rust-сервера. Обновление эталона
требует отдельного решения, новых проверок и явного изменения закреплений.

`reports/`, `target/`, `.venv/`, caches, `.env*`, локальные runtime-данные и БД
исключены из Git. Корневой репозиторий локальный; удалённый origin не требуется.
