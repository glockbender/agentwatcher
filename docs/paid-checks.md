# Платные и бесплатные проверки

Здесь — какие проверки тратят деньги, как о них предупреждают владельца, чем их запускают и как
добавить новую. Чего здесь нет: что проверяют бесплатные сценарии виджета и настроек —
[проверка виджета](widget-windows-check.md) и [проверка окна настроек](settings-windows-check.md);
что лежит в записях сессий — [recorded-sessions.md](recorded-sessions.md).

## When to ask

Both clients follow [AGENTS.md](../AGENTS.md). A check is paid if it can spend money or use
subscription quota. A local model needs no spending approval if you have verified that the
whole run stays local, with no external charge, quota use or paid fallback. A model name or
localhost address alone proves none of that. If uncertain, treat the run as paid.

Before a paid run, check the owner's permission in the current chat:

- **No permission:** say which agent will run, that the check is paid and how many prompts
  it can send at most. Wait for consent. A yes covers that run only, not a retry.
- **Explicit session permission:** proceed without asking again for runs and retries in scope
  until revoked or the session ends. No special phrase is required. Count a paid worker
  launch against the caller's budget. No new chat, including the worker's, inherits consent.
- **Limits:** count previous runs and retries against the stated budget. With five prompts
  allowed and three spent, a two-prompt run fits; a three-prompt run does not. If the remaining
  budget is unclear or insufficient, stop before running and ask only for the missing scope.
  Permission to spend does not grant other permissions.
- **Refusal or revocation:** stop. Do not ask again for the denied scope unless the owner
  reopens it.

## What enforces this

1. **The agent** checks consent in chat. The project has no automatic session budget counter.
2. **The runners** check each command, not the owner's consent. For example, `paid-check.ps1`
   reports the planned prompts and exits with code 3 if `-OwnerAgreedToPrompts` is absent or
   incorrect. Neither runner's reminder to ask cancels valid consent, and passing the
   right number does not grant it.
3. **The tests** in `native/windows-app/tests/paid_checks.rs` check the Windows runner with
   stand-ins and scan scripts outside the `paid` folder for direct agent launches.

Direct launches such as `claude -p` and `codex exec` have no project-level permission prompt or
blocking hook by design ([ADR-0076](adr/0076-nothing-but-the-agent-asks-about-a-paid-start.md)).
The agent must apply the same rules even when a script or terminal starts the check.

## Что бесплатно

| Проверка | Что она доказывает | Чем запускают |
| --- | --- | --- |
| Тесты пакетов и приложения | правила ядра, чтение файлов, запись хуков | `task verify`, на Windows — проверка коммита |
| Записи настоящих сессий | строка верна при том порядке событий, который дал настоящий агент | те же тесты, `Fixtures/Recorded` |
| Окна в Windows Sandbox | виджет, настройки, `Projects & Recent` и значок в трее под настоящей мышью | `native/windows-shell/sandbox-check.ps1` |
| Запуск платных проверок | согласие, запись сессии, Esc, возврат файла хуков Codex — на программе-заглушке | `cargo test --test paid_checks` в `native/windows-app` |
| Настоящие клиенты и модель по сценарию | защита Git в Claude Code и Codex | `task test-cli-close`, `task test-git-upgrade`, `scripts/probe-memory-connection.py` |
| Окно на macOS | хуки, доверие Codex, выбор программы, обновление агента, вкладки, `Quit` и запуск при входе — с настоящими агентами и заглушкой вместо модели ([проверка окна](window-check.md)) | `task e2e-desktop` |
| Настоящий клиент без запроса | открыть существующий чат по ссылке, нажать строку, прочитать список хуков, спросить лимиты | руками или скриптом, без разрешения |

Бесплатная проверка идёт первой. Как ведёт себя сам Claude Code — какие хуки он шлёт, в каком порядке,
что пишет в транскрипт, — часто видно и без модели: на macOS записи сняты с местным сервером вместо
неё ([как снять новую](recorded-sessions.md#как-снять-новую)). Платная нужна, когда такого сервера нет
или вопрос — что решит модель. Ответ сохраняют записью, и дальше его проверяют бесплатно на каждом
коммите.

## Что платно

Код — в `native/windows-shell/paid/`, список сценариев — `scenarios.json`.

| Вид | Что делает | Итог |
| --- | --- | --- |
| `check` | настоящий Claude Code, хуки приложения, настоящий отправитель и отладочная сборка; читает журнал событий и строки виджета. `codex-forced-push` вместо них берёт Codex, защиту Git и учебный репозиторий с местным сервером | `[ok]` и `[FAIL]`, код выхода |
| `recording` | снимает сессию Claude Code или Codex для `Fixtures/Recorded` | сырая запись в папке запуска |

The same rules apply to `readme-media` and the first `context-icon` probe. For paid commands,
`scripts/devtool media` reports the maximum if `AW_OWNER_AGREED_TO_PROMPTS` is missing.
Pass that exact number, not the remaining budget. A zero-prompt take such as `take rows`
can start recording immediately without a count. The `claude -p` probe and
prompts typed into an open session with `vm.sh sh`, `aw-media type` or `key` have no such check.
Include them in the budget yourself.

В сценариях `paid-check.ps1` Claude отвечает моделью Haiku, Codex — той, что названа в его папке. При
съёмке роликов отвечает модель, которая стоит у аккаунта по умолчанию. Один запрос может стоить больше
одного ответа: субагент и конец фоновой команды заставляют модель отвечать ещё раз.

## Как запустить

Команды идут из корня репозитория. Первая показывает список, вторая — что было бы отправлено; обе
бесплатны:

```powershell
powershell -ExecutionPolicy Bypass -File native/windows-shell/paid/paid-check.ps1
```

```powershell
powershell -ExecutionPolicy Bypass -File native/windows-shell/paid/paid-check.ps1 -Scenario question-escaped,headless-run
```

Once the run is covered, add `-OwnerAgreedToPrompts 2` to the second command. Even with session
permission, use the exact count for the selected scenarios on every run.

Exit codes: 0 — passed; 1 — check failed; 2 — missing prerequisites; 3 — missing or incorrect
prompt count. Codes 2 and 3 mean nothing started.

## Что нужно один раз

Агенты работают в отдельных папках, а не в папках аккаунта: на `~/.claude` и `~/.codex` сценарий
отказывается работать. По умолчанию это `C:\aw-paid\claude`, `C:\aw-paid\codex` и рабочая папка
`C:\aw-paid\work`; другие называют ключами `-ClaudeFolder`, `-CodexFolder` и `-Work`.

1. Человек запускает `claude` с `CLAUDE_CONFIG_DIR=C:\aw-paid\claude` в рабочей папке, входит в аккаунт
   и доверяет папке. Для Codex — то же с `CODEX_HOME=C:\aw-paid\codex`.
2. Для проверок вида `check` с Claude папку Claude подключают в `Tooling` отладочной копии приложения. Каждый
   запуск сверяет, что приложение и отправитель не старше своих исходников.

## Методика

- **Запрос выдуманный и точный.** Он называет одну команду, обычно `ping`: она длится известное время
  и ничего не меняет. Настоящие чаты не трогают.
- **Модель не помогает проверке.** Верность решают журнал событий, файлы и коды выхода, а не слова
  модели.
- **Диалог закрывает только Esc.** Сценарий не разрешает команд, не доверяет папкам и не входит в
  аккаунт. Клавиши идут в консоль того агента, которого он сам запустил.
- **За собой убирают.** Останавливают только запущенные сценарием процессы. `hooks.json` в папке Codex
  возвращают на место; если прошлый запуск этого не успел, следующий не начинается.
- **Сырое не попадает в репозиторий.** Запись сначала чистит `publish-recording.ps1`
  ([как снять новую](recorded-sessions.md#как-снять-новую)).

Новый сценарий — это строка в `scenarios.json`; для `check` к ней нужна функция `Test-<имя>` в
`checks.ps1`. Прежде чем платить, его пробный запуск без согласия показывает, что будет отправлено и чего не хватает.

## Что проверено и что нет

- На заглушке проверены согласие, запись сессий обоих агентов, Esc, выход из Codex и возврат его
  `hooks.json`. Два случая с Esc открывают консоль, поэтому помечены `#[ignore]`: их запускают руками
  после правки папки `paid` — `cargo test --test paid_checks -- --ignored`. `publish-recording.ps1` повторил 19 записей из `Fixtures/Recorded` байт в байт.
- С настоящими агентами после переноса в репозиторий прошли три сценария: `permission-escaped`,
  `failed-command` (замер: Claude Code 2.1.355, Windows 10.0.22621) и `codex-turn-interrupted` (замер:
  Codex 0.180.0-alpha.5, Windows 10.0.22621). Порядок хуков в двух новых записях тот же, что в
  `Fixtures/Recorded`.
- `codex-forced-push` прошёл и с настоящей моделью (замер: Codex 0.180.0-alpha.5, Windows
  10.0.22621). Он один включает песочницу `elevated`: Codex может обновить её учётные записи и
  права, поэтому владельца предупреждают и об этом.
- Остальные 23 после переноса не запускались. До переноса те же запросы шли разовыми скриптами, и
  итоги — в [проверке виджета](widget-windows-check.md).
- Не перенесены: запрос лимитов подписки рядом с идущей сессией и замер двух прерванных субагентов.
