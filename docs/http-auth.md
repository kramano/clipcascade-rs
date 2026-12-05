# HTTP, аутентификация и сессии

Следующий этап добавил [авторизованный legacy WebSocket/STOMP](legacy-websocket.md),
включая отзыв pre-CONNECT/открытых сокетов и bounded writer. Исторические
результаты HTTP ниже сохранены; текущий прогон — в [сетевом отчёте](legacy-websocket-results.md).

HTTP-этап реализован в бинарнике `clipcascade-server`: Axum/Tokio, SQLite,
аутентификация через `axum-login`, сессии tower-sessions с `MokaStore` и связь
успешных входов с настоящим `Core`. `server/src/lib.rs` по-прежнему содержит
только синхронное ядро и проверяется Verus напрямую. Асинхронные `auth`, `config`
и `http` являются модулями бинарника; альтернативного тела ядра нет.

Первый профиль — **HTTP-поднабор `p2s-memory-sessions`**. Ответ
`/server-mode = {"mode":"P2S"}` сохраняет клиентский контракт режима; он не
означает наличие CCB1 или recipient updates. Legacy WebSocket реализован
отдельным адаптером, указанным выше.
Пользователи сохраняются в SQLite, HTTP-сессии после рестарта не сохраняются.

## Маршруты и наблюдаемые ответы

Все перечисленные GET, кроме `/health`, `/ping`, страниц входа/выхода и двух
JS-assets, требуют аутентификации. Анонимный запрос перенаправляется с `302`
на `/login`. Тела ответов и существенные redirects зафиксированы общими тестами.

| Маршрут | Контракт |
| --- | --- |
| `GET /health`, `GET /ping` | `200 OK` с телом `OK` / `pong` |
| `GET /login` | HTML-форма, анонимная сессия, скрытый `_csrf`; браузерный JS вычисляет SHA3-512 |
| `POST /login` | URL-encoded `username`, `password` (SHA3-512 hex), CSRF; успех — `302 /`, неверный пароль — `302 /login?error` |
| `GET /logout` | HTML-форма подтверждения с `_csrf`; сама страница сессию не отзывает |
| `POST /logout` | CSRF, отзыв одного входа, очистка сессии, `302 /login?logout` |
| `GET /` | Минимальная приватная страница; полной панели управления нет |
| `GET /whoami` | `{"username":"…","role":"USER"}` либо `ADMIN` |
| `GET /validate-session` | `200`, тело `OK` |
| `GET /server-mode` | `{"mode":"P2S"}` |
| `GET /stun-url` | `{"url":""}` для P2S |
| `GET /max-size` | `{"maxsize":1048576}`: bytes при настройке 1 MiB |
| `GET /max-message-size` | `{"maxmessagesize":1}`: MiB, не bytes |
| `GET /csrf-token` | `token`, `headerName: "X-CSRF-TOKEN"`, `parameterName: "_csrf"` |
| `POST /admin/register-user` | Администратор создаёт USER; JSON `username`, `password`, `role`, `enabled`; `200 User registered successfully` |
| `DELETE /admin/delete-user` | Администратор удаляет USER по JSON `username`; `200 User deleted successfully`, отзыв всех входов удалённого пользователя |
| `PUT /update-password` | JSON `newPassword`; смена пароля текущего пользователя и отзыв всех его входов; `200 Password updated successfully` |
| `PUT /admin/update-user-password` | Администратор меняет пароль пользователя: JSON `username`, `newPassword`; тот же ответ и отзыв |

Пароли административных API и `newPassword` передаются в том же клиентском
представлении SHA3-512 hex. В SQLite хранится Argon2id PHC hash этого значения
со случайной солью, созданной библиотекой. Сырой пароль нужен только bootstrap
и форме браузера; импорт прежних BCrypt-хешей не реализован.

Запрет обычному пользователю выполнять административную операцию возвращает
необычный Java-ответ `400 Forbidden`. Создание ADMIN через этот API запрещено
с `400 Role must be user`, удаление администратора — с
`400 admin user cannot be deleted`. Disabled-пользователь не может войти.
Вход учитывает регистр username и удаляет с краёв символы Java `String.trim`
(U+0000..U+0020); повторные form fields используют первое значение. Пропущенные
credentials дают обычный отказ входа. Создание дубликата сравнивает uppercase
имён, включая `Straße`/`STRASSE` и `σ`/`ς`, как Java IgnoreCase/UPPER. Имя удалённого пользователя остаётся зарезервированным до перезапуска,
как в текущем Java-профиле. Это минимальная административная поверхность.

## Сессии и CSRF

Cookie называется `JSESSIONID`, имеет `Path=/`, `HttpOnly` и `SameSite=Lax`. Успешный вход
меняет ID сессии и удаляет прежний CSRF token; повтор старой анонимной cookie
не даёт доступа. Secure настраивается отдельно для TLS, локальный runner
использует обычный loopback HTTP.

Как в Java, live-cookie является browser-session cookie: у неё нет `Max-Age`
и `Expires`. Это отдельно от серверного inactivity TTL. Адаптер использует
библиотечный cookie parser, удаляя browser expiry только у непустой JSESSIONID;
logout removal сохраняет атрибуты удаления cookie.

`axum-tower-sessions-csrf` создаёт, хранит и проверяет токен. Небольшой адаптер
переносит `_csrf` из URL-encoded формы в ожидаемый библиотекой заголовок;
если заголовок уже присутствует, он имеет приоритет. JSON-операции используют
`X-CSRF-TOKEN`. Безопасные GET/HEAD/OPTIONS не создают токен автоматически:
он нужен страницам login/logout и `/csrf-token`; cookieless health/ping/assets
не выделяют новую анонимную сессию. Токен связан с одной сессией. Собственные случайные токены,
подписи или сравнения криптографических значений не реализуются.

Отсутствующий/неверный CSRF для вошедшего пользователя даёт `403` до побочного
эффекта. Для анонимного входа закреплённый Java возвращает `302 /login`;
адаптер воспроизводит это наблюдаемое поведение. После смены пароля или удаления
пользователя первая попытка использовать его отозванную сессию получает
`302 /login?expired`, затем — обычный `302 /login`.

## Граница отзыва и конкурирующие операции

Одна Tokio-задача владеет account registry и `Core`; команды поступают через
ограниченный канал вместимостью 128. База локальная, одна SQLite connection.
Владелец ожидает только свои операции SQLite, не сетевой ответ клиенту и не
вычисление hash. Argon2 выполняется через `spawn_blocking` вне владельца,
с ограничением четырёх одновременных hash/verify операций.

Login сначала получает снимок account с неизменяемым SQLite ID и
`credential_version`, затем проверяет пароль вне очереди. При регистрации
владелец повторно проверяет существование account, `enabled` и текущую версию.
Поэтому успешный результат проверки старого пароля, завершившийся после его
смены, не создаёт нового входа. Новый `AuthEventId` выдаётся только при этом
допуске; ID не оборачиваются. `axum-login` хранит выданный `LoginId`, а загрузка
principal заново проходит через registry и действительность записи Core.

Смена пароля и удаление сначала завершают durable SQLite-операцию, затем
синхронно отзывают соответствующие входы Core и обновляют registry, и лишь
после этого подтверждают результат. Между commit и отзывом нет сетевого I/O
или допуска следующей команды. Ошибка SQL не отзывает действующие входы.
Принятая владельцем mutation завершается даже при отмене ожидающего HTTP-запроса.
Права инициатора повторно проверяются внутри владельца после hash-работы.

Logout отзывает только свой LoginId; смена пароля и удаление — все входы account.
Любая команда допуска, расположенная после барьера отзыва, отвергает старый
вход. Уже допущенный запрос может закончить формирование/отправку ответа позже:
отзыв не возвращает переданные клиенту bytes. Сетевой writer теперь согласует `start_send` с отзывом через revision gate;
[граница допуска](legacy-delivery-internals.md).

У сессии и registry действует inactivity TTL. Registry проверяет deadline при
доступе и периодически отзывает истёкшие входы. MokaStore освобождает истёкшие
session records по библиотечной expiry. Перезапуск уничтожает session store
и старый Core вместе, поэтому старые cookies не могут адресовать новый LoginId.
Постоянные сессии, совместное использование SQLite несколькими процессами,
обновление БД внешним процессом и распределённый отзыв не поддерживаются.

## Конфигурация и bootstrap

| Переменная | Значение по умолчанию / смысл |
| --- | --- |
| `CLIPCASCADE_BIND` | `127.0.0.1:8080`, IP и порт |
| `CLIPCASCADE_DATABASE_URL` | `sqlite://clipcascade.sqlite`; отдельный файл на стенд |
| `CLIPCASCADE_BOOTSTRAP_USERNAME` | `admin` |
| `CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE` | Файл сырого пароля для пустой БД; пароль не передаётся аргументом процесса |
| `CLIPCASCADE_COOKIE_SECURE` | `false`; установить `true` при HTTPS |
| `CLIPCASCADE_SESSION_TTL_SECONDS` | `31557600`; допустимы `1..=315576000` |
| `CLIPCASCADE_MAX_MESSAGE_SIZE_MIB` | `1`, metadata и 2× wire overhead с транспортным hard cap 16 MiB |

Bootstrap требуется только при пустой таблице пользователей. В существующей
БД он не сбрасывает пароль администратора. Файл должен быть обычным, UTF-8,
непустым, не более 4096 bytes; на Unix запрещён доступ группы и остальных.
Используются **точные bytes UTF-8 содержимого**, включая пробелы и newline:
runner пишет пароль без завершающего перевода строки. Файл можно подготовить
через `getpass` и `os.open(..., 0o600)`, не помещая пароль в историю shell.
SQL statement logging отключён; bootstrap credentials не выводятся в сообщения
ошибок и логи. Самостоятельно запущенный сервер не удаляет переданный файл.

Для обычной проверки предпочтителен готовый одноразовый runner:

```sh
.venv/bin/python tools/run_rust.py --http-only
```

Он выполняет `cargo build --workspace --locked`, создаёт приватный временный
каталог, пароль из `secrets`, файл `0600`, SQLite и слушатель на `127.0.0.1`.
После `/health` запускается общий контракт, затем SIGTERM и ожидание завершения;
БД и пароль удаляются. Принудительный kill или некорректное завершение сервера
не превращаются в успешный результат. Логи, JUnit и metadata остаются в
`reports/rust-http-*`; metadata содержит hash бинарника/Cargo.lock и HEAD,
но не пароль или cookie.

При SIGINT/SIGTERM сервер прекращает принимать подключения и даёт HTTP-запросам
10 секунд на завершение. Затем отменяет оставшиеся handlers, включая ожидание
неполного request body. Принятые account-владельцем mutations продолжаются;
команда остановки стоит после них и закрывает SQLite. Десять секунд — deadline
HTTP drain, а не верхняя граница всего process exit: локальные SQLite/hash
операции могут продлить завершение.

`tools/check_http_lifecycle.py` проверяет пять сценариев настоящего процесса:
занятый порт без создания БД, обязательный bootstrap пустой БД, отказ для файла
с небезопасными permissions, успешный bootstrap/login с обычным SIGTERM и
завершение зависшего request body после 10-секундного drain. Последний сценарий
ждёт наблюдаемый `100 Continue` перед сигналом, а не предполагает готовность
по случайному sleep. Логи проверяются на отсутствие сырого пароля и wire digest.

`CLIPCASCADE_ALLOWED_ORIGINS` задаёт `*` (default) либо список точных origins
через запятую для WebSocket handshake.

## Версии и воспроизводимые проверки

Все зависимости закреплены `Cargo.lock`; ключевые версии дополнительно
закреплены точным `=` в `server/Cargo.toml`. Базовый toolchain — Rust 1.100.0,
совпадающий с установленным Verus.

| Компонент | Версия и первичная документация |
| --- | --- |
| Tokio | [1.54.1](https://docs.rs/tokio/1.54.1/tokio/) |
| Axum / Tower | [0.8.9](https://docs.rs/axum/0.8.9/axum/) / [0.5.3](https://docs.rs/tower/0.5.3/tower/) |
| tower-sessions | [0.15.0](https://docs.rs/tower-sessions/0.15.0/tower_sessions/) |
| In-memory session store | [tower-sessions-moka-store 0.16.0](https://docs.rs/tower-sessions-moka-store/0.16.0/tower_sessions_moka_store/) с expiry |
| axum-login | [0.19.0](https://docs.rs/axum-login/0.19.0/axum_login/) |
| CSRF | [axum-tower-sessions-csrf 0.1.4](https://docs.rs/axum-tower-sessions-csrf/0.1.4/axum_tower_sessions_csrf/) |
| SQLx | [0.9.1](https://docs.rs/sqlx/0.9.1/sqlx/) с SQLite, Tokio, migrations |
| Argon2 / SHA3 | [0.6.0](https://docs.rs/argon2/0.6.0/argon2/) / [0.12.0](https://docs.rs/sha3/0.12.0/sha3/) |

Общие внешние сценарии выбираются marker `http`, без ветвлений по серверу,
чтения его БД или автоматического пропуска неудачных проверок:

```sh
.venv/bin/python tools/run_reference.py --http-only
.venv/bin/python tools/run_rust.py --http-only
.venv/bin/python tools/check_http_lifecycle.py
.venv/bin/python -m pytest tests/harness
node tools/check_login_asset.cjs

cargo check --workspace --locked
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
```

По URL уже поднятого одноразового сервера используется тот же клиент:

```sh
# CC_TEST_ADMIN_PASSWORD уже задан окружением, не аргументом командной строки.
.venv/bin/python -m pytest tests/contract -m http \
  --base-url http://127.0.0.1:8080 --admin-user admin \
  --profile p2s-memory-sessions --junitxml reports/http.xml
```

В исходном HTTP-этапе до независимого review, 5 декабря 2026, Java-эталон прошёл **40 HTTP cases**, 11 WebSocket-сценариев
исключены явным выбором marker; отчёт `reports/java-80zudbfu/java.xml` (60.23 s),
включая уточнённые assertions для browser-session cookie.
Rust также прошёл **40 HTTP cases**, 11 deselected, с чистым shutdown:
`reports/rust-http-7qalfe4j/rust.xml` (101.03 s), exit 0, без forced kill.
Времена этих прогонов не являются benchmark. `node tools/check_login_asset.cjs`
сравнивает браузерный asset с независимым `node:crypto` на трёх SHA3-512 векторах,
включая Unicode и NUL. Lifecycle runner прошёл **5 проверок**. Внутренняя
таблица 30 Unicode/whitespace случаев сверена с `String.isBlank`/`trim` Java
через OpenJDK 25.0.2; она проверяет отличия валидации username от Rust trim.
`cargo test --workspace --locked` прошёл **35 тестов**: 20 прежних core,
10 auth (включая таблицу Unicode) и 5 router/middleware. Cargo check/build/fmt
и Clippy с `-D warnings` завершились с exit 0. Verus: **66 verified, 0 errors**;
все **7/7** негативных мутаций имеют успешный runtime witness и отказ нужного
proof-обязательства. Отчёты: `reports/verus-mutations-4a4dftiz/summary.json`
и `reports/state-mutations-d5yxr34m/summary.json`. Подробные границы доказательств
и результаты — в [verification.md](verification.md).

Для освобождения истёкших session records выбран MokaStore, а не стандартный
MemoryStore, который только фильтрует expiry при загрузке. Capacity eviction
для активных сессий пока не задана; Core сохраняет историю идентичностей.
HTTP body limit (64 KiB), mailbox и ограничение hash concurrency не заменяют
политику бюджетов процесса, rate limiting или проверку под нагрузкой. Данный
этап не заявляет готовность к неограниченной эксплуатации, экономию RAM/CPU,
полное покрытие Java API, штатных клиентов или WebSocket-сессий.

Java-источники: закреплённые `config/SecurityConfiguration.java`,
`controller/ClipCascadeController.java`,
`service/FacadeUserService.java` и `service/SessionService.java` под
`reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/`.
Идентичность source и JAR закреплена отдельно в `reference/java/manifest.json`;
воспроизводимая сборка JAR из этого source commit не установлена.

## Независимое review

После исправлений Java и Rust повторно прошли по **51 HTTP case**, Rust —
**39 тестов** (20 core, 12 auth, 7 Router), harness — **19**. Новые проверки
включают отмену принятой mutation, конкурентные login/logout и ошибки runner.
История findings, точные команды, отчёты и ограничения —
[http-auth-review.md](http-auth-review.md). Runners проверяют JUnit без skips,
ошибки/forced kill дочернего сервера и не наследуют `PYTEST_ADDOPTS`.

При регистрации и bootstrap имя должно оставаться неизменным после нормализации
login: краевые U+0000..U+0020 отклоняются до создания аккаунта. Это намеренное
отклонение от Java, которая принимает некоторые такие имена и затем не позволяет
войти. Обычный login по-прежнему допускает краевые trim-символы вокруг допустимого
имени. Воспроизведение и регрессии описаны в [отчёте review](http-auth-review.md).
