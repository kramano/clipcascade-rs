# Исполняемый выбор STOMP-кодека

Проверено 5 декабря 2026 на `rustc 1.100.0 (0ef1bc386 2026-11-09)`,
`aarch64-apple-darwin`. Два опубликованных кандидата действительно загружены,
собраны и запущены: `stomp-parser =0.8.0`, `iridium-stomp =0.6.0`.
Это проверка закреплённых версий, а не утверждение о всех будущих версиях.

## Потребности штатных клиентов и первичные источники

Закреплённый исходный эталон — `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
`ClipCascade_Desktop/src/stomp_ws/client.py` объявляет `VERSIONS = "1.0,1.1"`
и `heart-beat:0,20000`. Его `frame.py` считает UTF-8 bytes и умеет opaque binary
body. Mobile использует `@stomp/stompjs`, а `StompSocket.js` передаёт
`v12.stomp`, `v11.stomp`, `v10.stomp`; native bridge режет кадры на transport
chunks. `ClipCascade_Server/API.md`, раздел P2S, требует cookies HTTP-входа,
CONNECT → CONNECTED → SUBSCRIBE, multiple/partial frames, legacy echo и
сохранность Unicode. Это требует поддержки 1.1 как минимум: согласовать только
1.2 недостаточно для desktop. Проверка binary framing сама по себе не включает
CCB1 delivery в реализованный профиль.

Сверены первичные спецификации
[STOMP 1.0](https://stomp.github.io/stomp-specification-1.0.html),
[STOMP 1.1](https://stomp.github.io/stomp-specification-1.1.html),
[STOMP 1.2](https://stomp.github.io/stomp-specification-1.2.html)
и опубликованные исходники библиотек из Cargo registry; проекты авторов:
[stomp-parser](https://github.com/herblet/stomp-parser),
[iridium-stomp](https://github.com/iridiumdesign/iridium-stomp).
Для 1.1 `\r` — ошибочный escape, для 1.2 — carriage return; в 1.0 backslash
буквальный. CONNECT/CONNECTED не используют escaping. Повторные headers
используют первое значение. `content-length` — bytes, а не Unicode code points.

## Воспроизведение

Эксперимент — отдельный Cargo workspace, он не добавляет кандидатов в зависимости
сервера. Точные transitive versions сохранены в его Cargo.lock.

```sh
cargo run --manifest-path tools/stomp-codec-probe/Cargo.toml --locked
cargo fmt --manifest-path tools/stomp-codec-probe/Cargo.toml -- --check
cargo clippy --manifest-path tools/stomp-codec-probe/Cargo.toml --locked -- -D warnings
```

Все три команды завершились с exit 0. Вывод сохранён в
[`tools/stomp-codec-probe/results.txt`](../tools/stomp-codec-probe/results.txt).
Probe передаёт 34 независимых wire fixtures через оба публичных API, отдельно
assert-проверяет 64 двухчастных разбиения двух кадров с non-UTF-8/NUL body и
печатает результат обоих encoder. Строки ERROR в матрице — измеренные отказы
кандидатов, а не failed build; matrix показывает и успешные, и ошибочные случаи.
Negotiation не выполняется ни одним frame codec: оба принимают неизвестное
`accept-version:9.9` как данные; highest-common selection нужен в адаптере.

## Измеренные результаты

| Проверка | stomp-parser 0.8.0 | iridium-stomp 0.6.0 |
| --- | --- | --- |
| CONNECT 1.0 без новых headers | Отказ: требует host/accept-version | Разбирает |
| CONNECT 1.1/1.2 | Разбирает | Разбирает |
| Literal backslash в CONNECT | Сохраняет raw value | Ошибочно unescape |
| Literal colon в CONNECT | Отказ | Разбирает |
| LF / полноценный CRLF frame | Оба разбирает | LF проходит, CRLF отвергается |
| Header escapes 1.2 | Разбирает | Разбирает |
| Literal backslash 1.0 / недопустимый `\r` 1.1 | Нет version-aware режима | Нет version-aware режима |
| Повторный destination | Последнее значение, неверно | Сохраняет порядок; first getter возможен |
| Частичный frame | Только complete-frame API, возвращает ошибку | Возвращает incomplete |
| Два frame подряд | Второй включён в body первого | Один frame + оставшийся buffer |
| UTF-8 byte length и non-UTF-8/NUL | Тело сохраняется | Тело сохраняется |
| Заведомо неверный content-length | Игнорируется, frame принят | Отказ |
| NUL без content-length | Внутренний NUL включён в тело | Первый NUL завершает frame |
| LF/CRLF heartbeat | Нет отдельного stream item | Оба проходят |
| Некорректный escape, UTF-8 header, отрицательная/overflow длина | Отказ | Отказ |
| `Content-Length` с другим регистром | Custom header | Ошибочно влияет на framing |
| Пустой custom header value | Отказ | Разбирает |
| Нет command, только `x\0` | Отказ | Принимает frame с пустой command |
| DISCONNECT без receipt | Отказ | Разбирает |
| Ограничение complete/incomplete input | Нет configurable stream budget | max-frame работает |
| Encoder | Не escape colon; NUL body без обязательного length | Ошибочно escape CONNECTED |

`stomp-parser` можно окружить scanner, который заново выделяет кадры, проверяет
длины, учитывает heartbeat и первую копию headers, переписывает CONNECT/1.0 и
затем вызывает модель. Но такой scanner уже реализует почти весь framing;
библиотека в этом случае не уменьшает доверенную область. Игнорирование длины
и границ не исправляется одним extra validation после decode, поскольку библиотека
не сообщает правильную границу исходного потока.

`iridium-stomp` ближе к нужному API и действительно прошёл 64 split cases.
Однако исправление CRLF требует узнать границу headers до вызова parser;
исправление неправильного CONNECT unescape требует сохранить raw headers;
версионные escapes и case-sensitive length также требуют повторного разбора.
Это уже параллельный scanner и восстановление информации, потерянной кодеком.
Копировать или править его внутренний parser означало бы поддерживать fork,
вместе с клиентской инфраструктурой, не нужной серверу. Поэтому маленький
адаптер здесь не получается. `upwell-axum` из первоначального плана не выбран:
задача уже имеет собственное Core, ему не нужен второй broker/router; оценка
не выдаётся за исполняемый тест третьего кандидата.

## Принятое решение и граница поддержки

После этих экспериментов реализован небольшой собственный byte codec
[`server/src/stomp.rs`](../server/src/stomp.rs), вне Verus-библиотеки.
Он поддерживает согласование highest-common 1.0/1.1/1.2, отсутствие
`accept-version` как 1.0, LF и CRLF, version-aware escapes, first-header,
несколько/частичные кадры, `content-length` и NUL/non-UTF-8 bodies, heartbeats.
CRLF принимается также при 1.0/1.1 как явное расширение совместимости; escape
`\r` остаётся допустим только в 1.2. Буквальный CR внутри header в 1.0/1.1
сохраняется согласно их grammar. Единственная неоднозначность расширения — CR
непосредственно перед LF: decoder считает его частью CRLF, а encoder отклоняет
заканчивающееся CR значение старой версии, чтобы не терять символ молча.
В 1.2 CR в значении передаётся escape-последовательностью. Это framing и поддержанный сервером
поднабор команд, а не полный STOMP broker: ACK/transactions/receipts и heartbeat
policy описывает сетевой адаптер. Проверка command spelling в codec не означает,
что каждая распознанная команда разрешена приложением.

STOMP 1.0 разрешает игнорируемое тело SUBSCRIBE; decoder сохраняет его как bytes,
адаптер игнорирует. В 1.1/1.2 тело этой команды отклоняется. Первичные CONNECT и
STOMP проверяют headers после определения версии; неподдержанное предложение
передаётся адаптеру, чтобы ERROR обеих команд содержал список поддержанных версий.

Бюджет pending wire buffer и одного полного frame задаётся `Decoder::new`.
Header line ограничен 8192 bytes вместе с line ending, headers — 128.
Неверный ввод закрывает decoder для дальнейшего использования и освобождает
его содержимое. Заявленная длина проверяется до ожидания тела, арифметика checked.
Адаптер делит большой WebSocket chunk на доступную ёмкость и вызывает `decode_next`
между частями: aggregate из многих малых frames может превышать single-frame
limit. Body сканируется инкрементально; one-byte chunks не вызывают повторный
просмотр всего предыдущего body. Это ограничение logical bytes, не обещание
точного RSS: allocator capacity, заголовки, транспортный chunk и результирующее
тело учитываются отдельно. Decoder копирует только body в самостоятельный
immutable Bytes, чтобы маленький frame не удерживал весь aggregate buffer.
Encoder сериализует frame в отдельный buffer и всегда пишет действительный
byte `content-length`; наличие Bytes не означает отсутствие копий.

Unit/property tests используют literal fixtures независимо от encoder,
256 генераций opaque bytes с arbitrary splits и несколькими frames,
256 roundtrips в представимой области и 256 произвольных invalid-byte потоков
с проверкой bounded buffer/отсутствия panic. Проверки wire в Java/Rust suite
дополняют их; local properties не доказывают весь async transport.

Проверка реального бинарного модуля:

```sh
cargo test --bin clipcascade-server stomp:: --locked
```

Результат независимого review: 13 tests passed, 0 failed (10 deterministic scenarios и 3 property tests
по 256 случаев). Итоговые workspace-команды, clippy и общие сетевые прогоны
фиксируются в отчёте сетевого этапа. Тесты вызывают тот же исполняемый модуль,
который использует WebSocket-адаптер.

Review повторил весь pinned probe: 34 cases и 64 split assertions дали сохранённый
результат; `cargo run`, отдельные fmt и clippy завершились с exit 0. Кандидатам
не приписывается ответственность за negotiation: её отсутствие само по себе не
причина отказа от codec. Подтверждённые проблемы касаются именно сохранения headers,
границ и bytes. Границы headers/body старых версий и version-error для
STOMP проверены отдельными literal fixtures собственного decoder, а не roundtrip
двух его функций. Логи review находятся в локальном `reports/review-codec-*`.
