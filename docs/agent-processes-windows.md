# Процессы агентов на Windows

Здесь — что хук на Windows видит над собой: цепочки процессов от хука до агента у каждого клиента,
снятые замером, и какие правила macOS из [процессов агентов](agent-processes.md) на них держатся.
Чего здесь нет: сами правила и почему они такие — в [процессах агентов](agent-processes.md); что
из отправителя уже перенесено на Rust — в [переносе отправителя](rust-core-sender.md).

## Что видит хук

Цепочка снималась программой, которую клиент запускал вместо хука: она шла от своего родителя
вверх и записывала номер, имя, путь и аргументы каждого процесса.

| Клиент | Над хуком, ближайший первым |
|---|---|
| Claude Code в терминале, установка winget | `bash.exe` из `Git\usr\bin`, `bash.exe` из `Git\bin`, затем `claude.exe` из `%LOCALAPPDATA%\Microsoft\WinGet\Packages\Anthropic.ClaudeCode_…\` |
| Claude Code в Claude Desktop | `cmd.exe`, затем `claude.exe` из `%LOCALAPPDATA%\Claude-Data\claude_<пакет>\claude-code\<версия>\<хеш>\`, над ним служебный `claude.exe --type=utility` Claude Desktop из `C:\Program Files\WindowsApps\Claude_<версия>_x64__<издатель>\app\` и главный процесс Claude Desktop |
| `codex exec` | `powershell.exe -NoProfile -Command`, затем `codex.exe` из `%LOCALAPPDATA%\OpenAI\Codex\bin\<хеш>\` |

Замеры: Claude Code в терминале (замер: Claude Code 2.1.334, Windows 10.0.22621), `codex exec`
(замер: Codex 0.174.0-alpha.17, Windows 10.0.22621). Строка Claude Desktop снята не с хука, а с
процесса инструмента оболочки той же сессии, который Claude Code запускает так же своим потомком
(замер: Claude Code 2.1.335, Claude.app 18.35363.2.0, Windows 10.0.22621).

Хук Claude Code выполняет команду в Git Bash, хук Codex — в Windows PowerShell, поэтому между хуком
и агентом стоят один или два процесса оболочки. Обход предков на 16 уровней их вмещает.

## Что из правил macOS держится

- **Claude по пути — нет.** Правило узнаёт агента по папке `…/claude/versions/<версия>`, а ни одна
  измеренная установка там не лежит: winget кладёт `claude.exe` в папку своего пакета, Claude
  Desktop — в `claude-code\<версия>\<хеш>\`.
- **Claude по записи — да, но старт читается иначе.** Claude Code на Windows ведёт тот же реестр
  `~/.claude/sessions/<номер процесса>.json`, что и на macOS. У сессий Claude Desktop в записи
  `entrypoint` — `claude-desktop`, `kind` — `interactive` (замер: Claude Code 2.1.335, Windows
  10.0.22621). У `claude -p` из winget — `entrypoint` `sdk-cli`, по которому Swift узнаёт запуск без
  окна (замер: Claude Code 2.1.334, Windows 10.0.22621). Запись признаётся записью живого процесса,
  только если её старт совпадает со стартом процесса. На macOS `procStart` — текст `ps -o lstart`;
  на Windows это число, время создания процесса в сотнях наносекунд с 1601 года, и с тем, что
  отвечает система, оно совпадает с точностью до микросекунды на всех восьми записях. Текст macOS
  из него не разобрать, а запасной `startedAt` отстаёт от создания процесса на 0,4–68 секунд: при
  допуске Swift в 60 секунд две из семи живых сессий Claude Desktop не были бы узнаны (замер:
  Claude Code 2.1.335, Windows 10.0.22621). Перенос правила читает `procStart` Windows как число.
- **Codex по ближайшему `codex` — да, если сравнивать имя без `.exe`.** Над хуком `codex exec`
  ближайший процесс с этим именем — сам запуск.
- **Codex Desktop по папке `/Applications/…` — аналога пока нет.** Где лежит его процесс и что
  стоит над его хуком, не замерено.
- **Аргументы и пути — да, когда вызывающий говорит, как Windows их пишет.** Windows отдаёт
  командную строку процесса одной строкой. Программа в ней — путь через `\`: в кавычках, если в
  нём пробел, как у `"C:\Program Files\WindowsApps\Claude_…\app\claude.exe" --type=utility …`, и
  без кавычек у `claude.exe` сессии Claude Desktop (замер: Claude Code 2.1.335, Claude.app
  18.35363.2.0, Windows 10.0.22621). Строку на слова делит ядро
  ([ADR-0039](adr/0039-windows-process-facts-come-from-one-lookup-package.md)). Правила ядра делят
  пути по `/`, как Swift, а с `PathSpelling`, где `\` тоже разделяет и программа кончается на
  `.exe`, держатся четыре места, которые иначе сломались бы. Слова после программы: путь с
  пробелом не читается как имя, в которое процесс переименовал себя. Своя программа Claude
  узнаётся по имени `claude.exe`. Исходная сессия копии из `--resume` с путём — имя файла, а не весь
  путь. Имя процесса из пути — имя файла без `.exe`. Случаи — в `native/core/tests/windows_process_reading.rs`.

## Что не замерено

- Хук в Codex Desktop и в Claude Code, запущенном в терминале без `-p`. От первого зависит, верно
  ли отправитель на Rust называет вид клиента и процесс агента Codex Desktop.
- Установка Claude Code в `%USERPROFILE%\.local\bin`.
