# Независимое review HTTP/auth, 5 декабря 2026

Область: весь diff HTTP/auth-этапа, включая Cargo/lockfile, конфигурацию,
миграцию, браузерные assets, runner, общие тесты и документацию.
WebSocket/STOMP, writer и расширение административного API не входят.

## Исходные ревизии и метод

- Base/main: `784da3ecb7521ffc0151ea0cb298c1c14f6bfe99`.
- Исходная вершина: `00916a37ace38516be9c0857542837bbce1cb139`.
- Исходная ветка `codex/http-auth-sessions` была чистой.
- Проверенные исходные коммиты: `80fa3f1d6a9757fb150a10f24bca9255d5e3a988`,
  `d056cebe5fdf8f7c77ef05daa125bbd2ec36b6ba`,
  `00916a37ace38516be9c0857542837bbce1cb139`.
- Java source: `2f027d88b2a6b4f77d2b100840072df17343d3d8`;
  JAR v3.5.1 с SHA-256
  `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
  Это независимые pins, воспроизводимая сборка JAR из source не заявляется.

Изучены реальные пути HTTP → axum-login → backend → SQLite/Core и исходники
закреплённых библиотек сессий. Конкуренция проверяется барьерами и настоящими
Router/SQLite-путями, без случайных sleep. Общие API expectations проверены
на одноразовом Java. Исходные findings сохранены до правок в
`reports/http-auth-review/initial-findings.md`.

## Первоначальные findings и исправления

Замечания исходного review оценивались как P2 относительно принятого HTTP-контракта.
Для первых трёх строк доказаны расхождения с выбранным поведением Java;
совпадение с эталоном само по себе не доказывает правильность этого поведения.
Замечания к runners подтверждены независимо от Java. Последующая проверка
правильности эталона и исправление перенесённого дефекта описаны ниже.

| Место в исходной вершине | Условие и последствия | Исправление и регрессия |
| --- | --- | --- |
| `server/src/http.rs:223–234` | Имя с краевыми Java trim-символами не входило; пропущенные/повторные поля формы давали 422 вместо Java redirect. Пять новых случаев упали на прежнем Rust. | Первое значение поля, пустое значение при отсутствии, Java trim только username. Пять общих HTTP cases; Java подтвердил все ожидания. |
| `server/src/http.rs:347–363,410–464` | `newPassword: null` и отсутствующий/null delete username давали пустой 400 вместо предусмотренного текста; эффект отсутствовал, но error contract различался. | Option-поля с явным invalid backend input. Четыре общих HTTP cases проверяют ответ и сохранность доступа/credentials. Админский target остаётся `Some`, в self-update не превращается. |
| `server/src/auth.rs:145–151,588–600` | Lowercase reservation позволял создать `Straße`/`STRASSE`, `σ`/`ς` как разные аккаунты; Java IgnoreCase/UPPER отклоняет второй. | Uppercase keys при загрузке и создании; ключ вычисляется один раз. Два общих HTTP cases и Rust-проверка до/после рестарта/удаления. До fix Rust unit воспроизвёл `Applied != Invalid`. |
| `tools/run_reference.py:76–88` | Успех pytest возвращался до оценки shutdown: crash/forced kill могли дать runner exit 0. | Проверка состояния до остановки, exit code, forced kill и metadata. JVM SIGTERM 143 допустим только после собственной штатной остановки живого процесса. |
| `tools/run_reference.py`, `tools/check_http_lifecycle.py` | SIGTERM родительского job обходил finally и оставлял дочерний процесс/временные данные. | Обработчик сигнала вызывает раскрутку finally; тест с настоящим дочерним процессом проверяет reaping и удаление каталога. |
| Оба contract runners | Pytest exit 0 с skipped/xfail либо inherited `PYTEST_ADDOPTS=-k …` мог обозначать неполный набор как успешный. | Непустой JUnit без skipped/error/failure; `PYTEST_ADDOPTS` исключён из test environment. Общий helper и 15 runner/harness regressions. Четыре регрессии воспроизвели ложный успех исходных runners. |

Старые assertions не ослаблены, ветвлений по Java/Rust и чтения БД в общем
контракте нет. Создание/cleanup пользователей выполняются через HTTP API.
Marker исключает ровно 11 WebSocket-сценариев; deselection не является skip.

## Проверенные границы

- Снимок credentials содержит неизменяемый account ID и версию. После проверки
  Argon2 владелец повторно проверяет их перед регистрацией настоящего Core login.
  Старый результат после password change/delete не создаёт вход.
- Durable SQL commit, registry update и Core revoke сериализованы владельцем;
  между ними нет приёма следующей команды. Ошибка SQL не отзывает входы.
  Новый тест удерживает SQLite writer lock, отменяет reply уже принятой mutation,
  освобождает lock и проверяет отзыв двух входов и durable пароль после reopen.
- Запоздалый session snapshot может быть сохранён библиотекой, но не возвращает
  права: следующий request проверяет LoginId в Core. Mutation повторно проверяет
  actor внутри владельца. Два новых Router-теста фиксируют конкурентные login
  одной cookie и новый login после logout; старая cookie остаётся недействительной.
- Текущие enabled/role читаются из registry. API изменения role/enabled в этот
  этап не входит; внешнее редактирование SQLite не поддерживается.
- Сессии, auth, CSRF и crypto действительно библиотечные. SQL logging отключён;
  Debug User не раскрывает credential. Тело HTTP ограничено 64 KiB, Argon2 —
  четырьмя одновременно исполняемыми работами; owner mailbox — 128 команд.
- `state.rs`/`recipients.rs` совпадают с base; бинарник вызывает те же тела Core,
  которые проверяет `server/src/lib.rs` через Verus. Условной подмены нет.
  Проверка не доказывает async/SQL/network-систему целиком.

Новые самостоятельные локальные коммиты: `bbe0a7b` (Unicode/cancellation),
`d5acdbe` (form/error contract), `6b0ca9f` (runners/cleanup),
`41f6ce0` (конкурентные Router-тесты).

## Воспроизведение

```sh
cargo check --workspace --locked
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
.venv/bin/python -m pytest tests/harness -q
node tools/check_login_asset.cjs
.venv/bin/python tools/run_reference.py --http-only
.venv/bin/python tools/run_rust.py --http-only
.venv/bin/python tools/check_http_lifecycle.py
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
```

Для живых стендов требуется разрешение sandbox на локальный listen.
Первые попытки без него завершались `Operation not permitted` до запуска сервера;
это не проходившие тесты. В Python 3.9 окружении есть предупреждение
urllib3/LibreSSL; результаты HTTP подтверждены ответами и JUnit, а не подавлением
предупреждения.

## Ограничения

Review и тесты не являются доказательством всей асинхронной системы. В текущем
профиле нет общего session capacity/rate limiting, история Core не компактизуется;
эти существующие ограничения описаны в [http-auth.md](http-auth.md).
Не заявляются WebSocket/STOMP/writer, полный admin API, постоянные сессии,
распределённый отзыв или GUI/E2E штатных клиентов. Наблюдённый Java 500 при
отсутствующем register-user role не копировался: ошибочные JSON остаются 400.

## Фактические результаты и локальное слияние

Исправления runtime и общие HTTP-тесты завершены в `6b0ca9f`, дополнительные
Router-тесты — в `41f6ce05547bf51465c1078af4e08b5492ca1888`. Далее меняется только
документация. Отдельный финальный прогон чистой вершины и состояние после merge
фиксируются в `reports/http-auth-review/final.json`, чтобы сохранить полный SHA
итогового документационного коммита без самоссылки.

| Проверка | Фактический результат |
| --- | --- |
| Cargo check/build с `--workspace --locked` | exit 0 |
| Cargo test с `--workspace --locked` | **39 passed**: 13 selector, 7 state, 12 auth, 7 Router; 0 failed/ignored |
| Cargo fmt `--all -- --check` | exit 0 |
| Cargo clippy `--workspace --all-targets --locked -- -D warnings` | exit 0, без предупреждений |
| Java HTTP | **51 passed, 11 deselected**, 0 skipped; `reports/java-buw_btm_/java.xml`; штатный SIGTERM exit 143 |
| Rust HTTP | **51 passed, 11 deselected**, 0 skipped; `reports/rust-http-07nschth/rust.xml`; штатный exit 0 |
| Lifecycle | **5 passed**, включая 10-секундный drain зависшего body |
| Harness | **19 passed**, включая 15 новых runner-регрессий |
| Браузерный SHA3 | **3 независимых вектора** |
| Verus | **66 verified, 0 errors**, exit 0; `reports/verus-final-41f6ce0.log` |
| Selector mutations | **2/2**; `reports/verus-mutations-n3hjg0__/summary.json` |
| State mutations | **5/5**; `reports/state-mutations-kx4i9pcr/summary.json` |

Оба mutation baseline — 66/0. Все семь runtime witnesses завершились с exit 0;
каждая намеренная ошибка отвергнута нужным proof-обязательством с exit 1,
65 verified / 1 error. Контроль неизменности production sources прошёл.
Property-based наборы выполнены полностью: selector — четыре свойства по
512 случаев, state — 256 последовательностей, auth — 128 последовательностей.
Полные Cargo/harness/lifecycle/SHA3 логи — `reports/http-auth-review/`.

Условия локального merge: все обязательные проверки успешны, чистое дерево,
неизменный Java reference, отсутствие чужого активного writer, исходная main
является предком проверенной вершины. Используется `git merge --ff-only`;
push, удаление веток и переписывание истории не выполняются. Фактические main
до/после, ancestry всех коммитов, чистота и сохранность reference записываются
после слияния в указанный `final.json`.

## Уточнение: ошибки Java не являются контрактом

После замечания пользователя пересмотрена трактовка findings. Изменения form
semantics, текста error-response и Unicode reservation обеспечивали соответствие
выбранному контракту; одно это не доказывает, что Java-поведение правильно.
Ошибки runners независимы от эталона. Java 500 при отсутствии register-user role
уже сознательно не воспроизводился в Rust.

Обнаружен и воспроизведён настоящий дефект сочетания Java-правил: регистрация
допускает `"\tprobe_user"`, `"probe_user\t"`, `"\u0000probe_user"`, а login удаляет
краевые U+0000..U+0020. Java и прежняя Rust-версия возвращали при регистрации 200,
затем с точным созданным username и правильным паролем — `302 /login?error`.
Это нарушает независимое требование: успешно созданная enabled-учётная запись
должна быть доступна по собственному имени и паролю. Наблюдения обоих серверов:
`reports/java-reference-policy/probe-results.json`; исходный Rust binary SHA-256
`00fef3dc1d994f33e175e072f11b774d21b1bec1dd7f77e7b7b8a7811bc39ce7`.

Rust намеренно отклоняет при регистрации и bootstrap имена, которые изменит
нормализация login. Валидация и login используют один helper. Молчаливое
переименование аккаунтов не выполняется; внутренние символы и допустимые
Unicode-имена сохраняются. Общие 51 HTTP case не изменены: дефект Java отдельно
зафиксирован, правильное поведение покрыто дополнительными Rust-регрессиями,
без веток по языку и без исправления reference.

До fix два теста воспроизвели принятие недоступных имён при регистрации и
bootstrap: `reports/http-auth-canonical-usernames/red-rust.log`. Регрессии
проверяют отказ без создания/резервирования аккаунта, возможность последующего
корректного bootstrap и регистрацию/вход с точной identity для допустимых имён,
включая NBSP, EM SPACE, кириллицу, emoji и tab внутри имени.

Правило закреплено в AGENTS.md и [compatibility.md](compatibility.md).
Автоматическая миграция ранее созданных недоступных имён в существующих БД
не выполняется. Проверки исправления и его локального merge сохраняются отдельно
в `reports/java-reference-policy/final.json`; предыдущий `final.json` выше
остаётся историческим результатом первоначального review.
