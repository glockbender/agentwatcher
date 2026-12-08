# Перенос отправителя на Rust

Здесь — что из отправителя хука уже написано на Rust в `native/sender` и в ядре, чем оно
отличается от `AgentWatchSend` на Swift и чего не хватает, чтобы поставить его вместо
`AgentWatchSend`. Чего здесь нет: порядок переноса остальных частей ядра —
[план ядра](rust-core-plan.md); что хук видит над собой на Windows —
[процессы агентов на Windows](agent-processes-windows.md).

Написаны аргументы, чтение входа, запрос, который нельзя отправить неотредактированным
(`RedactedRequest`), и доставка. Тесты на самом исполняемом файле прошли на Windows, двенадцать
случаев, и на Mac через Unix-сокет, девять: три остальных — про именованный канал.

Из того, что о сессии говорит машина (`machine.rs`), написана метка папки агента: папка из пути
транскрипта, иначе из `CLAUDE_CONFIG_DIR` или `CODEX_HOME` с абсолютным путём, иначе папка по
умолчанию в домашней; хешируется канонический путь, на Windows без `\\?\`. Отладочная сборка
берёт домашнюю папку из `AGENT_WATCH_HOME_DIR`, как и Swift; домашняя папка сборки разработки
`AgentWatchPaths` не перенесена.

Запись Claude Code о процессе (`~/.claude/sessions/<pid>.json`) ядро читает в
`process::ClaudeSessionRecord`, как `ClaudeSessionRecord` в Swift: номер процесса, старт, сессия,
сессия ли Claude.app и запуск ли без окна, имя сессии внутри Claude.app. От Swift отличается одним:
`procStart` из одних цифр читается как время создания процесса на Windows, в сотнях наносекунд с
1601 года ([процессы агентов на Windows](agent-processes-windows.md)). Swift такого `procStart` не
встречает и брал бы `startedAt`. Случаи `DesktopSessionLinkTests` о записи и случай чтения старта
из `BackgroundSessionAttachTests` есть на обеих сторонах; в `tests/claude_record.rs` только у Rust
— старт Windows, номер процесса, `entrypoint`, нечитаемый старт и допуск в минуту. Не сверено
пробой на Mac: Rust не спрашивает, совпадает ли день недели в `procStart` с датой, а как к такому
тексту относится `DateFormatter` Swift, не измерено.

Правила о процессах — `AgentProcessRules`, `ClaudeProcessRules`, `CodexProcessRules` и обход
предков `AgentProcessLocator` — ядро держит в `process::agent_rules`. Цепочку предков, аргументы
процесса и живую запись Claude Code они получают от вызывающего: обход — с функциями «процесс» и
«родитель», запись — функцией, которая уже сверила старт записи со стартом процесса в системе, как
`ClaudeSessionRegistry.record(ofLiveProcess:)`. Пути — по-прежнему macOS: `…/claude/versions/`,
`/Applications/ChatGPT.app/`, части пути делятся по `/`. Вызывающий на Windows передаёт
`PathSpelling`: `\` тоже разделяет, программа кончается на `.exe`, — и командную строку процесса,
одну строку, делит на слова `process::command_line_arguments`
([ADR-0039](adr/0039-windows-process-facts-come-from-one-lookup-package.md),
[процессы агентов на Windows](agent-processes-windows.md)). Этих случаев у Swift нет: они в
`tests/windows_process_reading.rs`. Случаи
`AgentProcessLocatorTests`, `AgentProcessRulesTests`, `ClaudeRecordRecognitionTests` и два случая
`ClaudeUsageProbeTests` о Claude Code, запущенном самим приложением, есть на обеих сторонах под
одними именами. Не перенесены случаи, что спрашивают ядро о самом процессе теста, и `liveSessions`
Codex: поиск сессий по всей таблице процессов остаётся у вызывающего. В
`classifies_claude_hook_as_cli_without_sending_its_host_path` Rust не спрашивает аргументы
процесса 400 у системы, как Swift, а получает «не знаю». Случай `isSharedHost` есть только у Rust:
у Swift его нет.

Чего в отправителе на Rust нет, и почему его нельзя ставить вместо `AgentWatchSend`:

- Вопросов к системе о процессах: на Windows их задаёт пакет `native/lookup`
  ([ADR-0039](adr/0039-windows-process-facts-come-from-one-lookup-package.md)), пока он не написан,
  у отправителя нет процесса агента, вида клиента и исходной сессии копии. Нет и имени с веткой,
  отбора служебного сеанса Codex и отладочной записи.
- Сверки канонического пути с Swift на Mac. Приложение хеширует то, что даёт
  `resolvingSymlinksInPath()` из Foundation, а отправитель — путь, который даёт система; для папки
  под `/private` они могут разойтись. Это решает проба на Mac.
- Адреса приложения на macOS: без `--socket` там ничего не отправляется. На Windows отправитель
  без него шлёт в канал, названный по папке поддержки из окружения
  ([ADR-0036](adr/0036-the-windows-channel-belongs-to-one-account.md)); сервера канала ещё нет.
  Сервер не может действовать от имени отправителя.
- Запуск на Windows 10.0.22621 (release, 300 запусков, антивирус выключен): пустая программа —
  2,7 мс, отправитель с доставкой — 2,9 мс. С включённым антивирусом не измерялось.
- Вход с меткой порядка байтов UTF-8 и JSON глубже 127 уровней Rust отвергает, и такой хук не
  отправляется; как их читает Swift, не измерено.
