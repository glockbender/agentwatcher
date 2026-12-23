# The paid checks of the whole path: a real Claude Code, the hooks the app wrote for it, the real
# sender and a debug copy of the app. What the app understood is read from its event log, whose
# lines name kinds of events and hashed ids, never what was said.
function Test-That([bool]$holds, [string]$what) {
    if ($holds) { "[ok]   $what" } else { $script:Failed++; "[FAIL] $what" }
}

# A debug copy of the app with settings of its own, away from the installed one.
function Start-App([bool]$showsHeadless) {
    $script:Support = Join-Path $script:Run "support-$([guid]::NewGuid().ToString('N').Substring(0, 6))"
    New-Item -ItemType Directory -Force "$script:Support\AgentWatch" | Out-Null
    $settings = @{ widgetOriginX = 40; widgetOriginY = 400; showsHeadlessRuns = $showsHeadless; claudeFolders = @($ClaudeFolder) }
    [IO.File]::WriteAllText("$script:Support\AgentWatch\settings.json", ($settings | ConvertTo-Json -Compress), $Utf8)
    $env:AGENT_WATCH_SUPPORT_DIR = $script:Support
    # The app itself is told of no agent folder; the agent, started after it, is.
    $env:CLAUDE_CONFIG_DIR = $null
    $app = Start-Process $App -PassThru
    $env:CLAUDE_CONFIG_DIR = $ClaudeFolder
    if (-not (Wait-For 10 { Get-Log 'Listening for local hook events' })) { Stop-App $app; throw 'the app does not listen' }
    $app
}
function Stop-App($app) { if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id } }

function Get-Log([string]$pattern = '.') {
    $log = "$script:Support\AgentWatch\event-debug.log"
    if (Test-Path $log) { @([IO.File]::ReadAllLines($log) | Where-Object { $_ -match $pattern }) }
}
function Get-LogCount([string]$pattern) { @(Get-Log $pattern).Count }

$Element = [System.Windows.Automation.AutomationElement]
function Get-Rows($app) {
    $mine = New-Object System.Windows.Automation.PropertyCondition($Element::ProcessIdProperty, $app.Id)
    $item = New-Object System.Windows.Automation.PropertyCondition($Element::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
    foreach ($window in $Element::RootElement.FindAll('Children', $mine)) {
        foreach ($row in $window.FindAll('Descendants', $item)) { $row }
    }
}

# Runs `$body` with an app and the scenario's agent in a console, and stops both.
function Use-Agent($one, [scriptblock]$body) {
    $app = Start-App $false
    $agent = $null
    try {
        $flags = '--model haiku'
        if ($one.allowed) { $flags += " --allowedTools `"$($one.allowed)`"" }
        $agent = Start-Agent $one $flags
        & $body $agent
    } finally {
        Stop-Agent $agent
        Stop-App $app
        '       the event log:'
        Get-Log | ForEach-Object { "       $_" }
    }
}

function Test-headless-run($one) {
    $app = Start-App $true
    $agent = $null
    try {
        $agent = Start-Agent $one "--model haiku --allowedTools `"$($one.allowed)`""
        Test-That ([bool](Wait-For 30 { Get-Log 'activityStarted' })) 'the command it runs reaches the app'
        Test-That (@(Get-Rows $app).Count -eq 1) 'it has one row while it works'
        Test-That $agent.Shown.WaitForExit(60000) 'it ends by itself'
        Test-That ($agent.Shown.ExitCode -eq 0) 'it ends well'
        Test-That ([bool](Wait-For 5 { Get-Log 'turnCompleted' })) 'the end of its turn reaches the app'
    } finally {
        Stop-Agent $agent
        Stop-App $app
        '       the event log:'
        Get-Log | ForEach-Object { "       $_" }
    }
}

function Get-Attached { @(Get-CimInstance Win32_Process -Filter "Name='claude.exe'" | Where-Object { $_.CommandLine -match ' attach ' } | ForEach-Object { $_.ProcessId }) }
function Test-background-click($one) {
    Assert-Agreed
    $program = Find-Agent 'claude'
    $before = Get-Attached
    $app = Start-App $false
    $job = $null
    try {
        Push-Location $Work
        # Windows PowerShell takes any line on standard error for a failure, and this command greets there.
        $ErrorActionPreference = 'Continue'
        $said = (& $program --bg --model haiku $one.prompt 2>&1 | ForEach-Object { "$_" }) -join ' '
        $ErrorActionPreference = 'Stop'
        $job = ([regex]'backgrounded \S+ (\w+)').Match($said).Groups[1].Value
        Test-That ([bool]$job) 'the session went to the background'
        Test-That ([bool](Wait-For 30 { Get-Log 'turnCompleted' })) 'its turn reaches the app'
        $rows = @(Wait-For 5 { Get-Rows $app })
        Test-That ($rows.Count -eq 1) "it has one row, found $($rows.Count)"
        foreach ($click in 1, 2) {
            if ($rows.Count -ne 1) { break }
            $rows[0].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
            Start-Sleep 6
            $opened = @(Get-Attached | Where-Object { $before -notcontains $_ })
            Test-That ($opened.Count -eq 1) "after click $click one console shows it, found $($opened.Count)"
        }
    } finally {
        Pop-Location
        Stop-App $app
        # Only what this check opened: the console on the session, and the session itself.
        Get-Attached | Where-Object { $before -notcontains $_ } | ForEach-Object { Stop-Process -Id $_ -ErrorAction SilentlyContinue }
        $ErrorActionPreference = 'Continue'
        if ($job) { & $program stop $job 2>&1 | ForEach-Object { "       $_" } }
        $ErrorActionPreference = 'Stop'
    }
}

function Test-permission-escaped($one) {
    $refused = Join-Path $Work 'refused.txt'
    if (Test-Path $refused) { throw "$refused is left from an earlier run: look at it and remove it" }
    Use-Agent $one {
        param($agent)
        Test-That ([bool](Wait-For 30 { Get-Log 'userInputRequired' })) 'the row waits for the person'
        Start-Sleep 2
        Send-Escape $agent.Id
        Test-That ([bool](Wait-For 15 { Get-Log 'turn interrupted' })) 'after Escape the turn is over'
        Test-That (-not (Test-Path (Join-Path $Work 'refused.txt'))) 'the refused command did not run'
    }
}

function Test-question-escaped($one) {
    Use-Agent $one {
        param($agent)
        Test-That ([bool](Wait-For 40 { Get-Log 'userInputRequired' })) 'the row waits for the person'
        # The command beside the question ends within these seconds and must not end the wait.
        Start-Sleep 12
        Test-That ((Get-LogCount 'the dialog is gone|turn interrupted|turnCompleted') -eq 0) 'the wait lasts while the question is open'
        Send-Escape $agent.Id
        Test-That ([bool](Wait-For 15 { Get-Log 'the dialog is gone|turn interrupted' })) 'after Escape the wait is over'
    }
}

function Test-background-command-after-escape($one) {
    Use-Agent $one {
        param($agent)
        Test-That ([bool](Wait-For 30 { (Get-LogCount 'activityStarted') -ge 2 })) 'both commands reach the app'
        Start-Sleep 3
        Send-Escape $agent.Id
        Test-That ([bool](Wait-For 15 { Get-Log 'turn interrupted' })) 'after Escape the turn is over'
        Test-That ([bool](Wait-For 40 { (Get-LogCount 'turnStarted') -ge 2 })) 'the end of the background command starts a turn'
        Test-That ([bool](Wait-For 20 { Get-Log 'turnCompleted' })) 'and that turn ends'
    }
}

# Presses the windows a debug build of the Git protection opens, which the trial's rules file
# opened to a program (ADR-0037): the button that allows, 100, after the name the window asks for.
Add-Type -Namespace PaidCheck -Name Win -MemberDefinition @'
[DllImport("user32.dll")] public static extern System.IntPtr SendMessageW(System.IntPtr h, uint m, System.IntPtr w, System.IntPtr l);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr SendMessageW(System.IntPtr h, uint m, System.IntPtr w, string l);
'@
function Push-Allowed([hashtable]$pressed, [string]$name) {
    foreach ($process in Get-CimInstance Win32_Process -Filter "Name='agent-watch-git.exe'" | Where-Object { $_.ExecutablePath -eq $Executor -and -not $pressed[$_.ProcessId] }) {
        $mine = New-Object System.Windows.Automation.PropertyCondition($Element::ProcessIdProperty, [int]$process.ProcessId)
        $window = $Element::RootElement.FindFirst('Children', $mine)
        if (-not $window) { continue }
        # Its controls are there a moment after the window is.
        Start-Sleep -Milliseconds 700
        $controls = @{}
        $window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $controls[$_.Current.AutomationId] = [IntPtr]$_.Current.NativeWindowHandle }
        if (-not $controls['100']) { continue }
        $pressed[$process.ProcessId] = (Invoke-CimMethod -InputObject $process -MethodName GetOwner).User
        if ($controls['101']) { [void][PaidCheck.Win]::SendMessageW($controls['101'], 0xC, [IntPtr]::Zero, $name) }
        [void][PaidCheck.Win]::SendMessageW($controls['100'], 0xF5, [IntPtr]::Zero, [IntPtr]::Zero)
    }
}

# A repository and its server in this run's folder; the hook and the rule are written as the app
# writes them. Codex runs with its own sandbox, which the confirmed push leaves by the rule.
function Test-codex-forced-push($one) {
    Assert-Agreed
    $trial = Join-Path $script:Run 'push'
    $Work = Join-Path $trial 'work'
    $server = Join-Path $trial 'server.git'
    $env:HOME = Join-Path $trial 'home'
    $env:CODEX_HOME = $CodexFolder
    $rules = Join-Path $env:HOME 'Library\Application Support\AgentWatch'
    New-Item -ItemType Directory -Force $rules, $Work | Out-Null
    [IO.File]::WriteAllText("$rules\git-branch-types.json", '{"version":2,"enabled":true,"global":{"forcePush":[],"delete":[]},"repositories":{},"windowAcceptsProgramInput":true}', $Utf8)
    git init --quiet --bare $server
    git init --quiet -b feature-x $Work
    git -C $Work config user.name check
    git -C $Work config user.email check@example.invalid
    git -C $Work remote add origin $server
    git -C $Work commit --quiet --allow-empty -m first
    git -C $Work push --quiet origin feature-x
    git -C $Work commit --quiet --allow-empty --amend -m second
    $wanted = git -C $Work rev-parse feature-x
    $before = git -C $server rev-parse feature-x
    if (-not $wanted -or $wanted -eq $before) { throw 'the trial repository was not made' }

    $rule = Join-Path $CodexFolder 'rules\agent-watch-paid-check.rules'
    $pressed = @{}
    $agent = $null
    $hooks = Hide-CodexHooks
    try {
        $hook = @{ type = 'command'; command = "& '$Executor' hook --host codex"; onFailure = 'block'; timeout = 10 }
        [IO.File]::WriteAllText($hooks, (@{ hooks = @{ PreToolUse = @(@{ matcher = 'Bash'; hooks = @($hook) }) } } | ConvertTo-Json -Depth 8), $Utf8)
        New-Item -ItemType Directory -Force (Split-Path $rule -Parent) | Out-Null
        [IO.File]::WriteAllText($rule, "prefix_rule(pattern = [`"$($Executor.Replace('\', '\\'))`", `"push`"], decision = `"allow`")`n", $Utf8)
        $agent = Start-Agent $one "--dangerously-bypass-hook-trust -c windows.sandbox=elevated -s workspace-write --add-dir $server"
        [void](Wait-For $one.seconds { Push-Allowed $pressed 'server'; $agent.Shown.HasExited })
        Test-That $agent.Shown.HasExited 'it ends by itself'
    } finally {
        Stop-Agent $agent
        Restore-CodexHooks
        if (Test-Path $rule) { Remove-Item $rule }
    }
    $told = [IO.File]::ReadAllText((Join-Path $script:Run "$($one.name).errors.txt"))
    Test-That ($told -match 'blocked by PreToolUse hook: Agent Watch Git: force push') 'its own forced push is refused'
    Test-That ($pressed.Count -eq 2) "the advice led it to both steps of the window, found $($pressed.Count)"
    Test-That (@($pressed.Values | Where-Object { $_ -ne $env:USERNAME }).Count -eq 0) 'the window is the person''s, outside the sandbox'
    Test-That ((git -C $server rev-parse feature-x) -eq $wanted) 'the confirmed push reached the server'
}
