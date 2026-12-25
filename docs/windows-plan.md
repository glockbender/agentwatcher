# Перенос Agent Watch на Windows

Здесь — что приложение на Windows обязано уметь, чем каждая функция проверяется на обеих системах,
что решил владелец и что осталось до выпуска. Чего здесь нет: шагов, которыми это сделано, — они
закончены и лежат в [архиве этапов](research/windows-port-stages.md), а «шаг 5.6» в других
документах — номер оттуда; почему
общая логика пишется на Rust — это [ADR-0030](adr/0030-the-shared-core-is-written-in-rust.md);
состояние переноса самого ядра по частям — в [плане переноса ядра](rust-core-plan.md); остальные
этапы продукта — в [плане реализации](implementation-plan.md).

## Что должно получиться

Каждая функция Agent Watch работает на macOS и на Windows и даёт одни и те же обещания. Различаться
может только то, как система рисует окно и как называет свои вещи.

Код делится на три слоя:

- **Общий код** не называет операционную систему. Это `native/core` и общие части остальных
  крейтов: правила, состояние, разбор, тексты, модели того, что показывается.
- **Системный код** — по одной реализации на систему за общим интерфейсом: процессы, канал,
  файлы, окна. Интерфейс описан в общем коде один раз.
- **Оболочка** — то, что видит человек: AppKit на macOS, своя оболочка на Windows.

В исполняемый файл попадает общий код и код одной системы. Чужую реализацию компилятор не собирает:
она закрыта условием `cfg`, а её зависимости записаны как зависимости этой системы.

## Что решил владелец

- Перенести всю функциональность: это главное требование, а не пожелание.
- У окна один интерфейс в общем коде и своя реализация на каждой системе: лёгкая, без тяжёлых
  библиотек, и при этом приятная на вид.
- Защита Git работает и при закрытом приложении. Настройки «только при запущенном приложении» не
  будет: агент мог бы выключить защиту, закрыв приложение.
- Тесты пишутся под обе системы, и от них требуется надёжность, а не число.
- Когда писать ADR, решает исполнитель; к концу этапа ADR обязан быть.
- Каждый сделанный шаг коммитится и отправляется в ветку без отдельного вопроса (2026-12-07).
- Сессии на Mac и на Windows сами отправляют свои ветки и сливают свои pull request в
  `claude/rust-rows-and-transcripts`; сессия, которая ведёт план, их согласует и проверяет
  результат (2026-12-07). Слияние в `main` этим не решено. Принять ADR по-прежнему решает
  владелец.
- Шаги этапа 4 не выпускаются по одному: они копятся в ветке, а о выпуске решается, когда она
  пойдёт в `main`. Перед слиянием каждый шаг всё равно проходит `task e2e-update` (2026-12-08,
  ответ владельца сессии на Mac: «Копить, идти в 4.3»).
- Сессия на Mac отправляет и сливает на тех же условиях любые свои ветки плана, не только этапа 4
  (2026-12-08, ответ владельца сессии на Mac: «Да, на тех же условиях»).
- Оболочка Windows пишется на Slint под его бесплатной лицензией, со знаком «Made with Slint» на
  странице загрузки ([ADR-0034](adr/0034-the-windows-shell-is-written-with-slint.md), 2026-12-07).

## Что есть сейчас

Сверка этапа 7 на 22 декабря 2026: что из функций macOS есть на Windows и что каждую проверяет.
Скрипты: `check.ps1` — виджет ([проверка виджета](widget-windows-check.md)), `settings-check.ps1` —
окно настроек ([проверка окна настроек](settings-windows-check.md)), `update-sandbox.ps1` — установка
и обновление ([дистрибуция на Windows](distribution-windows.md)). Тесты macOS названы по именам
файлов и папок `Tests/`. «До 0.8.0» — функции на Windows ещё нет, и она делается до выпуска (решение 9 ниже).

| Что видит человек | На Windows | Проверка на Windows | Проверка на macOS |
|---|---|---|---|
| Строки сессий: состояние, фаза, порядок | есть: ядро и `src/rows.rs` | тесты ядра `event_engine`, `reducer`, `ordering`, `lifecycle`; тесты `src/rows.rs`; `check.ps1` | `EventProtocolTests`, `SessionLifecycleTests`, `SessionOrderingTests`, `RateLimitTests`, `HUDRowModelTests`, `HUDStatusTextTests` |
| Приём событий от агентов | есть: канал `windows-app`, `native/sender` | `windows-app/tests/channel.rs`, `sender/tests/executable.rs`; `check.ps1` шлёт настоящим отправителем | `AgentWatchIngressTests`, `HookIngressControllerTests`, `WireFixtureTests`, `RustCoreTests` |
| Чтение транскриптов | есть, и в добавленных папках | тесты ядра `transcript_*`, `windows-app` `transcript_files`; `check.ps1`, прерванный ход | `TranscriptWatcherTests`, `TranscriptReaderTests`, `TranscriptLocatorTests` |
| Конец ожидания из записи процесса Claude | есть: `src/records.rs`, правила — `record_watch` ядра ([виджет](widget-windows.md)) | тесты ядра `record_watch`; `windows-app/tests/project_sessions.rs`; `check.ps1`, ответ на диалог | `SessionRecordWatcherTests`, `ClaudeSessionStatusTests` |
| Выход процесса агента, «нет связи» | есть: `lookup::exit_watcher`, `src/silence.rs` | `lookup/tests/exit_watcher.rs`; `check.ps1`, смерть без `SessionEnd` | `SessionProcessExitWatcherTests`, `SessionHostLivenessTests`, `SessionLifecycleTests`, `SessionSupervisorTests` |
| Агенты без хуков | есть, только Claude, как на macOS: `ClaudeProcessRules::live_sessions` ядра, `windows-app` `agent_processes`, `src/discovery.rs`; при открытии меню значка поиска нет ([виджет](widget-windows.md)) | тесты ядра `live_sessions`, `discovered_process`; `windows-app/tests/agent_processes.rs`; `check.ps1`, агенты без хуков | `AgentProcessScannerTests`, `AgentProcessRulesTests`, `ClaudeRecordRecognitionTests`, `DiscoveredProcessTests`, `DiscoveredProcessRowTests` |
| Расход ресурсов | есть ([ADR-0054](adr/0054-windows-counts-memory-as-the-private-working-set.md)), по дереву процессов | `lookup/tests/resource_sampler.rs`, `live_kernel.rs`; `settings-check.ps1`, `Resources`; меню значка — руками | `ResourceMonitorTests`, `ProcessResourceSamplerTests`, `ResourceAttributionTests`, `RowResourcesTests`, `ResourcesPaneTests` |
| Лимиты и подписки | есть: под строками виджета, в меню и по папкам в [окне проектов](projects-windows.md) (`src/usage.rs`, `windows-app` `claude_usage_probe`, `codex_profiles`) | тесты ядра `usage_*`, `claude_usage`; `windows-app/tests/claude_usage_probe.rs`, `codex_profiles.rs`; `check.ps1`, лимиты под строками; `projects-check.ps1`; меню значка — руками | `ClaudeUsageFeedTests`, `ClaudeUsageSnapshotTests`, `ClaudeUsageProbeTests`, `UsageLimitsMergeTests`, `CodexProfileUsageTests`, `UsageProfilesViewTests`; строки в виджете и меню — `HUDStatusTextTests`, `StatusMenuTests` |
| Установка в агентов | есть: `windows-app` `agent_install`, страница `Tooling` | `windows-app/tests/agent_install.rs`; `settings-check.ps1`, мастер `Tooling`; `update-sandbox.ps1` | `ToolingInstallerTests`, `ToolingCoordinatorTests`, `InstallFixtureTests` |
| Защита Git | есть: `native/git-protection`, страница `Git Protection` | `git-protection/tests/*`, окно — руками; `settings-check.ps1`; `update-sandbox.ps1` | `AgentWatchGitTests`, `GitHookInstallerTests`, `task test-native-git` |
| Виджет поверх окон | есть, второй монитор не проверен | тесты `src/place.rs`, `edges.rs`, `overflow.rs`, `style.rs`; `check.ps1` | `HUD*Tests`, `Widget*Tests`, `RowLayout*Tests`; что его видно над чужими окнами и на всех рабочих столах — руками |
| Значок и меню | есть: `src/sphere.rs`, меню значка | тесты `src/sphere.rs`, `src/rows.rs`; меню — руками | `StatusMenuTests`, `MenuSessionLinesTests`, `MenuFixtureTests`, `MenuBarIcon*Tests`; вид на настоящей строке меню — руками |
| Окно настроек | есть, все страницы macOS ([окно настроек на Windows](settings-windows.md)) | тесты `src/settings_window.rs`, `theme_editor.rs`; `settings-check.ps1` | `Settings*Tests`, `Preference*Tests`, `Theme*Tests`, `WidgetSettingsStoreTests`; вид страниц — руками |
| Возврат к сессии по клику | частично: консоль и окно Windows Terminal, без вкладки ([ADR-0041](adr/0041-a-click-raises-the-windows-terminal-window-not-its-tab.md)); фоновая сессия Claude открывается консолью с `claude attach`; чат Claude Desktop по ссылке `claude://` и тред Codex Desktop по `codex://` | `windows-app/tests/console_window.rs`; `check.ps1`, щелчок по `conhost` и по фоновой сессии; `projects-check.ps1`, щелчок по чатам | `ClickFixtureTests`, `ReachFixtureTests`, `SessionFocusWindowsTests`, `GhosttyFocusTests`, `DesktopSessionLinkTests`, `BackgroundSessionAttachTests`; само окно и вкладка — руками |
| Глобальное сочетание клавиш | есть ([ADR-0055](adr/0055-windows-keeps-the-shortcut-as-a-virtual-key-under-its-own-key.md)) | тесты `src/shortcut.rs`, `windows-app/tests/global_shortcut.rs`; `settings-check.ps1` | `WidgetShortcutTests`, `WidgetShortcutControllerTests`, `ShortcutRecorderTests`, `ShortcutSettingTests`; регистрация в системе — руками |
| Рабочие копии и место на диске | есть, без очистки кэша ([ADR-0042](adr/0042-windows-offers-no-cache-cleanup-until-it-can-tell-the-cache-is-unused.md)) | `windows-app/tests/worktree_report.rs`, `disk_usage.rs`, `git_command.rs`; `settings-check.ps1` | `WorktreeDiskReportTests` (и её продолжение в `WorkingCopyInventoryTests.swift`), `WorktreeCacheCleanupTests` |
| Окно проектов и недавних чатов | есть ([окно](projects-windows.md)) | тесты `src/projects.rs`; `windows-app/tests/git_working_copy.rs`, `project_sessions.rs`; `projects-check.ps1` | `ProjectBrowserTests`, `ProjectSessionLookupTests`, `CatalogFixtureTests` |
| Обновление приложения | есть: Velopack и подпись ленты ([ADR-0046](adr/0046-windows-installs-per-user-without-administrator-rights.md), [ADR-0057](adr/0057-the-windows-update-feed-carries-an-ed25519-signature.md)) | `windows-app/tests/feed_key.rs`; `update-sandbox.ps1` | `task e2e-update`, `task probe-update`; список изменений — `ChangelogTests`, `ReleaseVersionTests` |
| Один экземпляр, запуск при входе | есть ([ADR-0047](adr/0047-a-second-windows-copy-wakes-the-first-and-exits.md)) | `windows-app/tests/channel.rs`, тесты `src/login.rs`; `check.ps1`, вторая копия; запуск при входе — руками | `SingleInstanceCoordinatorTests`, `UnixSocketIngressTests`, `HookIngressControllerTests`; запуска при входе на macOS нет, он в [плане реализации](implementation-plan.md) |
| Виджеты Центра уведомлений | не будет ([ADR-0053](adr/0053-windows-has-no-widget-on-the-widgets-board.md)) | — | нет |
| Восстановление сессий после перезапуска | есть: `src/memory.rs`, `windows-app` `session_memory`, хвост транскрипта при догоне | тесты ядра `history`, `memory_files`; `windows-app/tests/session_memory.rs`; `check.ps1`, перезапуск | `SessionSupervisorTests`, `SessionHistoryStoreTests`, `MemoryFilesRulesTests`, `RememberedWaitTests`, `SessionHostLivenessTests` |
| Завершение агента по клику | запуск без окна ([ADR-0051](adr/0051-a-headless-run-on-windows-ends-by-terminating-its-process.md)); закрытого терминала у Windows нет | `windows-app/tests/run_ending.rs`; `check.ps1` | `EndAgentDialogTests`, `HeadlessRunRowTests`, `ClosedTerminalRowTests`, `ClosedTerminalTests`, `ReachFixtureTests` |
| Скрытые запуски без окна | есть | тесты ядра `headless_runs`; `check.ps1` | `HeadlessRunsTests` |
| Карточка сессии при наведении | есть, без строки о том, куда ведёт щелчок | тесты `src/card.rs`; `check.ps1` | `SessionHoverCardTests`; слова карточки — `HUDRowLayoutTests`, `RowResourcesTests` |
| Маячок ожидающих чатов | есть | тесты `src/beacon.rs`; `check.ps1`; `settings-check.ps1` | `FullScreenDotTests` |
| Список ждущих чатов | есть, в [окне проектов](projects-windows.md) | тесты ядра `waiting_chats`; `projects-check.ps1`; `check.ps1`, щелчок по маяку | `WaitingChatsTests` |
| Другие папки агента | есть: `Add Folder…` ставит хуки, оттуда же читаются транскрипты и записи процессов | тесты ядра `agent_folders`; `windows-app` `transcript_files`; `check.ps1`, агент в добавленной папке | `AgentFoldersTests`, `ToolingCoordinatorTests`, `TranscriptLocatorTests`, `ClaudeSessionRegistryTests` |
| `×` на строке, уход закрытых сессий | есть | тесты ядра `lifecycle`, `presence`; `check.ps1`, снятие строки и уход закрытых | `SessionPresenceTests`, `HUDRowLayoutTests`, `HUDRowReuseTests`, `DiscoveredProcessRowTests`; уход закрытых — `SessionSupervisorTests` |
| Счётчики фоновой работы в строке | есть | тесты ядра `event_engine`, `widget_row_parts`; `settings-check.ps1`, `Rows` | `BackgroundWorkTests`, `BackgroundWorkRowTests` |
| Фоновая сессия `/bg`: одна строка, её терминал | есть: `src/background.rs` ([возврат к сессии](session-focus-windows.md)) | тесты ядра `fork`, `background_row`, `background_session`; тесты `windows-app` `background_sessions`; `check.ps1`; с настоящим `claude --bg` — руками | `SessionForkTests`, `BackgroundSessionRowTests`, `SessionSupervisorTests`, `BackgroundSessionAttachTests`; с настоящим `/bg` — руками |
| Предупреждение о нечитаемом транскрипте | есть | тесты ядра `widget_card`; тесты `src/rows.rs`; в окне — руками | `TranscriptFactIngestionTests`, `SessionSupervisorTests`, `HUDRowLayoutTests` |
| Пустой виджет с подсказкой подключить агента | есть | `check.ps1`; `settings-check.ps1`, мастер `Tooling` | `ToolingSetupTests`; шаги мастера — тесты ядра `agent_install` |
| Выбор порядка и вида строк | есть, страницы `Order` и `Rows` | тесты ядра `ordering`, `widget_row`; `settings-check.ps1` | `WidgetOrderTests`, `SessionOrderingTests`, `RowLayout*Tests`; страницы `Order` и `Rows` — руками |
| Повторное открытие приложения | вторая копия показывает виджет, а не `Projects & Recent`, как на macOS ([ADR-0047](adr/0047-a-second-windows-copy-wakes-the-first-and-exits.md)) | `check.ps1`, вторая копия | руками |
| Журнал событий для отладки | есть | тесты `windows-app` `event_log_file`; `settings-check.ps1` | `EventDebugLogTests` |
| Адреса `agentwatch://` | есть (`src/links.rs`) | тесты ядра `catalog_fixture`, `wire`; тесты `src/links.rs`; `projects-check.ps1`, передача первой копии; `update-check.ps1`, запись при установке | `CatalogFixtureTests` — разбор адреса; открытие страницы по нему — руками |
| Постоянная ссылка на отправитель | не нужна: хуки называют программы папки `current` ([ADR-0056](adr/0056-the-agents-hooks-name-programs-in-velopacks-current-folder.md)) | `update-sandbox.ps1` | `SenderLinkTests` |
| Запуск доверенной программы | ни на одной системе, после этапа 7 | — | проба `scripts/probe-trusted-program.py` |

Колонка macOS сверена с тестами 22 декабря 2026: около половины файлов прочитаны, у остальных
сверены названия самих тестов; где сказано «руками», теста нет. Опись приложения — в
[описи](research/app-inventory.md) на 7 декабря 2026; функция без строки здесь не попадёт в сверку.

Только macOS и переносу не подлежат: отказ от Mac App Store
([ADR-0020](adr/0020-not-in-the-mac-app-store.md)), Sparkle
([ADR-0023](adr/0023-the-update-goes-through-sparkle-signed-with-eddsa.md)) и сочетание клавиш
через Carbon ([ADR-0009](adr/0009-the-global-shortcut-goes-through-carbon.md)). У каждого на
Windows своё решение.

## Решения владельца от 14 декабря 2026

Делаются до первого слияния ветки в `main`, которое идёт после них:

1. Цифра памяти в строке на Windows — частный рабочий набор, как колонка «Память» Диспетчера
   задач, если Windows отдаёт его при ограниченном доступе к процессу; иначе — `PrivateUsage` с
   подписью в карточке. Отдаёт (замер: Windows 10.0.22621)
   ([ADR-0054](adr/0054-windows-counts-memory-as-the-private-working-set.md)). На Windows без
   `PROCESS_MEMORY_COUNTERS_EX2` (до 22H2 с обновлением сентября 2023 года) число остаётся
   `PrivateUsage`, и подписи о нём в карточке ещё нет — открыто. Карточка Windows пишет
   «Memory X» без скобки «(Y in RAM)» (`CardMemory::PrivateWorkingSet`, ADR-0054, «Последствия»).
2. Сочетание клавиш на Windows хранится своим ключом: виртуальная клавиша и модификаторы
   (`ctrl+alt+W`); ключ macOS не трогается — [ADR-0055](adr/0055-windows-keeps-the-shortcut-as-a-virtual-key-under-its-own-key.md)
   с замером смены раскладки. Сделано: регистрация при старте, меню, группа `Shortcut` с полем
   записи на `General`.
3. Доски виджетов Windows 11 нет — отказ в [ADR-0053](adr/0053-windows-has-no-widget-on-the-widgets-board.md) (шаг 6.5).
4. Страница `Menu Bar` на Windows называется `Tray Icon`; на macOS название прежнее, вариант
   ядру называет оболочка.
5. `Appearance` на Windows доводится до macOS: образцы — как настоящий виджет (панель темы,
   шаблон человека, живые лампы), и кнопки `Import…`, `Export…`, `New Theme` под заметкой.

Тогда же: проба плагина Claude в `~/.claude/skills/` владельца, один запуск со снятием; и папка
чата Claude Desktop на Windows берётся из `cwd` записи Claude Code
([рабочие копии на Windows](working-copies-windows.md), «Где открыть чат настольного клиента»).

Вид страниц сверяется с эталонными снимками macOS в репозитории: у каждой страницы — список того,
что обязано совпасть, и картинка Windows перед приёмкой сравнивается со снимком.

К шагу 6.1: пакет MSIX может прятать запись в `AppData\Roaming`. Процесс внутри пакета Claude
Desktop видит файл, который сам записал в `%APPDATA%\AgentWatch\`, а программа вне пакета его не
видит: запись легла в `%LOCALAPPDATA%\Packages\<пакет>\LocalCache\Roaming\` (замер: Claude.app
18.35363.2.0, Windows 10.0.22621). Манифест Claude не выключает виртуализацию записи
(`desktop6:FileSystemWriteVirtualization`), манифест Codex выключает (замер: Codex Desktop
26.1201.5006.0). Если Agent Watch будет пакетом MSIX, его настройки и файл правил защиты Git должны
писаться мимо виртуализации, иначе исполнитель, запущенный агентом вне пакета, их не прочтёт.

## Решения владельца к выпуску 0.8.0

Приняты 14 декабря 2026, после слияния ветки в `main` (`cf7658c`). 0.8.0 выходит, когда версию
Windows можно поставить целиком: серые страницы настроек сделаны, ошибки исправлены, установка и
обновление проверены.

1. Файлы выпуска Windows подписью Authenticode не подписываются: самоподписанный сертификат
   человеку на Windows ничего не даёт, SmartScreen предупреждает так же. ADR-0046 правится с
   причиной.
2. Обновление защищено своей подписью Ed25519 ленты Velopack, как EdDSA у Sparkle: Velopack сам
   проверяет только хэши из той же ленты. Закрытый ключ создаёт и хранит владелец.
3. Упаковщик — `vpk` на .NET 8 SDK, поставленном через winget.
4. Поддерживается Windows 11; Windows 10 не обещана.
5. [ADR-0040](adr/0040-windows-reads-no-other-processs-environment-for-now.md) пересматривается
   после 0.8.0 (решение 10 ниже), когда будет изучен Codex Desktop на Windows.
6. Плагин IDE на Windows — после 0.8.0. Отменено 23 декабря 2026: плагин удалён на обеих системах
   ([ADR-0068](adr/0068-a-click-raises-a-jetbrains-ide-not-its-tab.md)).
7. Сквозные сценарии с настоящими Claude Code и Codex идут в отдельных `CLAUDE_CONFIG_DIR` и
   `CODEX_HOME`; настоящие папки владельца не трогаются.
8. Владелец разрешил на этой машине: открыть ссылки `claude://` и `codex://` для проверки,
   щелчок по строке с агентом в Windows Terminal и установку выпуска. Второго монитора у
   владельца нет: он проверяется в Windows Sandbox, если она примет виртуальный монитор. Не
   приняла: драйвер виртуального монитора ставится, но сеанс песочницы видит только экран своего
   удалённого адаптера ([виджет на Windows](widget-windows.md), «Несколько мониторов»), так что
   второй монитор остаётся непроверенным.

22 декабря 2026, по сверке таблицы «Что есть сейчас», владелец решил:

9. До 0.8.0 Windows получает всё, что есть на Mac: восстановление сессий после
   перезапуска, щелчок в настольные клиенты по ссылкам `claude://` и `codex://`, лимиты и подписки,
   окно проектов и недавних чатов, список ждущих чатов, адреса `agentwatch://` и агентов без хуков.
10. Окружение и память чужого процесса в 0.8.0 не читаются: [ADR-0040](adr/0040-windows-reads-no-other-processs-environment-for-now.md)
    остаётся, к нему возвращаются после 0.8.0, с пробой на живом Codex Desktop.

## Этап 7. Сверка и выпуск

- Пройти таблицу «Что есть сейчас» по строкам на обеих системах: у каждой строки есть проверка.
- Сквозные сценарии с настоящими клиентами на Windows. Codex пройден: `codex exec` и сессия в
  консоли, где он спросил разрешение и получил ответ ([проверка виджета](widget-windows-check.md)).
  Claude Code пройден там же: `claude -p`, `claude --bg` со щелчком по строке, вопрос о разрешении с отказом и
  лимиты подписки. Их сценарии лежат в `native/windows-shell/paid` ([платные проверки](paid-checks.md));
  после переноса с настоящими агентами прошли четыре из 27.
- Установка на машине владельца. Пробный выпуск 0.7.99, собранный с ключом владельца, поставлен
  22 декабря 2026 с `--silent` и запущен из меню «Пуск»: файлы настроек Claude Code и Codex
  установка не изменила, а две открытые сессии Claude без хуков получили строки. Меню значка,
  запуск при входе и окно Windows Terminal проверены сценариями
  ([проверка виджета](widget-windows-check.md)). 0.8.0 опубликован 24 декабря 2026:
  пробный 0.7.112 через 6 секунд после запуска сам нашёл его на GitHub, скачал и запустился
  версией 0.8.0, а настройки и файлы хуков остались прежними.
- `README.md` и `TROUBLESHOOTING.md` для человека, который ставит приложение на Windows, написаны.
- Статья не нужна; список изменений пишет навык `release`.

## Что нужно от владельца

| Что | Для чего |
|---|---|
| Согласие на загрузку crates и на каждый [платный запуск](paid-checks.md) | Обновление Slint и библиотек, проверки с настоящей моделью |
| Запущенная сессия на Mac | Проверки macOS |
| Вернуться к [ADR-0040](adr/0040-windows-reads-no-other-processs-environment-for-now.md) (принято: окружение и папку чужого процесса не читать), когда будет изучен Codex Desktop на Windows: владелец просил не забыть | После 0.8.0 |

## Что известно и не сделано

Находки ревью, которые не исправлены, случаи одной системы с причиной и то, что ждёт сессии на
Mac, записываются в отдельном документе: [что известно и не сделано](windows-findings.md).
