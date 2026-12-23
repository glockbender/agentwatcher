---
name: context-icon
description: Use when adding or changing a contextual icon on a widget row — a glyph in the counter block that shows while something happens in a session (shell, subagent, compaction, advisor, an MCP server's question) — «добавь иконку в строку», «контекстный значок», «значок для события», "add a row icon". Walks the whole route so no place is missed — the event, core state, drawing, settings, saved layout, tests and docs.
---

# Контекстный значок в строке виджета

Контекстный значок — символ в блоке счётчиков строки (`RowPart.counters`). Он виден, пока в сессии
что-то происходит, и пропадает, когда это кончилось. Один вид значка — один case `ActivityKind`:
например, вопрос MCP-сервера, сжатие контекста, советчик, shell.

Маршрут ниже прошёл значок вопроса MCP-сервера (коммит «Show an MCP server's question to the person
on the row»): его дифф — рабочий пример каждого шага.

## Шаг 0. Сначала факт, потом код

1. **Замерить источник.** Какой хук или запись транскрипта говорит о начале и о конце, в каком
   порядке, с какими полями, есть ли `agent_id` и идентификатор. Как замерять без человека:
   - сервер-проба или сценарий, который вызывает событие;
   - `claude -p --model haiku --settings <файл>` с хуками, которые дописывают stdin в файл в
     scratchpad. **Это платно**: сначала сказать владельцу, сколько запросов уйдёт и какому агенту, и
     дождаться «да» ([платные проверки](../../../docs/paid-checks.md)). Бесплатно то же часто видно с
     местным сервером вместо модели ([как снять запись](../../../docs/recorded-sessions.md));
   - код агента читать в бинарнике (`LC_ALL=C grep -a`). Не запускать бинарник ради версии:
     `claude --version` внутри ClaudeCode.app вывел на экран владельца диалог Gatekeeper.
2. **Решить, что это за факт**, — от этого зависит всё остальное:
   - **вызов с началом и концом** → активность в `snapshot.activities` (как shell, сжатие);
   - **человека о чём-то спросили** → фаза `waitingForUser` и вид `UserInputRequestKind`, а значок
     выводится из открытых диалогов (как вопрос MCP-сервера);
   - **список, который присылает агент** → значок выводится из него (как фоновые задачи из `Stop`).

   Не делать активностью то, что ей не является: `activityStarted` гасит ожидание своего агента
   и ставит фазу «работает».
3. **Источник без хука тоже бывает**: советчика видно только в транскрипте (`TranscriptReader`).

## Где что живёт

Правила — в ядре на Rust (`native/core/src`), его спрашивают обе системы. Swift держит те же
перечисления и рисует на Mac, `native/windows-shell` рисует на Windows. Новый вид нужен в каждой из
трёх частей: значение, которого Swift не знает, он пропускает молча.

После правки ядра — `task core-ffi` и `task build-sender`, иначе тесты Swift спросят старую
библиотеку.

## Шаг 1. Событие — если нужно новое

- `HookEventName` — новый case и в `native/core/src/hook_event.rs`, и в
  `Sources/AgentWatchCore/HookEventName.swift`.
- Список событий агента — в `native/core/src/agent_install.rs` и в `ToolingHooks.events(for:)`
  (`ToolingIntegration.swift`). **Компилятор этого не потребует.** Установленные копии после
  обновления покажут «Hooks missing» с кнопкой Repair, а Claude Code ещё нужен `/reload-plugins`.
- `normalize` (`native/core/src/event.rs`): `match` исчерпывающий. Событие одного агента — отказ
  остальным, как у `Elicitation`. Не требовать полей: тест
  `testEveryHookAskedForIsOneTheProtocolUnderstands` шлёт обобщённую нагрузку.
- Нет `tool_use_id` и своего идентификатора — один фиксированный на сессию
  (`COMPACTION_ACTIVITY_ID`, `ELICITATION_ACTIVITY_ID` там же).
- Что уходит из отправителя, решает `native/core/src/capture.rs`: имя события он принимает сам, ключи
  вне списка известных отбрасывает, тексты из `SENSITIVE_KEYS` вычёркивает. Новый ключ на провод —
  только отдельным решением по ADR-0001. Добавить тест, что содержимое события через сокет не идёт.

## Шаг 2. Состояние в ядре

- `ActivityKind` — новый case в `native/core/src/session.rs` и в `SessionModels.swift`. Порядок
  объявления — это порядок в меню настроек и в сохранённом `rowLayout.counterKinds`.
- Вид ожидания — новый case `UserInputRequestKind` там же. **Он сохраняется** в
  `sessions-remembered.json`, а старая сборка, встретив незнакомое значение, теряет весь файл
  (`SessionHistoryStore.read`). Сказать владельцу.
- Тест на каждый переход (этого требует `AGENTS.md`): через запрос хука и движок, как в
  `ElicitationTests` и `SubagentDialogTests`. Идентификаторы на входе хешируются, поэтому сравнивать
  видом и числом, а не исходной строкой.

## Шаг 3. Слова и порядок — в ядре

- `counter_text` (`native/core/src/widget_text.rs`) — с числом или без; без, если число всегда 1.
- `activity_name` там же — слова для карточки; там они идут после «waiting on». Пара для Mac —
  `ActivityIcon.name` (`AgentIcons.swift`).
- **`COUNTER_ORDER` там же — порядок написан руками. Вид, которого там нет, не рисуется нигде.**
  Значок, выведенный из другого состояния, получает свою ветку в `activity_counts`.
- **Список в `native/core/src/widget_fit.rs`** — в каком порядке части строки уступают место. Он тоже
  написан руками.
- Значок вида ожидания меняет и слова: лампа — `lamp_word` (`widget_card.rs`) и
  `SessionLamp.builtInAppearance`; `SessionPhase.explanation` (`WidgetText.swift`) совпадает с
  колонкой «Значение» таблицы фаз в `docs/widget.md`, «Лампочка фазы».

## Шаг 4. Рисунок — у каждой системы свой

- Mac: `ActivityIcon.symbolName` (`AgentIcons.swift`) — символ SF Symbols, который есть на macOS 14.
  Проверяет `testEveryActivityKindHasASymbolThisSystemActuallyHas`.
- Windows: `glyph::activity` (`native/windows-shell/src/rows.rs`) — знак шрифта значков Windows.
  Посмотреть его можно только на Windows.
- **Символ выбирать рисунком, а не по названию:**
  - полоска кандидатов рядом с уже нарисованными значками, 11 pt в рамке 12 pt, в 1x и 2x — у
    владельца экран 1x;
  - весь виджет: добавить строку в `sessions()` пробы `WidgetRenderProbe` и выполнить
    `WIDGET_RENDER_DIR=<каталог> swift test --filter WidgetRenderProbe`;
  - PNG показать владельцу до коммита: значки уже отклоняли на глаз.

### Настройки

- Строка в меню Counters (Settings → Widget → Rows) — `native/core/src/settings_window.rs` и
  `unansweredSettingsName` (`WidgetText.swift`). Меню само перебирает `ActivityKind.allCases`.
- **Сохранённый список.** `rowLayout.counterKinds` хранит включённые виды. У того, кто уже
  настроил приложение, новый вид выключен — миграций нет; у новой установки включён
  (`RowLayout.standard`). Это закрепляет `testAKindAddedAfterTheFileWasWrittenIsNotCountedUntilTicked`,
  а в `TROUBLESHOOTING.md` нужна запись, где его включить.
- Цвет. Счётчики красятся `secondaryForegroundColor` фона, своей роли в теме у них нет. Свой цвет —
  это роль в `WidgetTheme.Role` и `ThemeEditorPane`, то есть отдельное решение; по ADR-0003 цвет
  не может быть единственным носителем смысла.
- Меню и значок в строке меню показывают только внимание (`SessionAttention`). Если фаза верна,
  там делать нечего.

## Шаг 5. Документация — в том же изменении

- `docs/agent-events.md`, «Какие события мы просим» — список событий и их число; число имён в
  `HookEventName`; раздел с замером.
- `docs/session-model.md`, «Единая модель событий» — модель событий.
- `docs/widget.md`:
  - «Лампочка фазы» — таблица фаз, если меняется её смысл;
  - «Счётчики активностей».
- Замер — пометка `(замер: Claude Code <версия>)` у самого факта; `docs/measurements.md` из них
  собирает `task measurements`. «Прочитано в коде» — не «замерено»: писать, что из двух.
- `TROUBLESHOOTING.md` — что сделать существующей установке: Repair, `/reload-plugins`, галочка в
  Counters.
- `docs/implementation-plan.md` — статус.
- Комментарии со счётом: «2 of N missing» у `case incomplete(missing:)` в `ToolingIntegration.swift`.

## Шаг 6. Проверить и сказать

- Тесты ядра и `swift test --filter` по затронутым тестам, потом `task verify`. Общие для двух
  систем примеры (`Fixtures/WidgetText`, `Fixtures/RowLayout`) получают новый вид.
- Владельцу назвать:
  - что нажать: Repair в Tooling, `/reload-plugins`, галочку в Counters;
  - что не замерено;
  - что сохраняется в файлах и чем грозит переход на старую сборку.
