# Starts real agents for paid-check.ps1, in folders of their own. Loaded by it and by nothing else:
# without the owner's yes every start here refuses.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$Utf8 = New-Object Text.UTF8Encoding $false
$Native = Split-Path $Shell -Parent
$Executor = Join-Path $Native 'git-protection\target\debug\agent-watch-git.exe'

function Assert-Agreed { if (-not $script:Agreed) { throw 'no agent starts without the owner''s yes' } }

# The newest program of the desktop app, which updates itself, or the one on PATH.
function Find-Program([string]$named, [string]$folder, [string]$name) {
    if ($named) { return $named }
    $desktop = Get-ChildItem $folder -Recurse -Filter "$name.exe" -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
    if ($desktop) { return $desktop }
    (Get-Command $name -ErrorAction SilentlyContinue | Select-Object -First 1).Source
}
function Find-Agent([string]$agent) {
    if ($agent -eq 'codex') { return Find-Program $Codex "$env:LOCALAPPDATA\OpenAI\Codex\bin" 'codex' }
    Find-Program $Claude "$env:LOCALAPPDATA\Claude-Data" 'claude'
}

# The sender the trial folder's hooks call: the app wrote them there from Tooling.
function Get-ConnectedSender {
    $hooks = Join-Path $ClaudeFolder 'skills\agent-watch\hooks\hooks.json'
    if (-not (Test-Path $hooks)) { return }
    if ([IO.File]::ReadAllText($hooks) -match '"command"\s*:\s*"([^"]+agent-watch-send\.exe)"') { $Matches[1].Replace('\\', '\') }
}
. (Join-Path $Shell 'freshness.ps1')
# The connected sender is a copy, without Cargo's list of its sources: the folders are compared,
# less the files of the other systems.
function Test-OlderCopy([string]$program, [string[]]$sources) {
    $built = (Get-Item $program).LastWriteTimeUtc
    [bool](Get-ChildItem ($sources | ForEach-Object { Join-Path $Native $_ }) -Recurse -File -Exclude 'macos.rs', 'unix.rs' |
        Where-Object { $_.LastWriteTimeUtc -gt $built } | Select-Object -First 1)
}

# What a run needs and does not have, one line each.
function Get-Missing($chosen) {
    foreach ($agent in $chosen.agent | Select-Object -Unique) {
        $folder = if ($agent -eq 'codex') { $CodexFolder } else { $ClaudeFolder }
        $own = Join-Path $env:USERPROFILE ".$agent"
        if ([IO.Path]::GetFullPath($folder).TrimEnd('\') -eq $own) { "$folder is the account's own folder: a check never runs there" }
        elseif (-not (Test-Path $folder)) { "$folder does not exist: the person signs $agent in there first (docs/paid-checks.md)" }
        $path = Find-Agent $agent
        if (-not $path -or -not (Test-Path $path)) { "$agent.exe was not found: name it with -$agent" }
        if ($agent -eq 'codex' -and (Test-Path "$folder\hooks.json.before-paid-check")) {
            "an earlier run left $folder\hooks.json.before-paid-check: put it back as hooks.json first"
        }
    }
    $checks = @($chosen | Where-Object { $_.kind -eq 'check' })
    if ($checks.agent -contains 'codex') {
        if (-not (Test-Path $Executor)) { "the Git protection is not built: $Executor" }
        elseif (Get-NewerSource $Executor) { 'the Git protection is older than its sources: build it first' }
    }
    if ($checks.agent -notcontains 'claude') { return }
    if (-not (Test-Path $App)) { "the app is not built: $App" }
    elseif (Get-NewerSource $App) { 'the app is older than its sources: build it first' }
    $sender = Get-ConnectedSender
    if (-not $sender) { "$ClaudeFolder is not connected: connect it from Tooling of a debug copy of the app" }
    elseif (-not (Test-Path $sender)) { "the connected sender is gone: $sender" }
    elseif (Test-OlderCopy $sender 'sender\src', 'lookup\src', 'core\src') { "the connected sender is older than its sources: copy a fresh build to $sender" }
}

# A folder for this run, and an environment that names no session of ours to the agent.
function New-Run {
    $script:Run = Join-Path $Root ('runs\' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
    New-Item -ItemType Directory -Force $script:Run, $Work, (Join-Path $Root 'home') | Out-Null
    Get-ChildItem env: | Where-Object { $_.Name -like 'CLAUDE*' -or $_.Name -like 'CODEX*' } | ForEach-Object { [Environment]::SetEnvironmentVariable($_.Name, $null) }
    $env:AGENT_WATCH_HOME_DIR = Join-Path $Root 'home'
    $script:Run
}

# One agent with one prompt. A headless one answers into files; any other gets a console of its
# own, and the agent is the process under that console.
function Start-Agent($one, [string]$flags, [string]$window = 'Normal') {
    Assert-Agreed
    $program = Find-Agent $one.agent
    $isCodex = $one.agent -eq 'codex'
    $to = Join-Path $script:Run $one.name
    if ($one.headless) {
        [IO.File]::WriteAllText("$to.in", '')
        $words = if ($isCodex) { "exec --skip-git-repo-check $flags" } else { "-p $flags --" }
        $shown = Start-Process $program -ArgumentList "$words `"$($one.prompt)`"" -WorkingDirectory $Work -PassThru -WindowStyle Hidden -RedirectStandardInput "$to.in" -RedirectStandardOutput "$to.answer.txt" -RedirectStandardError "$to.errors.txt"
        # Without its handle the exit code is lost once the process has ended.
        $null = $shown.Handle
        return @{ Shown = $shown; Id = $shown.Id }
    }
    $words = if ($isCodex) { "-a on-request $flags" } else { "--permission-mode default $flags --" }
    $shown = Start-Process "$env:SystemRoot\System32\conhost.exe" -ArgumentList "`"$program`" $words `"$($one.prompt)`"" -WorkingDirectory $Work -PassThru -WindowStyle $window
    $name = Split-Path $program -Leaf
    $below = Wait-For 8 { Get-CimInstance Win32_Process -Filter "ParentProcessId=$($shown.Id) AND Name='$name'" }
    if (-not $below) { throw 'the agent did not start in its console' }
    @{ Shown = $shown; Id = $below.ProcessId }
}
function Stop-Agent($agent) {
    if ($agent -and -not $agent.Shown.HasExited) { Stop-Process -Id $agent.Id -ErrorAction SilentlyContinue }
}

# Keys go straight to the agent's console and to nothing else. A dialog is only ever closed with
# Escape: no check here allows a command, trusts a folder or signs in.
function Send-Keys([int]$id, [string]$text) {
    $codes = ($text.ToCharArray() | ForEach-Object { [int]$_ }) -join ','
    $code = "Add-Type -Path '$PSScriptRoot\Console.cs'; [AgentConsole]::Type($id, -join ([char[]]@($codes)))"
    $coded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
    Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', $coded -Wait -WindowStyle Hidden
}
function Send-Escape([int]$id) { Send-Keys $id ([string][char]27) }

# The first thing `$ask` answers within `$seconds`, or nothing.
function Wait-For([double]$seconds, [scriptblock]$ask) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $found = & $ask
        if ($found) { return $found }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt $seconds)
}
