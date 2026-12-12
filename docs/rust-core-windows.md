# Перенос ядра на Rust: геометрия окон

Здесь то, что из правил о том, где стоят окна приложения, уже перенесено в ядро на Rust (шаг 3.8
[плана переноса на Windows](windows-plan.md)): точки, размеры и прямоугольники, какой край виджета
берёт нажатие и какой участок контура светится, какой станет рамка при перетаскивании края, где
виджет открывается и что файл настроек хранит о его месте и размере, где встаёт карточка строки,
сколько строк скрыто за краями списка, на каких экранах стоит маяк ожидания, где он стоит на
экране, закрывают ли экран окна другого приложения и что говорит счёт маяка. Для каждого — чем
проверено и чем отличается от Swift. Чего здесь нет: светящийся край под указателем,
перетаскивание в ходу, замок размера, высота, до которой виджет растёт сам, панель маяка, его
рисунок, меню и вращение — окно оболочки, шаг 5.3; списки экранов и окон даёт система, это тоже
оболочка; какие файлы приложения входят в шаг 3.8 — это [опись приложения](app-inventory.md).

## Прямоугольники и направление оси y

Прямоугольник ядро читает так же, как `NSRect` (`geometry`): прямоугольник с отрицательной
шириной или высотой читается от меньшего конца, точку на левом и нижнем краях он содержит, а на
правом и верхнем — нет, поэтому точку на общей границе двух экранов держит только один из них.
Прямоугольник внутри другого, вплотную к краям, в нём лежит.

Правила об экранах и окнах берут ось y, растущую вверх, и называют прямоугольник по нижнему
левому углу, как AppKit. Оболочка, у которой y растёт вниз, как у Windows, переводит на своей
границе. Исключений два, и оба — как в Swift: список строк (`hidden_rows`) считает вниз, как
перевёрнутый вид списка, а окна других приложений в `is_covered` считаются вниз от верха главного
экрана, как их отдаёт система. Направление решает в трёх местах: виджет без сохранённого места
встаёт в верхний правый угол, карточка — под строкой и над ней, если снизу нет места, маяк — под
строкой меню. Что из этого значит на Windows, решает оболочка в шаге 5.3; место виджета в файле
настроек она хранит верхним левым углом в своей оси
([ADR-0048](adr/0048-the-windows-widget-keeps-its-top-left-corner.md)).

## Края виджета

Написано (`widget_frame`):

- полосы вдоль краёв, за которые тянут размер, по 6 точек: четыре угла-квадрата, меняющие размер
  в обе стороны, и четыре стороны между ними. Полосы не перекрываются — сторона начинается там,
  где кончается угол, — так что точка лежит не больше чем в одной; у виджета не шире и не выше
  двух полос полос нет вовсе;
- какая полоса под точкой, или никакой — середина виджета размер не меняет;
- какой участок контура светится: вся сторона или два отрезка по 26 точек, сходящиеся в углу, не
  длиннее короткой стороны виджета; окно на контур глубиной в радиус угла плюс толщину полосы,
  потому что линия на углу загибается внутрь;
- новая рамка при перетаскивании края на сдвиг: тянется только взятая сторона, а у угла — обе;
  когда меньше нельзя, противоположный край стоит на месте и виджет не ползёт по экрану.

Радиус угла — размер оформления (`WidgetStyle.windowCornerRadius`, 10 точек), его передаёт
оболочка.

## Место виджета и его размер в файле настроек

Написано (`widget_frame`):

- где виджет открывается: на сохранённом месте, если его держит один из экранов, — втянутым
  внутрь этого экрана на отступ; без места — в верхнем правом углу главного экрана; виджет больше
  экрана прижат к его нижнему левому краю на отступ;
- куда виджет встаёт по «сбросить место»: в середину экрана, а больший экрана — к его нижнему
  левому краю, чтобы было за что взяться;
- ключи места и размера в файле настроек: `widgetOriginX`, `widgetOriginY`, `widgetWidth`,
  `widgetHeight`, `widgetSizeFollowsSessions`; меньший размер 200×84, обычный — 340×84;
- засев: обычный размер и следование за сессиями так, как его уже значит файл. Значение читается
  до засева: размер, засеянный раньше, читался бы как выбранный руками;
- следует ли высота за числом сессий: как сказано в файле, а без ключа — только если в файле нет
  размера. Файл без ключа записан версией, в которой размер в файле значил, что виджет растянули
  руками навсегда, и читается так, как читала она. Половина размера — только ширина или только
  высота — читается как никакой;
- размер из файла, не меньше действующего наименьшего, которое меняется с масштабом и потому
  передаётся; обычный размер к нему не подтягивается;
- что пишет сохранение размера: размер, не меньше наименьшего, и конец следования — новая сессия
  не должна менять размер, который только что выбрали; что пишет сброс размера: обычный размер,
  записанный, а не удалённый, и следование.

Запись в файл — как у остальных настроек (`SettingWrite`), см. [настройки](rust-core-settings.md).

## Карточка строки

Написано, где встаёт карточка (`card_origin`): прямо под строкой с зазором в 4 точки; над ней,
если снизу не помещается; внутри используемой части экрана, а не всего дисплея; карточка больше
экрана — в его нижнем левом углу. Без известного экрана — под строкой. Когда карточка открывается
и закрывается — в [строке виджета](rust-core-widget.md).

## Скрытые строки

Написано, сколько строк скрыто над видимой частью списка и под ней (`hidden_rows`), по настоящим
рамкам строк. Строка скрыта, когда за краем больше 0,3 её высоты: строка, обрезанная на точку-две,
ещё читается. Каждый край считается сам по себе, и считается только высота: строка шире вида
прокручивается вбок, а не прячется. Слова счётчиков — в [строке виджета](rust-core-widget.md).

## Маяк ожидания

Написано (`waiting_beacon`):

- на каких экранах стоит маяк: ни на каком, пока он выключен или никто не ждёт; на всех при
  `allModes`; иначе на полноэкранных — и только тогда о них стоит спрашивать систему;
- где он на экране: квадрат 44 точки, на 4 точки ниже строки меню, с отступом от левого или
  правого края;
- закрывают ли экран окна одного приложения от края до края и сверху донизу — ниже полосы выреза,
  — как выглядит полноэкранное пространство снаружи. Окна одного приложения складываются:
  полноэкранное окно с полосой вкладок — это два окна. Каждый край допускает точку в любую сторону;
  окна разных приложений не складываются, а промежуток между окнами — не покрытие;
- счёт: больше 99 — «99+»; подпись для чтения с экрана — точное число, «1 chat waiting for a
  reply» или «N chats waiting for a reply»; подсказка и пункт меню маяка.

## Чем проверено

Под именами Swift перенесены с теми же числами все 9 случаев `HUDPlacementTests` (хранилище места и
размера в трёх из них — таблица значений, как в [настройках](rust-core-settings.md)), четыре
случая `PreferenceSeedingTests` о месте и размере виджета — засев размера со следованием, место,
которое не засевается, и переход файла без ключа с размером и без него, — все 7 случаев
`SessionHoverCardTests` и все 14 случаев `HiddenRowCountTests`. Остальные три случая
`PreferenceSeedingTests` — о засеве всего файла, шаг 3.3. Случай `HoverCardFreshnessTests`, где
открытая карточка стареет вместе со строкой, держит окно виджета — шаг 5.3. Из двух классов, где
правила стоят рядом с окном, перенесено то, что окна не держит:

| Случай Swift | Где |
|---|---|
| `WidgetEdgeHighlightTests`: `testEveryBorderStripHasAZoneAndTheMiddleHasNone`, `testACornerWinsOverTheEdgesItOverlaps`, `testEachSideAnswersWithItsOwnEdge`, `testAWidgetTooSmallToHaveEdgesClaimsNone`, `testASideIsLitAlongItsWholeLength`, `testACornerLightsBothOfItsSides`, `testNoBandEverLeavesTheWidget`, `testACornerRunNeverExceedsTheWidget`, `testDraggingEachSideMovesOnlyThatSide`, `testACornerMovesBothOfItsSidesAtOnce`, `testShrinkingPastTheMinimumHoldsTheOppositeEdgeStill` | здесь, `widget_frame` |
| `WidgetEdgeHighlightTests`: `testTheZonesFollowMovementRatherThanWaitingForACursorUpdate`, `testAnEdgeLightsUpAndTheMiddleDoesNot`, `testLockingTheSizePutsTheHighlightOut`, `testRecuttingTheZonesUnderThePointerPutsTheHighlightOut`, `testTheLitStripTakesTheClickAndTheMiddleDoesNot`, `testALockedWidgetLetsEveryClickThrough`, `testTheBandStaysLitWhileTheEdgeIsBeingDragged`, `testTheContainerReportsThePointerLeavingTheWidget`, `testThePointerLeavingTheWidgetPutsTheHighlightOut`, `testTheZonesFollowTheWidgetWhenItGrows`, `testUnlockingAfterAResizeGivesBackTheRightZones`, `testARefreshUnderARestingPointerLeavesTheHighlightAlone`, `testSwappingTheBodyKeepsTheEdgeOverlay` | окно и его области слежения, шаг 5.3; на Windows — `check.ps1` ([виджет на Windows](widget-windows.md)) |
| `FullScreenDotTests`: `testAllModesIncludesWindowedDisplaysOnlyWhileWaiting`, `testBeaconBelowMenuHasRoomForTheWholeTargetInEitherCorner` и шесть случаев `isCovered` | здесь, `waiting_beacon` |
| `testBeaconIsAnActionWithAnAccessibleExactCountEvenWhenTheNumberIsAbbreviated` | счёт и подпись — здесь, `waiting_beacon`; нажатие — кнопка маяка, на Windows — `check.ps1` |
| `testBeaconSizeKeepsTheClickTargetAndItsContextMenuOpensSettings` | сторона 44 точки и пункт меню — `the_beacon_stands_exactly_under_the_menu_bar` и `the_beacon_says_what_a_click_and_a_right_click_do`; диаметр кружка — маяк на Windows; меню — ждёт окна настроек |
| `testReduceMotionStopsTheOrbitAndKeepsTheCount` | вращение — маяк на Windows, `check.ps1`; остановка при выключенной анимации не проверена |
| `HUDOverflowTests`: `testNothingIsReportedHiddenWhenEveryRowFits`, `testRowsPastTheBottomAreReported`, `testEachCounterReadsAsAPlainCount`, `testAtTheBottomOfTheListOnlyTheCounterAboveIsLeft`, `testACounterNamesTheHiddenRowsThatNeedYou`, `testScrollingDownMovesARowFromOneCounterToTheOther`, `testAWidgetShortByAFewPointsDoesNotAnnounceTheRowItClips`, `testARowWiderThanTheWidgetIsNotCountedAsHidden` | правило и слова — здесь (`hidden_rows`) и в [строке виджета](rust-core-widget.md); на Windows — `src/overflow.rs` и `check.ps1` |
| `HUDOverflowTests`: `testAPlaceTheListCanNoLongerReachStillLeavesItWorking`, `testTheCounterFollowsRowsTheDiffAddsAndRemoves`, `testGrowingTheWidgetBackClearsTheCount`, `testTheAllowanceFollowsTheSizeThePersonChose`, `testTheSelfSizedHeightMatchesWhatTheListActuallyLaysOut` | окно; на Windows — `check.ps1`: короткий список, новый рост, размер рукой, ровно восемь строк |
| `HUDOverflowTests`: восемь случаев о месте счётчиков (`testTheCounterTakesNoHeightFromTheList` и следующие до `testTheCounterStaysClearOfTheUsageBlock`, `testTheTwoCountersNeverMeetAtAnySize`, `testRowsAtAnEdgeAreNotFaded`) и `testNeitherCounterTakesClicks` | окно; на Windows не проверены: счётчики стоят в углах, щелчок под ними не пробовался |
| `HeadlessRunRowTests`: `testTheQuestionNamesARunAndWhatIsKept`, `testNothingButOneOtherProcessIsEverSignalled`; `EndAgentDialogTests.testARoomyWidgetExplainsAndNamesTheSession` | слова и правило номера — `end_agent_question` ядра, под теми же именами; на Windows ещё `run_ending` в `native/windows-app` |
| `HeadlessRunRowTests`: `testAClickOnARunAsksToEndItAndSendsNothing`, `testYesAsksTheRunToStopAndItsRowGoesWithItsEnd`, `testARunWhoseProcessIsSomebodyElsesOffersNothing`; `EndAgentDialogTests`: `testAClickOnAHeadlessRunAsksAndYesEndsIt`, `testNoLeavesEverythingAsItWas`, `testClickingTheSameSessionAgainAsksAgain`, `testTheQuestionClosesWhenNothingCanEndTheAgentAnyMore`, `testOnlyTheButtonsTakeAPress` | правила — `session_reach` ядра; на Windows — `check.ps1` настоящим щелчком, а более молодой процесс — `a_process_younger_than_the_run_is_left_alone` в `native/windows-app` |
| `HeadlessRunRowTests`: `testTheCardSaysAClickAsksAndHowToDoItByHand`, `testTheMenuLineOfARunLeadsToTheQuestion` | `widget_card::focus_hint` и `menu` ядра; на Windows карточка печатает `taskkill /F /PID` и строка меню ведёт к вопросу — обе не проверены, их проверяет человек |
| — | `the_small_widget_asks_in_one_line` только в ядре: Swift собирает строку маленького виджета из заголовка внутри окна и отдельного случая для неё не имеет |
| `EndAgentDialogTests`: `testNoHoverCardOpensOverTheQuestion`, `testOnlyTheFirstAnswerCounts`, `testAnOpenQuestionTakesANewSize`, `testTheQuestionClosesWhenItsSessionIsNoLongerBroken`, `testTheQuestionFitsTheSmallestWidgetAtEverySize`, `testEveryPartOfTheQuestionStandsOnWholePoints`, `testAClickOnABrokenSessionAsksOverTheWholeWidget`, `testYesEndsTheAgentOfTheSessionThatWasClicked` | окно AppKit; на Windows карточку и первый ответ держит код оболочки без отдельного случая, закрытого терминала нет, а раскладка выбирается по высоте |
| `HeadlessRunsTests.testOnlyHeadlessRunsAreHiddenAndTheOrderIsKept`, `WidgetSettingsStoreTests.testHeadlessRunsAreHiddenUntilAskedAndTheChangeIsAnnounced` | `session::shown` и `shows_headless_runs` ядра; на Windows — `check.ps1`: скрыт без настройки, показан с ней. Объявления о смене настройки нет: файл читается при запуске |
| `HUDOverflowTests`: четыре случая о возвращённой прокрутке, три о тике, четыре о полосе прокрутки, пять о высоте с полосой навигации, блоком расхода и размерами | окно AppKit; на Windows список не пересобирается, тик меняет модель целиком, полосы прокрутки, полосы навигации и блока расхода нет |

Только здесь проверены (47 случаев). Прямоугольники (7): отрицательный размер, середина, точка на
краях, прямоугольник вплотную к краям, уменьшение. Края (9): где лежит каждая полоса, каждый угол,
точка на линии между полосами, ровно две полосы, что светит каждый край, отрезок угла короче
стороны, остальные углы, сдвиг поперёк стороны, правый и верхний край у предела. Место и файл
(11): место на границе двух экранов, в углу экрана, виджет больше экрана, на котором его оставили,
угол используемой части главного экрана, центр виджета выше экрана, место из одной координаты,
половина размера, ключ сильнее размера, размер ниже предела, обычный размер и предел, что пишет
сохранение. Карточка (5): граница между «под» и
«над», точное место над строкой, строка ниже используемой части, карточка больше экрана,
карточка у верхнего края. Скрытые строки (1): строка за обоими краями. Маяк (14): точное место,
допуск каждого края, выступ за экран, недобор до низа и промежуток, порядок окон, окно внутри
другого, одно приложение среди других, окна на другом экране и уже экрана, экран под главным,
вызывающий со счётом вниз, пустой список, границы счёта и подписи, подсказка и пункт меню.

Проверка поломками: 103 поломки `geometry`, `widget_frame` и `waiting_beacon`, поймано 102.
Оставшаяся равносильна исходному: полосы краёв не перекрываются — угол кончается там, где
начинается сторона, — поэтому порядок «углы первыми» ничего не решает. Комментарий Swift говорит,
что углы перекрывают стороны; его полосы те же, что здесь. Случаи с именами Swift ловят 49 из 103:
не замечают ничего в самих прямоугольниках, ровно двух полос, точного места полос и отрезков,
правого и верхнего края у предела, отступа и прижатия сохранённого места, границы между «под» и
«над» у карточки и строки ниже используемой части, половины размера и предела при чтении размера
из файла, допусков и порядка окон у маяка и границ счёта.

## Отличия от Swift

- Прямоугольник с отрицательным размером, уменьшенный больше, чем он есть (`inset_by`), Swift
  читает как пустой; здесь такого вызова нет: полосы краёв не строятся у виджета не шире двух
  полос. Ширина и высота прямоугольника здесь всегда неотрицательны, как у `NSRect.width`.
- Глубина светящейся полосы в Swift — постоянная, посчитанная от радиуса угла; здесь — функция
  радиуса (`band_depth`), потому что радиус — размер оформления оболочки.
- Толщина полос краёв в Swift — постоянная `edgeThickness`; здесь `edge_zones` берёт её
  параметром, а `zone` — постоянной `EDGE_THICKNESS`.
- Окна других приложений в Swift — пары из номера процесса и рамки; здесь хозяин окна — любой
  упорядочиваемый тип, который даёт оболочка.

## Что осталось

- Окно оболочки, шаг 5.3. На Windows сделаны светящийся край, перетаскивание края, замок
  размера, маяк со счётом и вращением, списки экранов и окон, высота по сессиям до восьми строк и
  прокрутка со счётчиками скрытых строк ([виджет на Windows](widget-windows.md)). Осталось: меню
  маяка; остановка вращения при выключенной анимации, проверенная на деле; полоса прокрутки.
- На Mac: пробой проверить, что `NSRect.contains` не держит точку на правом и верхнем краях и
  держит у прямоугольника с отрицательным размером точку между его концами, а
  `contains(_: NSRect)` держит прямоугольник вплотную к краям; файл настроек, записанный Swift
  после выбора размера руками, — в `Fixtures/Settings/` вместе с остальными
  ([настройки](rust-core-settings.md)).
- Случаи, которые есть только здесь, в Swift не написаны; они нужны там, пока у логики две копии,
  и перечислены в [плане переноса ядра](rust-core-plan.md).
