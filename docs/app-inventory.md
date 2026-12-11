# Опись приложения macOS

Здесь — каждый файл `Sources/AgentWatchApp`: что в нём правило, которое можно проверить без AppKit и
без системы, а что рисование и вызовы системы, и в какой шаг [плана переноса на
Windows](windows-plan.md) он уходит. Это шаг 3.0 того плана; списки файлов шагов 3.1–3.4 взяты
отсюда. Чего здесь нет: как переносится уже общая логика — это [план переноса
ядра](rust-core-plan.md); сами правила и почему они такие — в документах о поведении.

Опись снята по коду ветки на коммите `bd189d7`: каждый файл прочитан целиком. Где правило уже есть
в `AgentWatchCore` или в `native/core`, в строке стоит «дубль». «Смешано» значит, что правило
читает систему посреди решения — часы, настройки, файл, экран, — и перед переносом его надо от неё
отделить.

## Файлы шагов 3.1–3.4

Файл стоит у шага, когда в нём есть правило этого шага; рисование того же файла уходит в этап 5.
Подробности о каждом — в описи ниже. Что шаг при переносе отдал другому шагу, записано в конце его
раздела, «Ушло дальше»; опись по файлам ниже остаётся снимком и не правится.

### 3.1 Строка виджета

- Модель строки и что в ней изменилось: `HUDRowModel`, `WidgetState`, `RowListUpdate`; в
  `HUDPanelController` — пропуск неизменного состояния и высота до восьми строк.
- Раскладка: `RowLayout` и его чтение из настроек `RowLayoutStore`; в `HUDSessionRowView` — что
  показать вместо имени по ширине; в `HUDSessionListView` — сколько строк скрыто сверху и снизу и
  высота списка; в `WidgetStyle` — размеры по масштабу.
- Тексты и значки: `WidgetText` — главная масса правил описи, `AgentIcons` (символ и подпись по
  виду активности), `WidgetResources` (цифра памяти и CPU в строке), `EndAgentDialog` (тексты
  вопроса и когда он сжимается в строку), `HUDEmptyStateView` с `toolingComplaint` из
  `ToolingText` — какая жалоба у пустого виджета.
- Лампа и карточка: в `SessionLamp` — вид лампы по фазе; в `SessionHoverCard` — когда карточка
  появляется и где стоит; в `WidgetBackground` — тёмный или светлый текст по контрасту.
- Ушло дальше: сколько строк скрыто за краем и где стоит карточка — в шаг 3.8; жалоба пустого
  виджета — в шаг 3.5; сколько имени помещается, размеры `WidgetStyle` и контраст
  `WidgetBackground` — оболочке или решению владельца о типе цвета.

### 3.2 Меню и значок

- Строки и сводка: `MenuSessionLines`, `MenuBarSummaryText`, `SessionAttentionAppearance` (имя,
  символ и фраза сводки каждого уровня внимания), в `StatusMenu` — порядок строк меню, строка
  лимитов и строка машины.
- Значок: `MenuBarIcon` (ячейки, сетка, глубина дыхания), `MenuBarSphere` (доли состояний на
  сфере и когда она качается), `MenuMarks` (кадр значка в строке меню); в `AppDelegate` — когда
  значок перерисовывается.
- Из соседних шагов: настройки меню в `WidgetSettings`, цвет состояния в `WidgetTheme`.
- Ушло дальше: ячейки значка, выбор цвета сферы и когда значок перерисовывается — в шаг 3.4;
  настройки меню и значка — в шаг 3.3; символы, ширины и рисование — в шаг 5.4.

### 3.3 Настройки

- Файл и его заполнение: `PreferenceFile` (плоский JSON, засев умолчаний, нечитаемый файл
  откладывается в сторону), `PreferenceDefaults`.
- Модели с ключами и умолчаниями лежат по своим файлам: `WidgetSettings`, `RowLayoutStore`,
  `HUDPlacement` (место и размер виджета), `ResourceMonitor` (ключи `resources.*`),
  `AppUpdater`, `WidgetShortcut` и `ShortcutRecorderButton` (сочетание и что значит каждое
  нажатие при записи), `ShortcutText`, `GeneralPane` (подпись срока хранения закрытых сессий).
- Модель окна настроек: `SettingsModel`; демо порядка `SessionOrderDemo` и тексты порядков в
  `OrderPreviewPlayer`.
- Ушло дальше: `HUDPlacement` — в шаг 3.8, и вместе с точками туда же его переход по файлу
  настроек (`sizeFollowsSessions`); `WidgetShortcut`, что значит каждое нажатие в
  `ShortcutRecorderButton` и `ShortcutText` — в шаг 5.7; правка темы в `SettingsModel` и подписи
  фаз для ламп — в шаг 3.4; история страниц окна настроек и образец строки `SampleSession` — в
  шаг 5.5; кого будить при каждой настройке (`settingChanged` в `AppDelegate`) — в шаг 5.2.

### 3.4 Темы

- Тема как данные: `WidgetTheme` (чтение файла, цвета, сфера, источник цвета состояния),
  `ThemeTiming` (числа анимаций с диапазонами), `LampScheme` (лампы по фазам и их умолчания),
  `NSColorHex` (цвет в `#RRGGBB(AA)` и обратно).
- Хранилище: `ThemeStore` — уникальное имя, имя файла, когда тему можно сохранить и удалить.
- Тема на экране: `ThemeInUse`; что от темы берут `WidgetBackdrop`, `WidgetBackground`,
  `SessionLamp` и `SessionAttentionAppearance`.
- В окне настроек: доступность полей в `ThemeEditorPane`, подписи в `AppearancePane` и
  `TimingPane`, выборки примеров в `ThemePreviews`.
- Ушло дальше: запись файла темы (`ThemeStore.encode`) и вывод темы — до пробы `.sortedKeys`;
  что заменять в имени файла темы на Windows — решение владельца в шаге 5.2; `NSColorHex` в части
  создания цвета, смешение и стекло `WidgetBackdrop` — в шаг 5.3; `ThemeInUse` как глобальное
  значение — оболочке, ядро получает тему и фазы аргументом; образцы строк `SampleRowsPreview` и
  ширина редактора — в шаг 5.5.

### Правила вне шагов 3.1–3.4

Опись нашла правила, которые не ложатся ни в один из четырёх шагов. Они собраны в шаги 3.5–3.8
[плана переноса на Windows](windows-plan.md):

- 3.5 Страница Tooling: `ToolingReport` — уже чистые данные, его держит в приложении только имя
  агента из `AgentIcon`; правила `ToolingModel` системы не зовут, но живут в модели SwiftUI; `ToolingText`; `AgentHeardStore` — файл
  `agents-heard.json` с ключами «агент@метка» и правило писать его не чаще раза в минуту.
  Ушло дальше: раздел IDE в `ToolingReport` и `ToolingText` — в шаг 5.6; `ToolingPane` и визит,
  который забывает ошибку, — в шаг 5.5; что делает нажатие, папки агентов и состояния для жалобы
  в `ToolingCoordinator` — в шаг 5.7. Правило записи файла сравнивает с моментом в памяти, а не с
  записанным: события чаще раза в минуту файл не переписывают вовсе
  ([страница Tooling](rust-core-tooling.md)).
- 3.6 Решения о сессии вне движка: `SessionReach` (что даст клик и когда в силе вопрос о
  завершении агента); в `SessionSupervisor` — когда нужно обслуживание, работает ли Claude, пары
  процесс–сессия, тексты журнала; в `SessionHostRegistry` — маршрут фокуса по приложению и
  «процесс под этим номером ещё тот агент»; `WaitingChats` (отбор, порядок и поиск ждущих
  чатов); каталог чатов в `ProjectBrowser`; строка журнала в `HookIngressController`; пределы
  журнала событий в `EventDebugLog`.
  Ушло дальше: как `SessionHostRegistry` находит маршрут у Ghostty и IDE, сигнал, устройство и их
  слова — в шаг 5.6; маршрут у настольных клиентов, открытие фоновой сессии и запись Claude Code
  о процессе — тоже в шаг 5.6; запись журнала на диск — в
  шаг 5.2; окно журнала и окно вопроса — в шаг 5.4; щелчок в `ProjectBrowser`, переживающий
  перечитывание, — в шаг 5.7 ([решения о сессии](rust-core-decisions.md)).
- 3.7 Когда читать и когда писать: план чтения транскриптов в `TranscriptWatcher`, вопросы Codex
  с конца транскрипта в `CodexQuestionRecovery`, `SessionRecordWatcher`, расписание замеров в
  `ResourceMonitor`, когда переписывать память сессий в `SessionHistoryStore`, тексты страниц
  `ResourcesPane` и `UsageProfilesView`.
  Ушло дальше: таймеры, потоки чтения и сами файлы — в шаг 5.2; вызов описания сессии по хвосту
  файла (правило — в ядре, `session_description`) и имя потока Codex (`CodexThreadIndex`) для догона, квота Codex
  по папке (`CodexProfileUsage`) — в шаг 4; переключатели страниц — в шаг 5.5
  ([когда читать и писать](rust-core-reads.md)).
- 3.8 Геометрия окон над готовыми прямоугольниками: края и изменение размера в
  `WidgetEdgeHighlight`, выбор экранов и покрытие экрана окнами в `FullScreenDot`, место виджета
  в `HUDPlacement`, место карточки в `SessionHoverCard`, скрытые строки в `HUDSessionListView`.
  Прямоугольники экранов и окон даёт оболочка.
  Ушло дальше: светящийся край под указателем, перетаскивание в ходу, замок размера и контейнер
  виджета в `WidgetEdgeHighlight`, высота по числу сессий (`selfSizedHeight`), панель, кнопка,
  меню и вращение маяка в `FullScreenDot`, списки экранов и окон — в шаг 5.3
  ([геометрия окон](rust-core-windows.md)).

Разбор `product-info.json` в `JetBrainsInstallation` от системы не зависит и уходит в шаг 5.6
вместе с остальным о IDE.

## Что мешает разделению

- Цвет хранится как `NSColor` прямо в правилах: `LampStyle`, `LampScheme`, источник цвета
  состояния в `WidgetTheme`, акцент уровня внимания, контраст в `WidgetBackground`. Шаг 3.4 своего
  типа цвета не завёл: в ядре цвет остаётся текстом `#RRGGBB(AA)` из файла темы, а разбор hex из
  `NSColorHex` перенесён как есть ([темы](rust-core-themes.md)).
- Тема на экране — глобальное значение `ThemeInUse`, которое читают изнутри правила: задержка
  карточки, шаг демо, глубина затемнения лампы, длительности обводки. Тема должна приходить
  аргументом.
- Ширины и высоты мерит AppKit: `labelWidth`, `fittingSize`, живые поля в `WidgetStyle`. Ядро
  может принять только уже измеренные числа.
- Внешний вид системы и её версия решаются посреди правила: `ThemeStore.isDark`,
  `materialNote` и стекло только с macOS 26. Их надо передавать параметром.
- Сочетание клавиш записано кодами клавиш macOS (`opt+cmd+13`, коды 51, 53, 109 в текстах).
  Файл настроек с ним не переносится между системами: нужна запись по имени клавиши или таблица
  на каждую систему.
- Переход между версиями настроек спрятан в чтении: `HUDFrameStore.sizeFollowsSessions`
  толкует отсутствие ключа по тому, сохранён ли размер. Засев, написанный заново без этого
  правила, запишет «следовать» тем, кто размер выбрал.
- Одно правило в нескольких местах: масштаб зажимается в `WidgetSettings` и в `WidgetStyle`;
  кривая дыхания, приподнятый косинус, — в `MenuBarIcon` и в `MenuMarks`; «процесс ещё тот агент» — в
  `SessionHostRegistry` и в `SessionSupervisor`.
- `SessionSupervisor` (1325 строк) и `SessionHostRegistry` сплетают решения с таймерами и
  вызовами системы через замыкания: до переноса их надо разделить на решение и исполнение.
- Уже перенесённое повторено в приложении, а не в `AgentWatchCore`: решение о профиле защиты
  Git (`GitHookInstaller`, в ядре — `git_hook_profile`) и решения установщика агентов
  (`ToolingInstaller`, в ядре — `agent_install`). Их заменяет этап 4.

## Опись по файлам

«Куда» — шаги плана переноса на Windows: 3.1–3.8 — общие модели, 4 — файл зовёт то, что уже
есть в ядре, 5.2–5.7 — оболочка, 6 — поставка и обновление, mac-only — только macOS.

| Файл | Строк | Что в нём | Правило без системы | Система и рисование | Куда |
|---|---|---|---|---|---|
| AgentHeardStore.swift | 169 | Файл agents-heard.json: когда что-то приходило из каждой папки агента и куда хуки ставило само приложение. | HeardFolder.key/parse — ключ «агент@метка» и его разбор; delivery — arrived/nothingSinceInstall/unknown (дубль: HookDelivery в agent_install); record — переписывать файл не чаще раза в 60 с, кроме часов назад (смешано: файл) | FileManager, JSONEncoder/Decoder, atomic write в Application Support | 3.5 (память «слышали ли агента из папки», рядом с agent_install), 5.7 |
| AgentIcons.swift | 131 | Иконка агента из установленного приложения и SF-символы для видов активности в строке. | ActivityIcon.symbolName — символ по ActivityKind; ActivityIcon.name(for:count:) — «2 shell commands», без числа у compaction/advisor/elicitation; AgentIcon.name — «Claude Code»/«Codex»; цвет-заглушка по агенту | NSWorkspace (иконка по bundle id), NSImage, NSBezierPath, кэш по размеру | 3.1, 5.3 |
| AgentWatchMain.swift | 49 | Точка входа: режим --git-hooks из командной строки, иначе проверка единственного экземпляра и запуск NSApplication. | разбор аргументов --git-hooks <status/install/remove> <агент> <абсолютный путь> | NSApplication, FileHandle.standardError, exit, SingleInstanceCoordinator, LocalControlSender | 5.2, 5.7 |
| AppDelegate.swift | 901 | Сборка приложения: хранилища, супервизор, виджет, меню, иконка, настройки, маяк, проекты и разводка смен настроек. | settingChanged — кого будить при каждой WidgetSetting; updateMenuBarIcon — перерисовка лишь при смене счётчиков или фаз (SessionAttentionCounts, isRedrawn); слияние defaultValues перед seed; usageLimits + Codex по умолчанию (смешано: всё внутри AppKit-класса) | NSStatusItem, NSOpenPanel, NSApplication, KVO effectiveAppearance, Task.detached, DispatchQueue, снимки окон в DEBUG | 5.2, 5.4, 3.2, 3.3 |
| AppearancePane.swift | 89 | SwiftUI-страница «Внешний вид»: тема, режим, размер виджета, образец строк. | themeNote — какая подпись под темами (ошибка, нечитаемые файлы или пояснение); scale — ближайший из offeredScales к сохранённому | SwiftUI Form/Picker | 5.5, 3.4 |
| AppUpdater.swift | 193 | Обновление через Sparkle: тихая проверка через 5 с после запуска, ручная проверка, заметки к версии. | checksOnLaunch — в dev-сборке всегда нет, иначе настройка (по умолчанию да); defaultValues; ownVersion только у .app; заметки через Changelog.unseen (дубль: Changelog в AgentWatchCore) | Sparkle SPUUpdater/SPUStandardUpdaterController, NSAlert, Bundle, Task.sleep, переменные окружения | 6, 3.3 |
| ChangelogText.swift | 80 | Непросмотренная часть CHANGELOG.md в виде NSAttributedString для окна Sparkle. | shape — «## [x] - d» → «x — d» жирным, «###» жирным, «- »/«* » → «• », интервалы абзацев; строки через Changelog.logicalLines (дубль: Changelog) | NSAttributedString, NSFont, NSParagraphStyle, AttributedString(markdown:) | 6 |
| ClaudeUsageFeed.swift | 152 | Лимиты плана Claude: чтение ~/.claude.json при изменении и редкий запуск Claude Code по политике. | tick — читать лишь при новой дате изменения, недописанный JSON перечитать позже; probeIfDue — когда запускать (дубль: ClaudeUsageProbePolicy/claude_usage), какие ответы останавливают опрос; live — не запускать файл внутри .app (смешано: файл, часы) | FileManager атрибуты, Data(contentsOf:), DispatchQueue.global, ClaudeUsageProbe (запуск процесса) | 4 (claude_usage), 5.2 |
| ClosedTerminal.swift | 94 | Освобождение агента с закрытым терминалом: сброс непрочитанного вывода pty или SIGHUP цепочке процессов. | isTerminalDevicePath — только /dev/ttysN; mayHangUp — не 0/1/отрицательные и не свой pid; releaseCommand/hangUpCommand — текст команды для ручного запуска; hangUp — ESRCH не у первого процесса не ошибка | Darwin open/tcflush/kill/getpid | 5.6, mac-only частично (/dev/ttys и tcflush — Unix; на Windows ConPTY устроен иначе) |
| CoalescedWork.swift | 50 | Работа, запрошенная много раз за оборот run loop, выполняется один раз. | isPending — схлопывание повторных запросов | DispatchQueue.main, autoreleasepool | 5.3 |
| CodexQuestionRecovery.swift | 73 | После перезапуска читает транскрипт Codex с конца и находит вопросы, оставшиеся без ответа. | read — конец на границе строки, блоки с удвоением до предела записи, новейший факт решает: вопрос → открыт, ответ → закрыт, прерывание или новый ввод → все закрыты (смешано: FileHandle); разбор через TranscriptReader (дубль: transcript_reader) | FileHandle seek/read | 3.7 (восстановление вопросов Codex по хвосту транскрипта), 4 |
| EndAgentDialog.swift | 318 | Вопрос «завершить агента?» поверх виджета для сломанной сессии или headless-запуска. | heading/explanation — тексты по EndAgentReason и имени сессии; fullLayout/isCompact — полная раскладка или одна строка, если не влезает; whole/half — длины в целых точках; OneAnswer — принимается только первый ответ | NSView, NSTextField, NSButton, CALayer, NSAppearance, hitTest/mouseDown | 5.3, 3.1 |
| EventDebugLog.swift | 167 | Журнал отладки событий: 500 записей в памяти и файл event-debug.log ограниченного размера. | boundedEntry — обрезка до 1024 байт по границе UTF-8 с «…», без переводов строк; append — дописывать до 1000 строк, потом переписать, после сбоя ждать 500 записей; storedEntries — хвост 1 МиБ с первой целой строки (смешано: файл, часы в makeEntry) | FileManager, FileHandle, права 0600/0700, DateFormatter | 3.6 (ограничение журнала событий), 5.2 |
| EventDebugWindowController.swift | 85 | Окно «Event Debug» с текстом журнала. | хранить в окне не больше maximumEntryCount записей (через EventDebugLog.boundedEntry) | NSWindow, NSTextView, NSScrollView, NSApplication.activate | 5.4 |
| FullScreenDot.swift | 263 | «Маяк ожидания»: кружок со счётом ждущих чатов в углу экрана, в том числе над полноэкранными окнами. | targetScreens — где показывать (выкл или 0 → нигде, allModes → везде, иначе полноэкранные); isCovered — закрыт ли экран окнами одного процесса сверху донизу с учётом выреза; frame — место кружка; showCount — «99+» и подпись | CGWindowListCopyWindowInfo, NSScreen, NSPanel, уведомления NSWorkspace, CALayer/CABasicAnimation, NSMenu, рисование | 5.3, 3.8 (выбор экранов и покрытие экрана окнами — правило над прямоугольниками) |
| GeneralPane.swift | 188 | SwiftUI-страница «Основные»: виджет, сочетание клавиш, headless, закрытые сессии, транскрипты, обновления. | ClosedSessionRetention.settingsTitle — «Keep until dismissed», секунды до 120, дальше минуты | SwiftUI Form, NSViewRepresentable ShortcutRecorderButton | 5.5, 3.3 |
| GhosttyScripting.swift | 116 | Управление Ghostty через Apple events: список терминалов, фокус, новая вкладка с набранной строкой. | isTypeable — только буквы, цифры, пробел, _ - . и не длиннее 200; openTab — новый терминал = разность id до и после, иначе новое окно; проверка id (дубль: GhosttyFocus.isAddressableTerminalID) | NSAppleScript, NSAppleEventDescriptor | 5.6, mac-only (Ghostty под AppleScript есть только на macOS) |
| GitHookInstaller.swift | 200 | Установка, проверка и удаление хука Git-защиты в settings.json Claude и hooks.json Codex. | edit — absent/registered/needsRepair, свой ли хук (текущий и старый формат, перенесённый бандл), у Codex пустая группа вместо удаления (дубль: git_hook_profile); checkLocation — AppTranslocation или том только для чтения → отказ; команда-обёртка с таймаутом 8 с | FileManager, JSONSerialization, statfs, flock, BoundedCommand (/bin/bash --check), atomic write | 4 (git_hook_profile), 5.7 |
| GitProtectionPane.swift | 409 | SwiftUI-страница Git-защиты: выключатель, профили, правила веток по операциям и репозиториям, предпросмотр ветки. | previewResult — уровень и причина для ветки (защищена ли, зависит ли от ветки по умолчанию на удалённом); edit — вставить/сдвинуть/удалить правило в общем или репозиторном списке, пустой набор → nil; canAddRule | SwiftUI, fileImporter, Task.detached, GitProtectionRules load/save, GitDeletionPreview (вызов git) | 5.7 |
| GitProtectionProfiles.swift | 119 | Строки профилей агентов в Git-защите: состояние хука и кнопки установить/починить/удалить. | status — заголовок и цвет по GitHookInstaller.State; displayPath — «~/имя» для папки по умолчанию; кнопка и подсказка по состоянию и агенту | SwiftUI, Task.detached, Bundle.main | 5.7 |
| GitProtectionRuleEditor.swift | 197 | Листы правки правила ветки и правила по умолчанию. | saveRule — шаблоны через пробел, имя следует за шаблонами, если совпадало; уровень по умолчанию (операции или .name для репозитория); choices без none для репозитория; consequence — текст при ослаблении; заголовки GitBranchOperation/GitCheckLevel/DefaultRule | SwiftUI sheet, alert | 5.7 |
| GlobalShortcutRegistrar.swift | 157 | Регистрация глобального сочетания клавиш через Carbon. | register — не больше одного сразу, OSStatus → ShortcutRegistrationOutcome (alreadyOurs/refused); carbonModifiers — маска модификаторов | Carbon InstallEventHandler/RegisterEventHotKey/GetEventParameter | 5.7 |
| HeadlessRun.swift | 27 | Завершение headless-запуска сигналом SIGTERM. | mayTerminate — pid больше 1 и не свой; terminateCommand — «kill pid» для ручного запуска | Darwin kill/getpid | 5.6, 5.2 |
| HookIngressController.swift | 126 | Приём событий хуков с локального сокета: запуск, остановка, разбор пришедшего. | handle — ошибка → лог, просьба показать экземпляр → reveal (дубль: LocalAgentWatchControl), иначе ingest; describe — строка лога «Источник · id · вид · from агент»; поколение отбрасывает запоздавшее | UnixSocketIngress, DispatchQueue.main | 5.2, 3.6 (describe — текст строки журнала событий) |
| HUDContentContainer.swift | 137 | Контейнер виджета: тело, диалог и слой краёв, отслеживание ухода указателя. | — | NSView, NSTrackingArea, NSAnimationContext | 5.3 |
| HUDEmptyStateView.swift | 108 | Пустой виджет: «No active sessions» или жалоба с кнопкой «Connect Agent →». | при жалобе — её текст основным цветом и кнопка настройки, иначе «No active sessions» вторичным цветом | NSView, NSStackView, NSTextField, NSButton, Auto Layout | 5.3, 3.1 |
| HUDNavigation.swift | 53 | Кнопки «Projects» и «Settings» внизу виджета. | — | NSStackView, NSButton, Auto Layout | 5.3 |
| HUDPanel.swift | 148 | Окно виджета: панель, не берущая фокус, и пульсирующая обводка. | hasUsableHighlightGeometry — конечные положительные размеры; длительности пульса из ThemeInUse.timing | NSPanel, CAShapeLayer, CABasicAnimation, DispatchQueue | 5.3 |
| HUDPanelController.swift | 841 | Контроллер виджета: состояние, строки, карточка наведения, диалог, таймеры, размер и место окна. | render — пропуск неизменного WidgetState; holdingPlaces под указателем (дубль: SessionOrdering); таймер только при tracksFreshness (дубль: SessionFreshness); ближайший срок (дубль: SessionPresence.dismissal); автовысота до 8 строк не ниже минимума; диалог только для terminalClosed/headless | NSWindowController, NSPanel, Timer, NSScreen, HUDPlacement, HUDFrameStore | 5.3, 3.1, 4 |
| HUDPlacement.swift | 181 | Место виджета на экране и хранилище его места и размера (HUDFrameStore). | origin — экран по сохранённой точке, иначе правый верхний угол; clamped — к краям с отступом; centeredOrigin — центр для сброса; sizeFollowsSessions — миграция: нет ключа → следует, если в файле нет размера; save(size) выключает следование; минимум 200×84 | NSPoint/NSSize/NSRect как типы; PreferenceFile | 3.3, 5.3 |
| HUDRowModel.swift | 77 | Модель одной строки виджета, по равенству которой решается «перестроить строку или оставить». | HUDRowModel — что видно в строке без счёта секунд; texts — слова строки ядром через мост (RowTextCore, один запрос на перерисовку, models(of:)); flexibleText из них; dismissal — дубль: SessionPresence.dismissal (presence); showsResources = наблюдение ∧ шаблон показывает ресурсы ∧ WidgetResources.canMeasure | — (только Foundation Date) | 3.1 |
| HUDSessionListView.swift | 829 | Список строк виджета: пересборка изменившихся строк, бейджи «+N», блок лимитов, высота. | canShow — когда список не годится; apply через rowListUpdate; refreshTimers — таймеры всех строк одним запросом к ядру; selfSizedHeight — высота по числу сессий; hiddenRows (доля 0.3) — скрыто сверху и снизу; orderedForDisplay — дубль: SessionOrdering; лимиты: по source, не больше 2 | NSScrollView, NSStackView, Auto Layout, NotificationCenter, CALayer; usageHeight меряет fittingSize | 3.1, 5.3 |
| HUDSessionRowView.swift | 1009 | Вид строки виджета: части по шаблону, таймер, лампа, счётчики, ресурсы, ×, клик или перетаскивание. | слова частей, счётчиков и контекста — из HUDRowModel.texts (ядро); chooseTitleDisplay — полное/обрезка/буква/скрыто по ширине; hoverRect — наведение до ×; timerColor (дубль: SessionFreshnessEvaluator); flexibleIndex; dragThreshold 4 pt; dress — шрифт и цвет по части; widestLoad ≤999% (смешано: ProcessInfo) | NSStackView, NSTextField, SF Symbols, NSTrackingArea, NSEvent, performDrag, NSAccessibility, CALayer | 3.1, 5.3 |
| IDEPluginFiles.swift | 45 | Читает ответ IDE-плагина и находит подготовленный файл плагина в папке поддержки. | — (только вызовы ядра: IDEPluginReply.parse, IDEPluginInstallation.stagedPlugin, AgentWatchPaths) | FileManager.contentsOfDirectory, Data(contentsOf:) | 5.6, 4 |
| JetBrainsIDEs.swift | 120 | Ищет IDE JetBrains по бандлам в /Applications, ~/Applications и среди запущенных. | installed — одна IDE на dataDirectoryName, запущенная выигрывает, запущенные первыми, затем по имени (смешано: FileManager, NSWorkspace); candidateBundles — один уровень вглубь, симлинки разрешены; name — имя + версия | NSWorkspace.runningApplications, FileManager, URL.resourceValues | 5.6 |
| JetBrainsInstallation.swift | 101 | Что бандл IDE JetBrains говорит о себе: product-info.json, URL-схема, демон, ответ на ping. | product — разбор product-info.json, dataDirectoryName обязателен (смешано: чтение файла); productScheme — первая непустая CFBundleURLSchemes (смешано: Info.plist); hasAnsweredPing — есть ли файл ответа | Data(contentsOf:), JSONSerialization, PropertyListSerialization, FileManager | 5.6 (разбор product-info.json не зависит от системы) |
| LampScheme.swift | 131 | Схема ламп: стиль лампы по фазе (цвет, движение, второй цвет, период) и её умолчания. | SessionPhase.defaultLampStyle — таблица умолчаний для 11 фаз; LampScheme.init — недостающие фазы берут умолчание; isDefault — сравнение с умолчанием по hex; LampStyle.animationCycleRange 0.5…10 с | NSColor как тип хранения цвета | 3.4, 3.3 |
| MenuBarIcon.swift | 348 | Значок строки меню «счётчики»: ячейки по состояниям, сетка, рисование глифов и цифр. | MenuBarIconStyle; MenuBarIconCell.cells — дыхание только при .dim, fadeTo только при .gradient с другим цветом; breathDepth — needsPerson глубже; MenuBarIconGrid.columns — раскладка 1–4 ячеек; breathFraction — приподнятый косинус; ширины колонок (смешано: NSFont) | NSImage lockFocus, SF Symbols, NSFont, destinationOut, ThemeInUse | 3.2, 5.4 |
| MenuBarIconView.swift | 399 | Вид в кнопке статус-элемента: слой на ячейку, анимации дыхания, цвета, ореола, качания, вздутия. | show — перерисовка только при смене ячеек, стиля или движения, вздутие только при смене счётов; itemLength — квадрат для сферы, ширина + 2 для сетки; onTheClock — привязка к целым периодам | CALayer, CABasicAnimation, CATransaction, NSStatusItem, NSButton.image, effectiveAppearance, backingScaleFactor | 5.4 |
| MenuBarPane.swift | 119 | Панель настроек «Строка меню» на SwiftUI: стиль значка, состояния в значке и в меню, строк до прокрутки, детали меню. | Последнее состояние в значке нельзя выключить (.disabled при count == 1); диапазон из WidgetSettingsStore.menuSessionsBeforeScrollingRange; ресурсы доступны только при watchesResources | SwiftUI Form/Picker/Toggle/Stepper, SettingsModel | 5.5 |
| MenuBarSphere.swift | 280 | Значок «сфера»: доли состояний, раскраска по пикселям, свет, пустое кольцо. | MenuBarSphereShare.layout — needsPerson ≥ ½, прочие ≥ 1/12, остаток по счётам, углы от 12 часов; draw — пусто → кольцо, качание при needsPerson/working, дыхание ореола только при needsPerson; paint — арифметика цвета (в битмап) | NSBitmapImageRep, NSImage, NSBezierPath, NSColor | 3.2, 5.4 |
| MenuBarSummaryText.swift | 27 | Строка-сводка для меню, подсказки значка и VoiceOver: счёты состояний словами. | MenuBarSummaryText.line — нули выпускаются, части через « · », пусто → «No active sessions»; фразы из summaryPhrase (SessionAttentionAppearance.swift, приложение) | — | 3.2 |
| MenuBrokenSession.swift | 67 | Вопрос «завершить агента?» как строка меню на месте строк сессий (MenuEndAgentQuestionView). | mouseUp — нажатие на одной кнопке и отпускание на другой не выбирает ничего; без нажатия решает отпускание | NSView, NSEvent mouseDown/Up, hitTest, EndAgentDialog | 5.4 |
| MenuMarks.swift | 143 | Анимирует значки состояний в строках меню, пока меню открыто, 12 кадров/с. | MenuMarkAnimator.frame — приподнятый косинус: dim → альфа 1 − breathDepth·p, gradient → смешение цветов; runIfWanted — таймер только при открытом меню и движении; NSColor.mixed — смешение в sRGB | Timer в RunLoop .common, CACurrentMediaTime, NSImage SF Symbols | 5.4, 3.2 |
| MenuSessionLines.swift | 94 | Какие сессии перечисляет меню и что написано в каждой строке. | menuSessionLines — только counted и выбранные состояния; headless: досягаем → «end it…» с вопросом, нет → недоступна; terminalClosed так же; menuSessionName — заголовок, иначе «[still no name] in <проект>» | — (reach приходит замыканием) | 3.2 |
| MenuSessionList.swift | 229 | Прокручиваемый список сессий в одной строке меню: подсветка, клик, стрелки пропускаются. | высота = min(строк, visibleCount)·22, scrolls = строк > visibleCount; rowIndex — строка под точкой; choose — только доступные; isLit = hover ∧ enabled; ширина ≥ 200 | NSScrollView, NSTrackingArea, keyDown (Carbon kVK_*), NSBezierPath, NSFont.menuFont, NotificationCenter | 5.4 |
| MenuSummaryView.swift | 57 | Заголовок меню со сводкой и цифрой ресурсов агентов, нарисованный неотличимо от системного. | — | NSView, NSTextField, Auto Layout, NSFont, метка доступности | 5.4 |
| NSColorHex.swift | 61 | Перевод NSColor в «#RRGGBB(AA)» и обратно. | srgbHex / srgbHexWithAlpha — AA только при неполной непрозрачности; init?(hex:) — только 6 или 8 шестнадцатеричных цифр, иначе nil; init(sRGB:) — литерал из исходника с precondition | NSColor, usingColorSpace(.sRGB) | 3.4, 3.3 |
| OrderPane.swift | 116 | Панель настроек «Порядок»: выбор порядка строк, перестановка блоков, живой предпросмотр. | OrderPreview.caption — подпись под предпросмотром по SessionOrder | SwiftUI Form/Picker/ReorderTable, NSViewRepresentable, Auto Layout | 5.5 |
| OrderPreviewPlayer.swift | 281 | Проигрывает выдуманный список в предпросмотре порядка: шаг каждые 2 с, строки скользят. | settingsTitle/settingsExplanation для SessionOrder и SessionBlock — тексты; сброс демо при смене порядка или блоков; играть, только если показан и SessionOrderDemo.plays; порядок — дубль: SessionOrdering; dismissal — дубль: SessionPresence | Timer, NSAnimationContext, CAMediaTimingFunction, CALayer | 5.5, 3.3 |
| PreferenceDefaults.swift | 11 | Протокол: хранилище называет умолчания своих ключей. | PreferenceDefaults.defaultValues — договор «файл настроек всегда полон» | — | 3.3 |
| PreferenceFile.swift | 209 | Файл settings.json: плоский JSON, чтение, запись, засев умолчаний, нечитаемый файл в сторону. | seed — только отсутствующие ключи; replace — сброс; strings — не-строки пропускаются; нечитаемый файл не перезаписывается, а уходит в «.unreadable-<время>-<uuid>» (смешано: FileManager, Date, UUID) | FileManager, JSONEncoder/Decoder, ISO8601DateFormatter, атомарная запись | 3.3, 5.2 |
| ProjectBrowser.swift | 388 | Окно «Projects & Recent»: чаты по проектам, фильтры, поиск, профили, открытие чата. | ProjectBrowserFilter.includes (quiet — дубль: SessionFreshnessEvaluator); Catalog.visible — область, сортировка (завершённые вниз, свежие выше), Recent ≤ 20; matchesSearch; WatchDestination — разбор agentwatch://; update — когда перечитывать диск | NSWindowController, Spaces, NSScreen, NSWorkspace.open, SwiftUI, GitWorkingCopy.read | 5.7, 3.6 (каталог проектов) |
| ResourceHistoryStore.swift | 73 | Хранит пиковые память и CPU сессий в session-resources.json между запусками. | sessionsChanged: какие сессии закончились (watched − open) и когда писать файл; форма файла — дубль: memory_files::resource_history_file; ResourceHistory — дубль: resource_history | FileManager, JSONEncoder/Decoder, Data.write(.atomic), AgentWatchPaths | 4, 5.2 |
| ResourceMonitor.swift | 256 | Настройки resources.* и монитор, раз в 5 с замеряющий процессы агентов. | ResourceSettings: ключи, умолчания; расписание (shouldSample, свежесть, generation, лог раз в 60 с, summary) и report — ядром через мост: resource_monitor, resource_attribution | Timer (.common), Task.detached, DispatchTime, ProcessResourceSampler, PreferenceFile | 3.3, 3.7 (расписание замеров), 5.2 |
| ResourcesPane.swift | 104 | SwiftUI-страница Resources: переключатели и таблица «This Mac now». | lines(report:isOn:isReading:): семь строк в одном порядке, Off / Reading… / No session open / Not read по состоянию; числа — дубль: resource_figures (ResourceFormat) | SwiftUI Form, Toggle, LabeledContent | 5.5, 3.7 (текст страницы ресурсов) |
| RowLayout.swift | 247 | Шаблон строки виджета: части, гибкая часть, стили имени, модели, контекста и ресурсов. | canGiveWay и починка init — ядром через мост: widget_row (RowTemplateCore); standard записан и здесь, на случай, когда ядро не ответило; changing; texts(of:) — слова строк списка одним запросом к ядру | — | 3.1, 3.3 |
| RowLayoutStore.swift | 111 | Чтение и запись шаблона строки в ключи rowLayout.* файла настроек. | layout и values(of:) — ядром через мост: widget_row (RowTemplateCore); store отдаёт ядру значения ключей и пишет его ответ целиком | PreferenceFile (settings.json) | 3.3, 3.1 |
| RowListUpdate.swift | 49 | Разница между двумя списками моделей строк по сессии. | rowListUpdate(from:to:): removed, rebuilt (модель изменилась), inserted, order, changesNothing (ничего не ушло/не пришло/не изменилось и порядок тот же); не дубль RowChange (тот — исход события в движке) | — | 3.1 |
| RowPane.swift | 231 | SwiftUI-страница Rows: образец, список частей с перетаскиванием, гибкая часть, колонка ×. | RowPartList: listed, parts(from:switching:), isLast (последнюю часть не выключить), note (подпись у части); RowPartText: counterKindsTitle, variantIndex, layout(choosing:) с зажатием индекса; SampleSession.make: образец | SwiftUI Form, Picker, Toggle, Menu | 5.5, 3.1, 3.3 |
| SenderLink.swift | 107 | Стабильная ссылка AgentWatchSend в папке приложения, которую пишут в конфиги агентов. | SenderPath (stable / tiedToThisBuild); refresh/current: без папки → tied, нет отправителя рядом → stable при живой ссылке, иначе tied (смешано: isExecutableFile); senderURL: рядом с исполняемым | FileManager symlink, Darwin rename (атомарная замена), AgentWatchPaths | 5.7 (установка агентов), 6 |
| SessionAttentionAppearance.swift | 53 | Как показан каждый уровень внимания: значок, акцент, имя, фраза сводки. | symbolName: SF Symbol по состоянию; name: Needs You / Working / Done / Idle / Closed; summaryPhrase(count:): «1 needs you» / «N need you», «N idle» и т.д.; accent: closed берёт цвет quiet (смешано: ThemeInUse, NSColor) | NSColor, имена SF Symbols, ThemeInUse | 3.2, 3.4 |
| SessionHistoryStore.swift | 149 | Память о сессиях прошлого запуска в sessions-remembered.json. | update/identity: писать сразу при смене id, фазы, диалогов, вопросов Codex, пар процесс–сессия, иначе раз в 60 с; форма файла — дубль: memory_files::session_memory_file; records — дубль: history | FileManager, JSONEncoder/Decoder, Data.write(.atomic), AgentWatchPaths | 3.7 (когда переписывать память), 4, 5.2 |
| SessionHostRegistry.swift | 626 | Хост сессии: наблюдение за выходом агента и терминала, подъём окна, выбор вкладки. | associate: кого наблюдать; activationOptions: все окна только при noTab; isHostAlive, isStillTheAgent (старт ≤ lastObservedAt); desktopBundleIdentifier: только Codex; маршрут по bundle id (смешано: NSRunningApplication, sysctl) | NSRunningApplication, NSWorkspace.open, AppleScript (GhosttyScripting), exit watcher, sysctl | 5.6, 5.2, 3.6 (маршрут фокуса) |
| SessionHoverCard.swift | 281 | Карточка при наведении на строку: когда появляется и где стоит. | HoverCardState: автомат arm/present/reattach/dismiss (пересборка не перезапускает отсчёт, ушедшая сессия закрывает); origin(below:size:visibleFrame:): под строкой в пределах экрана, иначе над ней; задержка (смешано: ThemeInUse) | NSPanel, NSTextField, NSLayoutConstraint, NSScreen | 3.1, 5.3 |
| SessionLamp.swift | 249 | Лампа строки: вид по фазе и её рисование с анимацией. | builtInAppearance: форма по фазе (ring, pause, disc) и имя по фазе и виду запроса; appearance(for:scheme:): схема поверх; Motion.title (смешано: NSColor в значении); старт анимации кратно циклу; глубина dim из темы | NSView, CALayer, CAShapeLayer, CABasicAnimation, CACurrentMediaTime, ThemeInUse | 3.1, 3.4, 5.3 |
| SessionOrderBook.swift | 21 | Один порядок сессий для виджета и меню в режиме из настроек. | — (только вызывает SessionOrdering.order — дубль: ordering) | WidgetSettingsStore | 4 (ordering) |
| SessionOrderDemo.swift | 94 | Придуманный список из семи сессий, который проигрывается в окне настроек для страницы Order. | script: восемь шагов, возвращающих каждую сессию в исходную фазу; plays: проигрывать только для recentActivity и attention; advance: фаза, время, workedOnce (смешано: шаг из ThemeInUse.timing); cast: состав демо | — (ThemeInUse) | 5.5, 3.3 |
| SessionReach.swift | 84 | Что даст клик по строке: поднять окно, ничего или спросить, завершить ли агента. | SessionReach, SessionClick, AgentEnding; EndAgentReason.init: по hostKind; EndAgentQuestion.holds: вопрос в силе (terminalClosed с концом или headless не закрыт); name(of:): заголовок или проект | — | 3.6 (правила клика и завершения агента), 5.6 |
| SessionRecordWatcher.swift | 127 | Раз в 0,5 с читает запись процесса Claude, пока сессия ждёт человека. | watchableSessions: Claude, waitingForUser, есть pid; update: сверка по pid, таймер только при непустом наборе; poll: неизменный статус не сообщать; разбор — дубль: process::ClaudeSessionStatus | Timer, MainActor.assumeIsolated, Data(contentsOf:) | 5.2, 3.7 (когда читать запись сессии) |
| SessionSupervisor.swift | 1325 | Владеет живыми сессиями: события, смерть процессов, обслуживание, клики, обнаружение, лог. | hasMaintenanceWork; claudeIsWorking; reach: terminalClosed → headless → хост; closedTerminalEnding (смешано: sysctl); пары процесс–сессия; reportingFolderKey; тексты лога (label, withheldNote, refusal); остальное — дубль: engine | Timer 15 с, NSWorkspace didTerminate/didWake, NSRunningApplication, FileManager | 3.6 (обслуживание, клик, лог), 5.2, 5.6, 4 |
| SettingsModel.swift | 472 | Модель окна настроек: хост, навигация, шаблон строки, темы, ресурсы, сочетание. | go/goBack/goForward: история страниц; switchPart/countActivity/syncListedParts; restoreOrderDefaults; ThemeScope, editTheme: правка обоих или одного вида; changeTheme: без изменений ничего; shortcutRecorded: запись и отказ | @Published, NSOpenPanel, NSSavePanel, NSWorkspace.open, FileManager | 5.5, 3.3, 3.4, 5.7 |
| SettingsView.swift | 225 | Окно настроек на SwiftUI: боковая панель, страницы и общие элементы форм. | SettingsPage: parent (подстраница к разделу), sidebar (порядок), title, symbol; Reorder.moving: перетащенный элемент встаёт на место цели | SwiftUI NavigationSplitView, List.onMove, toolbar | 5.5 |
| SettingsWindowController.swift | 198 | NSWindow окна настроек: открытие, освобождение страниц при закрытии, отладочные снимки PNG. | — | NSWindow, NSHostingView, NSApplication.activate, DispatchQueue, malloc_zone_pressure_relief, dlsym + CGWindowListCreateImage, NSBitmapImageRep | 5.5, mac-only (снимок страниц для отладки и malloc_zone — средства macOS) |
| ShortcutRecorderButton.swift | 104 | Кнопка-рекордер сочетания клавиш для виджета. | `ShortcutRecording` и `take`: код 53 (⎋) → cancelled, 51 (⌫) → cleared, иначе `WidgetShortcut(press:)` → recorded или refused (запись продолжается); потеря фокуса во время записи = cancelled | NSButton, NSEvent (keyCode, performKeyEquivalent, keyDown), first responder | 5.7; 3.3 (машина записи сочетания: какие нажатия что значат) |
| ShortcutText.swift | 79 | Тексты раздела Shortcut в настройках. | `shortcutStatusLine`: фраза по статусу none/active/alreadyOurs/refused(код); `shortcutEveryStatusLine`: все фразы на самом широком сочетании (4 модификатора + F10, код 109) для замера высоты; `shortcutAcceptedKeys` — правило допустимых клавиш словами | — (Foundation; `shortcut.displayed` и статус из macOS-контроллера) | 5.7; 3.3 |
| SingleInstanceCoordinator.swift | 80 | Один экземпляр приложения через flock на instance.lock. | — (путь сокета: дубль: `AgentWatchPaths.socketURL`) | Darwin open/flock/close, FileManager.createDirectory с правами 0700, `AgentWatchPaths.supportDirectory` | 5.2 |
| StatusMenu.swift | 346 | Меню статус-айтема: строки, обновление при открытии, вопрос о сломанной сессии. | порядок строк меню; заголовок Show/Hide Widget; лимиты отсортированы по source и склеены в одну строку через вертикальную черту (смешано: `now()` для компактного текста); строка машины «Mac · RAM · CPU» = load/cores при cores>0; вопрос держится, пока `EndAgentQuestion.holds`; клик: disabled — ничего, leadsToQuestion — вопрос, иначе отложить до закрытия меню | NSMenu, NSMenuItem, NSMenuDelegate, cancelTracking, item.view (MenuSummaryView, MenuSessionListView, MenuEndAgentQuestionView), NSImage, MenuMarkAnimator | 3.2; 5.4 |
| ThemeDragProbe.swift | 100 | DEBUG-замер памяти при перетаскивании цвета лампы в редакторе темы. | — | Timer, DispatchQueue.asyncAfter, task_info/TASK_VM_INFO, malloc_zone_statistics, NSColor, NSApplication.terminate, запись файла | mac-only (отладочный замер кучи процесса через Mach, аналог на Windows не запланирован) |
| ThemeEditorPane.swift | 551 | SwiftUI-редактор темы и список своих тем. | `materialNote`: сноска по материалу (смешано: `systemHasLiquidGlass` — версия macOS); `ThemeNameSection.note`: ошибка > встроенная > обычная; доступность контролов: opacity выкл. при solid, второй цвет только при gradient, цикл выкл. при steady, ореол — от halo/haloBreathes, свой цвет состояния выкл. при заимствованной лампе | SwiftUI Form/ColorPicker/Picker/Slider/Grid, NSColor↔Color, confirmationDialog | 5.5; 3.4 |
| ThemeInUse.swift | 13 | Глобальная тема на экране: look, фазы сессий, timing. | — | — (статические переменные @MainActor) | 3.4 (тема на экране как значение, передавать явно вместо глобала) |
| ThemePreviews.swift | 308 | Примеры в редакторе темы: лампа, строки виджета, иконка меню-бара, строки меню. | выборки примеров: `SampleRowsPreview.pair/phases` (completed → крестик сразу), `sampleFigure` 612 МБ/0.4 CPU, `MenuBarIconPreviewView.counts` (4 набора, шаг 3 с), `MenuLinesPreviewView.lines`; ресурсы видны при watchesResources && layout.shows(.resources); таймер кадров только если есть не-steady метка | NSViewRepresentable, NSView/CALayer, NSStackView, NSVisualEffectView, NSAppearance, NSTextField, Timer/RunLoop, CACurrentMediaTime | 5.5; 3.4 |
| ThemeStore.swift | 298 | Хранилище тем: выбор, режим, папка Themes, создание, сохранение, удаление, импорт/экспорт. | `unique` (имя или «имя N», «Default» → «Default (file)», пустое → Untitled Theme); `fileName` (/ и : → -); `isBuiltIn` по имени; тема по имени или standard; `save`: builtIn/без изменений/пустое имя/занято; `delete` → standard, если в работе; `Problem` тексты; `availableFile` «base N.json» (смешано: fileExists); `isDark` (смешано: effectiveAppearance) | FileManager (contentsOfDirectory, trashItem, removeItem, createDirectory), Data чтение/запись atomic, JSONEncoder pretty+sortedKeys, PreferenceFile, NSApplication | 3.4; 3.3; 5.5 |
| ThemeTiming.swift | 179 | `WidgetTheme.Timing`: группы чисел анимаций Widget/MenuBar/Dot. | значения по умолчанию; декодирование с умолчанием для каждого отсутствующего ключа; `Field` с диапазоном и единицей; `clamped`: каждое поле в диапазон или умолчание; `Dot.corner`: всё, кроме topLeft, → topRight | — (Foundation Codable) | 3.4 |
| TimingPane.swift | 131 | SwiftUI-страницы Timing и Waiting Beacon. | формат по единице (%.2f доля, %.0f pt, %.1f с) и суффикс; pt округляются при записи; угол true → topRight; переключатели showsFullScreenDot и waitingBeaconScope | SwiftUI Form/Toggle/Picker | 5.5; 3.4 |
| ToolingCoordinator.swift | 367 | Ставит и снимает хуки агентов, папки агентов, проверка плагина JetBrains. | `toggleHooks`: unreadable → ошибка, wantsInstalling → установка (отсутствующая перечисленная папка → missingFolder), иначе снятие при allowRemoval; `heardFolder` default/listed(label); `addFolder` без дублей по canonicalPath; `forgetFolder`: не default, снять хуки по состоянию; ожидание ответа IDE 32×250 мс (смешано: fileExists, Task.sleep) | FileManager.fileExists, NSWorkspace.open, NSPasteboard, Task.sleep, Bundle.executableURL, JetBrainsIDEs.installed, IDEPluginFiles | 5.7; 5.6; 4 (AgentFolders, IDEPluginInstallation, ToolingInstallation) |
| ToolingInstaller.swift | 289 | Запись хуков на диск: плагин Claude в skills/, слияние в hooks.json Codex. | раскладка путей (skills/<name>/.claude-plugin/plugin.json, hooks/hooks.json; codex hooks.json); нет файла: Claude → absent, Codex → пустой объект; проверка манифеста — дубль: `agent_install::is_our_plugin_manifest`; проверка формы Codex — дубль: `read_codex_hooks_file`; без изменений — не писать — дубль: `change_codex_hooks`; имя бэкапа — дубль: `backup_name` (смешано: Date, fileExists) | FileManager (createDirectory 0700, removeItem, copyItem, fileExists), Data чтение/запись atomic, JSONDecoder/Encoder, AgentProfileLock | 5.7; 4 (ToolingInstallation, agent_install) |
| ToolingModel.swift | 195 | Модель страницы Tooling и мастер подключения; `ToolingFacts`. | `pageOpened`: мастер стартует, если все агенты absent; `receivedEvents`: перечитать, только если набор источников сменился; `canContinue`: installed или unheard; `connect` только ставит; `ToolingFacts.unavailable`; тексты `agentInstallationText`, `setupWidgetToggleText`, `setupConnectionText` по состоянию; шаги мастера — дубль: `SetupJourney` | ObservableObject/@Published | 3.5 (модель страницы Tooling и её тексты); 5.7; 4 (SetupJourney) |
| ToolingPane.swift | 340 | SwiftUI-страница Tooling: обзор, мастер настройки, Diagnostics. | активный шаг = min(step.rawValue, 2); подсказка заголовка только для секций агентов; тексты проверки разные для Claude и Codex; «нужно внимание», если не installed/unheard; минуты записи = max(1, ceil(остаток/60)) (смешано: `.now`) | SwiftUI Form/Button/Text, NSImage (AgentIcon), ByteCountFormatter, NSColor | 5.5; 5.7 |
| ToolingReport.swift | 290 | Страница Tooling как данные: секции, строки, кнопки. | `sections`: на агента строка хуков + перечисленные папки + «Other folders», затем секция IDE; `senderNote` только при tiedToThisBuild; кнопка установки в папке включена, если папка есть или установка не нужна; Open Plugins: есть адрес и файл; Check: есть адрес, IDE запущена, не checking; статус running/notRunning | — (чистые данные; @MainActor из-за AgentIcon.name) | 3.5 (страница Tooling как данные); 5.7; 5.6 |
| ToolingText.swift | 345 | Все слова окна Tooling и строка пустого виджета. | `toolingHookStateText`, `toolingHookActionTitle` (Install/Remove/Repair/Point at this build/нет), `toolingHookNextStep` по агенту и папке; `toolingComplaint`: может ли что-то сообщать (installed/incomplete), иначе приоритет unreadable > stale > unheard > установить; `idePluginStateText`, подсказки, `idePluginUpdateStep` (ReleaseVersion.isNewer); `hooksInstalledMessage`; (смешано: `abbreviatingWithTildeInPath`, DateFormatter локали) | Foundation DateFormatter, NSString путь с тильдой | 3.5 (тексты Tooling); 3.1 (`toolingComplaint` — строка пустого виджета); 5.7 |
| TranscriptWatcher.swift | 1020 | Планирует и выполняет чтение хвостов стенограмм рабочих сессий. | `isWatchable` (вопросы Codex или mayEndWithoutAHook и не ожидание с крестиком); `needsFinalRead` после Stop Codex; grace 30 с, повтор 60 с, окно 0.5 с; сдвиг назад или прирост > max → resynchronized с конца; первое живое чтение: хвост с отсечением неполной строки, факты после границы; квота только из корня по умолчанию, новейшая; при выключении — сброс неисправностей | Timer, Task.detached, FileHandle (seek/read), URL.resourceValues (дата изменения), Data(contentsOf:), TitleFileSystem.live | 5.2; 3.7 (план чтения стенограмм); 4 (TranscriptLocator, TranscriptReader, SessionSilence, TranscriptReadSchedule, CodexThreadIndex) |
| UpdateText.swift | 11 | Заголовок и текст единственного своего сообщения об обновлении: у сборки из папки сборки нет версии. | — (две строковые константы) | — | 6 |
| UsageProfilesView.swift | 155 | Страница «Usage by profile»: квоты Claude и Codex по каждой папке агента. | codexStatus — что сказать о профиле Codex (чтение выкл / читается / найдено / нет); квота Claude только у папки по умолчанию; «осталось» = 100 − usedPercentage | SwiftUI View, Task.detached, CodexTranscriptIndex.locate и CodexProfileUsage.latest (AgentWatchLookup, читают файлы), форматирование дат | 5.5, 3.7 (статус квоты по профилю), 4 (CodexProfileUsage — Lookup; Rust usage) |
| WaitingChats.swift | 102 | Модель и список «чаты ждут ответа» с поиском и сбросом маяка Codex. | Row.init — заголовок (title ?? проект ?? «Chat <id>») и подпись, canResetBeacon; update — needsUserReply и не headless, порядок по lastObservedAt затем id; visibleRows — поиск по заголовку, подписи, проекту; open — помнит чат, который не открылся | SwiftUI List, ObservableObject, контекстное меню; focus через SessionClick (App) | 3.6 (отбор, порядок и поиск ждущих чатов), 5.6 |
| WidgetBackdrop.swift | 124 | Подложка виджета и карточки: Liquid Glass, frosted или сплошной цвет. | glassTint — доля цвета темы на стекле (opacity × glassTint, половина на clear) (смешано: ThemeInUse); makeBackgroundView — на стекле цвет темы, иначе фон | NSView, NSGlassEffectView, NSVisualEffectView, CALayer, NSWorkspace reduceTransparency, #available macOS 26 | 5.3, 3.4 |
| WidgetBackground.swift | 148 | Фон, под который рисуется текст, и материал панели. | wantsDarkText/relativeLuminance — тёмный или белый текст по контрасту WCAG; init?(custom:) — округление до #RRGGBB; WidgetMaterial.drawn — стекло без системы → frosted (смешано: #available); textBackground — фон текста на стекле; hover/secondary/warning по светлоте (смешано: ThemeInUse) | NSColor, NSAppearance aqua/darkAqua | 3.4, 3.1, 5.3 |
| WidgetEdgeHighlight.swift | 359 | Подсветка края и собственное изменение размера виджета перетаскиванием края. | resizedFrame — новая рамка по краю, сдвигу и минимуму (противоположный край стоит); edgeZones/zone — зоны краёв и углов, углы первыми; highlightRects — какие участки контура светить | NSView.draw, NSBezierPath, NSTrackingArea, NSEvent mouse*, hitTest, NSWindow.setFrame, controlAccentColor | 5.3, 3.8 (геометрия зон и ресайза окна) |
| WidgetPane.swift | 32 | Страница настроек «Widget»: превью строк и ссылки на «Rows» и «Order». | число частей строки без gap (тривиально) | SwiftUI Form, SampleRowsPreview | 5.5 |
| WidgetResources.swift | 57 | Что строка и карточка говорят о памяти и CPU сессии. | figure — цифра строки, 0 у потока ChatGPT.app без процесса; card — notRead или measured; canMeasure/isAppThread — можно ли измерить сессию | — | 3.1, 4 (ResourceAttribution.rootProcessIDs / resource_attribution) |
| WidgetScroller.swift | 38 | Тонкий оверлейный скроллер и scroll view с зарезервированной полосой. | — | NSScroller.drawKnob, NSScrollView.tile, NSBezierPath | 5.3 |
| WidgetSettings.swift | 502 | Хранилище неколоровых настроек виджета, меню и иконки поверх файла настроек. | defaultValues (смешано: isDevelopmentBuild); ClosedSessionRetention; poll вне 1…60 → выкл; normalizedScale/offeredScales — зажим и шаг 5%; иконка: пустой набор → все, последнее не убрать; меню: только counted, 3…20 строк; stored — порядок counted; неизвестный стиль → sphere | PreferenceFile (JSON-файл настроек), AgentWatchPaths | 3.3, 3.2, 4 (SessionBlock.normalized / ordering) |
| WidgetShortcut.swift | 201 | Глобальное сочетание клавиш: код клавиши и модификаторы, их запись и показ. | init?(keyCode:modifiers:) — без модификатора только F1–F19; stored/init?(stored:) — «opt+cmd+13» и разбор; displayed — «⌥⌘W»; keys — разрешённые коды kVK и подписи | NSEvent.ModifierFlags, init?(press: NSEvent), keyEquivalent для NSMenuItem, NSF*FunctionKey | 5.7, 3.3 |
| WidgetShortcutController.swift | 109 | Держит системную регистрацию сочетания в согласии с настройкой. | Status none/active/alreadyOurs/refused по ответу регистратора; apply — сначала снять старое, потом ставить новое; в меню сочетание только при active; isMuted при записи | NSMenuItem, GlobalShortcutRegistering (Carbon) | 5.7, 5.4 |
| WidgetState.swift | 22 | Одно значение всего, что показывает виджет: сессии, лимиты, жалоба. | WidgetState Equatable — правило «перерисовать, когда значение изменилось» | — | 3.1 |
| WidgetStyle.swift | 380 | Размеры, отступы и шрифты виджета при выбранном масштабе. | points — масштаб с округлением; init — зажим масштаба (дубль с WidgetSettings); buttonControlSize по масштабу; отступы, minimumWindowSize, navigationHeight (смешано: rowHeight, buttonSize, buttonHasBezel, timerWidth меряются живыми NSTextField/NSImageView/кнопкой) | NSFont, NSTextField.fittingSize, NSImageView, NSLayoutConstraint, labelWidth, pinToEdges | 5.3, 3.1 |
| WidgetText.swift | 710 | Все тексты строки, карточки при наведении и окна настроек. | activityCounts/counterText, activitiesText, backgroundWorkText, rowName/rowPartText, noNameText, threadText, widgetContextText, compactElapsed — обёртки над ядром (RowTextCore: widget_text); hoverCardText, resourceCardLines; dismissHint/focusHint/закрытый терминал/headless; widgetUsageText (смешано: TimeZone/Locale); тексты фаз, частей, видов | DateFormatter; SessionLamp.builtInAppearance (App) | 3.1, 3.2, 3.3, 4 (SessionPresence.dismissal / presence) |
| WidgetTheme.swift | 606 | Тема как данные: цвета, лампы, движение отметок, сфера, чтение файла темы. | init(from:) — пропуски из стандарта, неверный тип — ошибка; Sphere.clamped, Double.clamped; colourSource/lamp(for:phases:) — цвет состояния от лампы, mostSessions с ничьей в пользу leadPhase; followsLamps; markStyle/menuMarkStyle; lampScheme с запасными значениями; isRedrawn | NSColor (hex, sRGB) во всех правилах, Codable | 3.4, 3.2 |
| WorktreeDiskView.swift | 205 | Страница рабочих копий по размеру: скан репозитория и кэши в корзину. | сумма «eligible caches»; факты «Local work»; moveToTrash — в корзину только если activeFolders.isCurrent() после проверки | SwiftUI, fileImporter, NSWorkspace (Finder), NSPasteboard, FileManager.trashItem, Task.detached; WorktreeDiskScanner/WorktreeCacheCleanup (AgentWatchLookup) | 5.7, 4 (working_copies) |
