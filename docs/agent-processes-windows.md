# Процессы агентов на Windows

Здесь — что хук на Windows видит над собой: цепочки процессов от хука до агента у каждого клиента,
снятые замером, и какие правила macOS из [процессов агентов](agent-processes.md) на них держатся.
Чего здесь нет: сами правила и почему они такие — в [процессах агентов](agent-processes.md); что
из отправителя уже перенесено на Rust — в [плане ядра](rust-core-plan.md), часть 2.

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
- **Claude по записи — да.** Claude Code на Windows ведёт тот же реестр `~/.claude/sessions/<номер
  процесса>.json`, что и на macOS. У сессий Claude Desktop в записи `entrypoint` — `claude-desktop`,
  `kind` — `interactive` (замер: Claude Code 2.1.335, Windows 10.0.22621). Процесс такой сессии
  узнаётся по записи, и вид клиента «настольный» берётся из неё, как на macOS.
- **Codex по ближайшему `codex` — да, если сравнивать имя без `.exe`.** Над хуком `codex exec`
  ближайший процесс с этим именем — сам запуск.
- **Codex Desktop по папке `/Applications/…` — аналога пока нет.** Где лежит его процесс и что
  стоит над его хуком, не замерено.

## Что не замерено

- Хук в Codex Desktop и в Claude Code, запущенном в терминале без `-p`.
- Запись реестра у `claude -p`: конец процесса стирает её, а хук её не копировал.
- Установка Claude Code в `%USERPROFILE%\.local\bin`.
