# Индексы маршрутизации пользователя

Изменение относительно `685597d`: `01706f5`, `aee4837` и `3f2ea9a` на `codex/user-routing`.
Повторное review и исправление отменённого SocketOpen: [user-routing-review.md](user-routing-review.md).
Клиентские правила и wire-контракт не изменены. Java reference не менялся.
Исходники `P2SDeliveryService.sendBinary/send` служат рабочим подтверждением
организации по пользователю: `users.getUser(username).getSessions()`.

## Исполняемый путь

`Core` сохраняет прежние авторитетные таблицы logins/connections/subscriptions.
Добавлены `HashMap<u64, Vec<usize>> by_user` с **только открытыми** connection IDs
и `Vec<bool> subscribed`, по одному признаку на исторический connection slot.
Индекс пользователя удаляет пустой bucket. Обновление одного bucket копирует
небольшой список этого пользователя; никогда не копирует списки остальных.
Reconnect сохраняет slot/login ownership, обновляет generation и сбрасывает
cached readiness. Disconnect/revoke удаляют ID из live bucket. Запоздалые
команды старого поколения не изменяют ни таблицы, ни индексы.

Legacy publish создаёт snapshot только из bucket отправителя. Discovery и
recipient updates используют такой же список. Targeted JSON/CCB1 разрешают
точные `ConnectionKey` напрямую через connection slots, отбрасывают неизвестные
и несовпадающие поколения, убирают повторные IDs в пределах запроса. Затем
**те же проверяемые selectors** применяют ownership, live login, ready subscription,
capabilities, echo/no-echo и limits. Foreign IDs не становятся разрешением.

`Network.by_connection` сопоставляет connection slot с socket ID. Каждый lookup
заново сравнивает **полный ключ с поколением** в socket, а не доверяет одному slot.
Эта таблица используется в enqueue, discovery и управляющих updates; удаляется
при disconnect. Writer admission по-прежнему проверяет Core token, внутренний
SubscriptionId, revision и login deadlines. Gate вокруг `start_send` сохраняется;
уже допущенные транспорту bytes отзывать нельзя.

На каждом publish/admission ранее выполнялись глобальные housekeeping-обходы:

- `Registry.expire` теперь смотрит начало `BTreeSet<(Instant, LoginId)>` и отзывает
  только уже истёкшие входы. Renew удаляет прежний deadline, revoke удаляет обе
  записи; число элементов не растёт от повторных HTTP touches. WS не продлевает TTL.
- Перед обычной owner-командой обрабатываются только exact-ID уведомления о
  закрытии. Lease и отдельный writer lifetime guard записывают ID в общий set,
  затем пытаются послать bounded owner-command. Даже при полном mailbox уведомление
  не теряется. Writer abort закрывает запись и при живом reader-handle; guard
  создаётся до async-блока, поэтому работает и для future, ни разу не получившего poll.
  Revoke также сразу ставит закрываемые IDs в эту очередь: следующий owner-command
  освобождает slots и лимит, даже если writer ещё не получил CPU.
- Резервирование socket в ещё не полученном ответе owner также имеет Drop guard.
  Отмена после успешной отправки oneshot-ответа, но до создания Lease, ставит ID
  в pending-close; следующий owner-command освобождает лимит без ожидания timer.
  Синхронная передача в `Socket::new` снимает этот guard и устанавливает Lease.
- Полный `reap` остаётся на прежних периодических 20/60-секундных ветках как
  страховочная уборка, включая receiver, брошенный до создания writer. Периодический
  control refresh продолжает работать; отключения heartbeat/updates нет.

## Сложность и память

Пусть `D` — число открытых устройств отправителя, `T` — число explicit targets,
`R` — выбранные устройства, `S_r` — подписки выбранного устройства, `L` — live logins.
Ожидаемая стоимость HashMap lookup O(1); worst-case хеширования здесь не доказывается.

| Операция | Работа после изменения |
| --- | --- |
| Legacy snapshot + selection | O(D), readiness O(1) на кандидата |
| Targeted resolution + selection | O(T²) для небольшого списка запроса: Vec dedup и проверка membership в selector; O(T) direct slot reads, без global snapshot |
| Discovery / update destinations пользователя | O(D) |
| Effect → socket | ожидаемая O(1), затем exact-generation check |
| Enqueue | O(sum S_r), включая отдельный STOMP MESSAGE на каждую подписку |
| Admission обычного сообщения | O(S_r) проверка внутренней подписки, O(1) Core readiness/eligibility; expiry peek O(log L) |
| Изменение bucket | O(D), пустые bucket удаляются |

Это не утверждение о независимости **всей** цены сервера от чужих соединений.
Периодические heartbeat/control refresh/reap, общий owner и admission revision,
фактический revoke/expiry, account lifecycle и GC/allocator/OS остаются общими.
`revoke_login` всё ещё обходит исторические connection slots; `revoke_user` —
logins. Открытие socket проверяет user cap общим обходом; disconnect чистит
user budgets. `subscription_index` и пересчёт cached readiness на unsubscribe
по-прежнему обходят историю подписок, **не publish/admission**. Исторические
tombstones не очищались. Эти lifecycle-пути не включены в обещание O(D)/O(T²).

Добавленная память: live-ID vectors — примерно 8 bytes/ID плюс capacity;
24-byte Vec и 8-byte user key на hash entry плюс capacity/control bytes таблицы.
Socket index — два machine words на live socket плюс overhead HashMap.
Readiness cache — один byte на исторический slot плюс Vec capacity; это не
новый набор живых записей после disconnect. Expiry index хранит одну пару
Instant/LoginId на live login плюс B-tree overhead. Pending-close set хранит
уведомления до следующей owner-команды; повторные уведомления одного ID сливаются.
HashMap capacity может сохранять high-water mark после удаления элементов.
RSS/footprint нельзя свести к этим размерам: они также включают allocator,
буферы, Tokio, SQLite и существующие истории; измерение дано отдельно.

## Доказательства и регрессии

`Core::well_formed` теперь включает двустороннее соответствие:
`indexed(user,id)` **тогда и только тогда**, когда slot существует, открыт и
принадлежит user; buckets непустые и без повторов. Cache равен существованию
активной подписки точного текущего поколения. Конструктор и все изменяющие
команды сохраняют эти инварианты в Verus. Completeness publish/discovery
по-прежнему сформулирована относительно **всей таблицы connections**, а не только
переданного короткого snapshot. Targeted completeness сохраняет точные поколения.

Обычный Rust и Verus вызывают одни тела. Новых `assume`, `external_body`, аксиом
или альтернативных production-тел нет. Доверенная база дополнена стандартными
vstd specs HashMap с primitive `u64` keys; собственных допущений о Hash/Eq нет.
Auth clocks, adapter index, queues, writer и сеть остаются за пределами Verus;
они проверяются runtime/network-тестами.

Новые unit/property проверки строят реальный Core на 16 пользователях × 4
устройства, выполняют 64 случайные последовательности до 99 команд и после
каждого шага сравнивают индексы с полными таблицами. Независимый простой global
oracle сверяет legacy/targeted/CCB1, foreign/stale/duplicate/unknown targets,
reconnect, unsubscribe, revoke, capabilities и limits. Прежние независимые
state/extended модели также сохранены.

Детерминированная scaling-регрессия использует 4/64/256/1024 connections:
реальные user snapshots содержат ровно 4 кандидата, targeted snapshots — 3
при одном и том же запросе. После отключения всех чужих устройств остаётся
один live bucket, после последнего revoke — ноль. Исторические таблицы остаются,
и количество кандидатов от них не растёт. Это counts реального snapshot path
и анализ его циклов, не timing assertion и не аппаратный счётчик всех инструкций.

Мутационные проверки добавлены для ложной readiness, потерянного targeted ID и
потерянного live user-index entry. Каждая имеет runtime witness и должна упасть
на конкретном proof obligation. Старый snapshot-forges-owner mutant теперь
портит owner **локального** снимка и демонстрирует потерю получателя: чужих
пользователей в legacy snapshot больше нет. Helper target-generation mutant
проверяет `target_requested` напрямую: Core также отклоняет stale generation
на более раннем indexed lookup. Это дополнительная защита, не снятая проверка.

Команды и свежие результаты, включая сетевой контракт, негативные контроли,
release scaling A/B и raw evidence: [routing-performance.md](routing-performance.md).
