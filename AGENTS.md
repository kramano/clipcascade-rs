# Работа с Rust ClipCascade

Цель — совместимый клиентский протокол при самостоятельной Rust-реализации.
Границы компонентов: [docs/structure.md](docs/structure.md); контракт и покрытие:
[docs/compatibility.md](docs/compatibility.md). Планы не равны реализованным функциям.

## Проектные skills

Читать только относящиеся к задаче инструкции:

- Перенос поведения Java или проверка совместимости:
  [.agents/skills/port-from-java/SKILL.md](.agents/skills/port-from-java/SKILL.md).
- Спецификации, доказательства и интеграция Verus:
  [.agents/skills/verus-verification/SKILL.md](.agents/skills/verus-verification/SKILL.md).
- Запрошенное интерактивное объяснение diff/коммита/PR:
  [.agents/skills/explain-diff-html/SKILL.md](.agents/skills/explain-diff-html/SKILL.md).

Skills дополняют текущий запрос, а не запускают весь план разработки. Не создавать
HTML-объяснение после каждого изменения автоматически. Если задача одновременно
затрагивает протокол и доказательства, использовать первые два skill.

Java-эталон сохраняется в `reference/java/`: не удалять и не исправлять submodule
ради прохождения Rust-тестов. Общие black-box проверки не зависят от языка сервера.
Verus проверяет реальный код ядра; сетевую интеграцию проверяют отдельные тесты.
