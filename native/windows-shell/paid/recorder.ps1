# Records one real session for Fixtures/Recorded: every hook the app asks for, each line of the
# transcript and each change of Claude's record of the process, all on one clock (Unix
# milliseconds). The result is raw and stays outside the repository: publish-recording.ps1 cleans it.
$ClaudeEvents = 'SessionStart', 'UserPromptSubmit', 'PreToolUse', 'PermissionRequest', 'PostToolUseFailure', 'PermissionDenied', 'PreCompact', 'PostCompact', 'SubagentStart', 'SubagentStop', 'Stop', 'StopFailure', 'SessionEnd', 'Elicitation', 'ElicitationResult'
$CodexEvents = 'Interrupt', 'PermissionRequest', 'PostCompact', 'PreCompact', 'PreToolUse', 'SessionEnd', 'SessionStart', 'Stop', 'SubagentStart', 'SubagentStop', 'UserPromptSubmit'

function Get-Now { [long](([DateTime]::UtcNow.Ticks - 621355968000000000L) / 10000) }

# The hooks file of a recording, and the program its hooks call.
function New-Hooks([string]$to, [string[]]$events, [string]$form) {
    $keeper = Join-Path $script:Run 'keep-hook.exe'
    if (-not (Test-Path $keeper)) {
        Add-Type -OutputType ConsoleApplication -OutputAssembly $keeper -TypeDefinition ([IO.File]::ReadAllText("$PSScriptRoot\KeepHook.cs"))
    }
    $hooks = [ordered]@{}
    foreach ($event in $events) { $hooks[$event] = @(@{ hooks = @(@{ type = 'command'; command = ($form -f $keeper.Replace('\', '/')) }) }) }
    [IO.File]::WriteAllText($to, (@{ hooks = $hooks } | ConvertTo-Json -Depth 8), $Utf8)
}

# Codex reads its hooks from its own folder: the file there steps aside for a run and comes back.
function Hide-CodexHooks {
    $hooks = Join-Path $CodexFolder 'hooks.json'
    if (Test-Path $hooks) { Move-Item $hooks "$hooks.before-paid-check" }
    $hooks
}
function Restore-CodexHooks {
    $hooks = Join-Path $CodexFolder 'hooks.json'
    if (Test-Path "$hooks.before-paid-check") { Move-Item "$hooks.before-paid-check" $hooks -Force } elseif (Test-Path $hooks) { Remove-Item $hooks }
}

# The whole lines a file has gained since `$from.Offset`.
function Read-Lines($from) {
    $file = New-Object IO.FileStream $from.Path, 'Open', 'Read', 'ReadWrite,Delete'
    try {
        if ($file.Length -le $from.Offset) { return }
        [void]$file.Seek($from.Offset, 'Begin')
        $bytes = New-Object byte[] ($file.Length - $from.Offset)
        $read = $file.Read($bytes, 0, $bytes.Length)
        $end = [Array]::LastIndexOf($bytes, [byte]10, $read - 1)
        if ($end -lt 0) { return }
        $from.Offset += $end + 1
        $Utf8.GetString($bytes, 0, $end).Split("`n") | ForEach-Object { $_.Trim() } | Where-Object { $_ }
    } finally { $file.Dispose() }
}

function Save-Recording($one) {
    Assert-Agreed
    $kept = Join-Path $script:Run "$($one.name)-hooks"
    New-Item -ItemType Directory -Force $kept | Out-Null
    $env:AW_KEEP_HOOKS = $kept
    # No app listens there: the session is recorded, not shown.
    $env:AGENT_WATCH_SUPPORT_DIR = Join-Path $script:Run 'nobody'
    $isCodex = $one.agent -eq 'codex'
    $swapped = $false
    $agent = $null
    $out = New-Object Collections.Generic.List[string]
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
        if ($isCodex) {
            $env:CODEX_HOME = $CodexFolder
            $hooks = Hide-CodexHooks
            $swapped = $true
            New-Hooks $hooks $CodexEvents '& ''{0}'''
            $flags = '--dangerously-bypass-hook-trust -c windows.sandbox=unelevated -s read-only'
        } else {
            $env:CLAUDE_CONFIG_DIR = $ClaudeFolder
            $hooks = Join-Path $script:Run 'claude-hooks.json'
            New-Hooks $hooks $ClaudeEvents '{0}'
            $flags = "--model haiku --settings `"$hooks`" --allowedTools `"$($one.allowed)`""
        }
        $agent = Start-Agent $one $flags 'Minimized'
        $record = Join-Path $ClaudeFolder "sessions\$($agent.Id).json"
        $transcript = $null; $seen = @{}; $said = ''; $escapeAt = $null; $news = Get-Now
        while ($clock.Elapsed.TotalSeconds -lt $one.seconds) {
            foreach ($file in Get-ChildItem $kept -Filter *.json) {
                if ($seen[$file.Name]) { continue }
                $seen[$file.Name] = $true
                $text = [IO.File]::ReadAllText($file.FullName)
                $hook = $text | ConvertFrom-Json
                if (-not $transcript -and $hook.transcript_path) { $transcript = @{ Path = $hook.transcript_path; Offset = 0 } }
                $out.Add('{"at":' + $file.Name.Split('-')[0] + ',"hook":' + $text.Trim() + '}'); $news = Get-Now
                if ($one.escapeOn -and $null -eq $escapeAt -and "$($hook.hook_event_name) $($hook.tool_name)" -match $one.escapeOn) {
                    $escapeAt = $clock.Elapsed.TotalSeconds + $one.escapeAfter
                }
            }
            if ($transcript -and (Test-Path $transcript.Path)) {
                foreach ($line in Read-Lines $transcript) { $news = Get-Now; $out.Add("{`"at`":$news,`"line`":$line}") }
            }
            if (-not $isCodex) {
                $now = try { [IO.File]::ReadAllText($record) | ConvertFrom-Json } catch { $null }
                $words = "$($now.status)|$($now.waitingFor)|$($now.statusUpdatedAt)"
                if ($now -and $words -ne $said) {
                    $said = $words; $news = Get-Now
                    $out.Add("{`"at`":$news,`"record`":" + ($now | Select-Object status, waitingFor, statusUpdatedAt, updatedAt, pid, sessionId | ConvertTo-Json -Compress) + '}')
                }
            }
            if ($null -ne $escapeAt -and $clock.Elapsed.TotalSeconds -ge $escapeAt) {
                $escapeAt = [double]::MaxValue; $news = Get-Now
                $out.Add("{`"at`":$news,`"person`":`"escape`"}")
                Send-Escape $agent.Id
            }
            $silent = (Get-Now) - $news
            if ($silent -gt $one.quiet * 1000 -or ($agent.Shown.HasExited -and $silent -gt 1500)) { break }
            Start-Sleep -Milliseconds 40
        }
    } finally {
        if ($agent -and -not $agent.Shown.HasExited) {
            # Codex ends its rollout only when it is asked to leave.
            if ($isCodex) { Send-Keys $agent.Id "/quit`r"; [void]$agent.Shown.WaitForExit(3000) }
            Stop-Agent $agent
            $out.Add("{`"at`":$(Get-Now),`"person`":`"closed`"}")
        }
        if ($swapped) { Restore-CodexHooks }
    }
    $to = Join-Path $script:Run "$($one.name).jsonl"
    [IO.File]::WriteAllLines($to, $out, $Utf8)
    $version = ("$(& (Find-Agent $one.agent) --version)" -replace '^codex-cli\s+|\s*\(Claude Code\)', '').Trim()
    $about = [ordered]@{ agent = $one.agent; version = $version; system = "Windows $([Environment]::OSVersion.Version.ToString(3))"; headless = [bool]$one.headless; what = $one.what }
    [IO.File]::WriteAllText("$to.about", ($about | ConvertTo-Json -Compress), $Utf8)
    "$($out.Count) lines in $([int]$clock.Elapsed.TotalSeconds) s: $to"
    if (-not ($out -match '^\{"at":\d+,"hook"')) { throw 'the agent called no hook' }
    if ($one.escapeOn -and -not ($out -match '"person":"escape"')) { throw 'the moment to press Escape never came' }
}
