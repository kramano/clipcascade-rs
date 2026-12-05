# Capabilities, recipient updates и адресная доставка P2S

Контракт этапа зафиксирован до реализации 5 декабря 2026. Реализация и
фактические проверки описаны в [отчёте этапа](p2s-validation.md); wire-контракт
ниже отделён от результатов проверок.

Источник: закреплённый commit в `reference/java/manifest.json`, Java
`P2SDeliveryService`, `BinaryClipboardController`, STOMP конфигурация;
мобильные `RelayRecipients.js`, `BinaryProtocol.js` и desktop relay-клиент.
Java release JAR закреплён отдельно от исходников.

## Объявление возможностей и готовность

В CONNECT/STOMP читается первое значение каждого native header, согласно
существующему STOMP codec. Имена и значения чувствительны к регистру:

| Header | Включающее значение | Default и прочие значения |
| --- | --- | --- |
| `x-clipcascade-binary` | `ccb1` | binary=false |
| `x-clipcascade-recipient-updates` | `1` | updates=false |
| `x-clipcascade-no-self-echo` | `true` | echo включён |
| `x-clipcascade-receive-limit` | 1–16 ASCII цифр, число 0..2^53−1 | без ограничения; `unlimited` также без ограничения |

Capabilities фиксируются на подключение. Поддерживаются версии STOMP 1.0/1.1/1.2
с прежними правилами framing, escapes, duplicate headers и negotiation.
Неизвестный capability не добавляет прав. Объявление binary не означает готовность:
получатель должен иметь активную `/user/queue/cliptext` подписку текущего
поколения и действующий вход. Отправка не требует собственной подписки.
Внешняя identity обозначает одно подключение, а не пользователя или HTTP-вход;
после reconnect она не переиспользуется.

## Discovery и updates

Авторизованный GET `/clipbinary/recipients`, `Cache-Control: no-store`, возвращает
`{"format":"ccb1","recipients":[{"id":"…","binary":true}]}`. Список содержит
только готовые подключения текущего пользователя, включая собственные.
Порядок не является частью wire-контракта. Binary=false допустим у готового
legacy-получателя. Snapshot не является разрешением будущей отправки.

Намеренное отличие: Java HTTP discovery также перечисляет подключённые, но ещё
не подписанные сессии с binary=false. Java updates их не перечисляют. Rust
использует одинаковую готовность обоих списков; отдельная регрессия фиксирует
это отличие, общие проверки не ослабляются.

Updates идут как JSON MESSAGE на ту же clipboard-подписку:
`{"_cc_control":"relay-recipients","version":1,"epoch":"…","revision":N,
"format":"ccb1","recipients":[{"id":"…","binary":true}]}`.
Только подписанные клиенты с явным updates=1 получают их, независимо от binary.
Epoch различает экземпляры сервера, revision монотонна в пределах epoch.
Полный снимок формируется после установки/снятия подписки, disconnect/reconnect,
отзыва входа/пользователя; подключение без подписки не меняет список готовых.
Номинальный период обновления — 20 секунд при прогрессе owner; пропущенные
ticks не накапливаются, гарантии реального времени нет. Новая подписка сначала становится
готовой и только затем получает update. Несколько STOMP-подписок одного
подключения получают по одному MESSAGE каждая, как у broker reference.

Изменения сериализованы владельцем Core. Updates и clipboard используют один
bounded writer и общий учёт сообщений/bytes; revoke использует отдельный close
сигнал. Перед допуском update повторно проверяются его подписка, авторизация и
свежесть снимка. Устаревший снимок может быть отброшен в пользу следующего полного
снимка. Публикация всегда проверяет текущий Core, независимо от известной клиенту
revision. Уже допущенный sink кадр может прийти после отзыва.

## Адресация и разные правила доставки

`x-clipcascade-recipients` — отдельный STOMP header: 1–256 непустых идентификаторов
через запятую, каждый `[A-Za-z0-9_-]{1,128}`, общая длина ≤32768 ASCII bytes.
Повторы не создают дополнительных доставок. Header разрешён отправителю только
с capability binary=ccb1. CCB1 требует header, JSON без него остаётся legacy.
Чужие, неизвестные и устаревшие identities не дают доставки. После разрешения
внешнего ID ядро проверяет полный key/generation, владельца, действующие входы,
готовность, capability и размер. Async-адаптер не выбирает получателей сам.

| Вид | Получатели | Echo | Receive limit |
| --- | --- | --- | --- |
| Legacy JSON | готовые подключения пользователя | если !no-self-echo | применяется к другим; не к echo |
| Targeted JSON | готовые явно перечисленные подключения пользователя; binary у адресата не нужен | только если sender перечислен и !no-self-echo | применяется к другим; не к echo |
| CCB1 | готовые явно перечисленные binary-подключения пользователя | никогда | включительная граница объявленного размера |

Targeted JSON сохраняет прежнюю нормализацию JSON envelope и metadata. Размер
JSON `metadata.contentSizeBytes` активирует limit только для integral 0..2^53−1;
отсутствующее/невалидное поле означает неизвестный размер, как в legacy.
Эффект привязан к неизменяемым bytes, message ID, sender/target key и login;
перед записью проверяются оба конца и конкретная установка STOMP-подписки.

## CCB1 bytes и ограничения

Тело SEND `/app/clipbinary` требует точного STOMP `content-length` в bytes:
длина включает весь CCB1 prefix, envelope и opaque payload, но не завершающий
STOMP NUL. Этот NUL идёт после тела и не заменяет NUL внутри CCB1.

Формат тела:

1. Четыре bytes `43 43 42 31` (`CCB1`).
2. Четыре bytes big-endian длины UTF-8 JSON envelope.
3. Envelope длиной не более 65536 bytes, целиком внутри принятого тела.
4. Оставшиеся bytes — непрозрачный payload; он может быть пустым, содержать NUL
   и non-UTF-8. Сервер не декодирует clipboard и не шифрует содержимое.

Envelope — объект, `type` ровно `text`, `image` или `files`, `encrypted` boolean.
`metadata.contentSizeBytes` обязателен, integral 0..2^53−1. Fragmented relay
запрещён (`metadata.isFragmented` с истинным Jackson asBoolean значением).
Дополнительные поля/metadata разрешены. Envelope и payload пересылаются целиком
без повторной сериализации с content-type `application/octet-stream`.

Длина envelope и STOMP content-length — bytes. Объявленный contentSizeBytes
обозначает размер исходного содержимого клиента; сервер не может удостоверить
его по ciphertext и не сравнивает с длиной payload. Receive limit относится к
этому объявленному размеру. Отдельный транспортный лимит ограничивает фактически
принятые bytes (2× configured MiB, hard cap 16 MiB), а writer ограничивает очередь.
Заявленная длина не служит основанием неограниченной аллокации. Неполные,
переполненные, неверные или слишком большие кадры не доставляются.

## Проверяемые границы

Core/selector доказываются на реальных телах: допустимость и полнота выбора,
изоляция, capability/readiness/targets/limits, отсутствие дубликатов,
поколения и отзыв. Парсинг JSON/CCB1/STOMP, преобразование внешних IDs, часы,
HTTP-сессии, очереди и async writer проверяются runtime/property/network tests.
Ни доказательство Core, ни конечное отрицательное сетевое наблюдение не являются
доказательством всего сервера. Тесты не обещают отозвать bytes после start_send.
