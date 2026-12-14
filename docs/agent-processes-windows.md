# Процессы агентов на Windows

Здесь — что хук на Windows видит над собой: цепочки процессов от хука до агента у каждого клиента,
снятые замером, и какие правила macOS из [процессов агентов](agent-processes.md) на них держатся.
Ещё здесь — что приложение спрашивает Windows о процессах агентов для замера расхода. Как оно
следит за выходом процесса, описано в [отказоустойчивости](session-recovery.md).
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

## Замер расхода на Windows

Проход замера (`lookup::resource_sampler`) — двойник `ProcessResourceSampler`. Он идёт по
`ProcessKernel`: набору функций, которые тест может подменить. Живой источник Windows
(`ProcessKernel::live`) спрашивает только описанными вызовами:

- список процессов — `EnumProcesses`;
- родителя, путь и старт — те же вызовы, что у отправителя
  ([ADR-0039](adr/0039-windows-process-facts-come-from-one-lookup-package.md));
- учётную запись — байты SID из маркера доступа процесса;
- память — `GetProcessMemoryInfo`, процессорное время — `GetProcessTimes`;
- память и процессорное время машины — `GlobalMemoryStatusEx` и `GetSystemTimes`.

`GetProcessMemoryInfo` отвечает о чужом процессе, открытом с одним
`PROCESS_QUERY_LIMITED_INFORMATION`, без права читать его память. Проход по машине в сборке release
длится 21 мс, на машине около 330 процессов. Почти всё это время уходит на открытие каждого
процесса (замер: Windows 10.0.22621).

Чем отвечает Windows там, где macOS отвечает иначе:

- `footprint` — частный рабочий набор (`PrivateWorkingSetSize`), то же число, что колонка «Память»
  диспетчера задач; Windows отдаёт его при ограниченном доступе к процессу
  ([ADR-0054](adr/0054-windows-counts-memory-as-the-private-working-set.md)). `resident` —
  `WorkingSetSize`.
- Своп машины — это выделенная память сверх занятой RAM, не счётчик файла подкачки. Давления
  памяти Windows не называет, оно пусто.
- Времени завершённых потомков Windows не хранит, оно 0.
- Сироту никто не усыновляет. Родитель, запущенный позже ребёнка, — чужой процесс под старым
  номером: такой ребёнок — сирота, номер родителя в таблице — 0, и потомком хоста он не считается.
- Пути сравниваются без учёта регистра. Имя процесса — имя файла без `.exe`, как его читает ядро.
- Окружение и рабочая папка чужого процесса не читаются
  ([ADR-0040](adr/0040-windows-reads-no-other-processs-environment-for-now.md)). Обе метки
  на Windows есть: Claude Code передаёт потомкам `CLAUDE_CODE_SESSION_ID`, Codex —
  `CODEX_THREAD_ID`.

Случаи `ProcessResourceSamplerTests` идут под теми же именами в `native/lookup/tests/resource_sampler.rs`,
против выдуманной машины. Случай буфера запуска macOS живёт в `src/system/start_buffer.rs`. Только у
Rust четыре случая Windows: родитель моложе ребёнка, такой родитель, ставший хостом, имя из пути
через `\` и приложение без усыновителя. Живой источник Swift проверяет
`testLiveKernelReportsThisProcess`, источник Windows — `tests/live_kernel.rs`: свой процесс, чужая
учётная запись, настоящее дерево из двух `cmd.exe` и проход по всей машине.

## Что не замерено

- Хук в Codex Desktop и в Claude Code, запущенном в терминале без `-p`. От первого зависит, верно
  ли отправитель на Rust называет вид клиента и процесс агента Codex Desktop. Что стоит над хостом
  тредов Codex Desktop, уже известно ([возврат к сессии на Windows](session-focus-windows.md)); что
  стоит под ним, до хука, — нет.
- Установка Claude Code в `%USERPROFILE%\.local\bin`.
