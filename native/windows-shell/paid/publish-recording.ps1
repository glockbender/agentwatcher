# Free, starts no agent: cleans a recording paid-check.ps1 took and writes it where tests read it.
#   powershell -ExecutionPolicy Bypass -File native/windows-shell/paid/publish-recording.ps1 `
#     -Recording C:\aw-paid\runs\20261223-101500\question.jsonl
# What stays and what is replaced: docs/recorded-sessions.md. Read the result before committing it.
param(
    [Parameter(Mandatory)][string]$Recording,
    [string]$CodexFolder = 'C:\aw-paid\codex',
    [string]$To = ''
)
$ErrorActionPreference = 'Stop'
if (-not $To) {
    $repository = Split-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) -Parent
    $To = Join-Path $repository "Fixtures\Recorded\$([IO.Path]::GetFileName($Recording))"
}
$utf8 = New-Object Text.UTF8Encoding $false
$about = [IO.File]::ReadAllText("$Recording.about").Trim()
$source = $Recording
if (($about | ConvertFrom-Json).agent -eq 'codex') {
    # A Codex subagent writes a file of its own: the beginnings and ends of its turns join the
    # recording under its name.
    $lines = New-Object Collections.Generic.List[string]
    $lines.AddRange([string[]]@([IO.File]::ReadAllLines($Recording) | Where-Object { $_.Trim() }))
    $agents = @($lines | Where-Object { $_ -match '^\{"at":\d+,"hook"' } | ForEach-Object { ($_ | ConvertFrom-Json).hook.agent_id } | Where-Object { $_ } | Select-Object -Unique)
    foreach ($agent in $agents) {
        $own = @(Get-ChildItem (Join-Path $CodexFolder 'sessions') -Recurse -Filter "*$agent.jsonl")
        if ($own.Count -ne 1) { throw "$($own.Count) files of the subagent, one is expected" }
        foreach ($line in [IO.File]::ReadAllLines($own[0].FullName)) {
            if ($line -notmatch '"type":"event_msg"' -or $line -notmatch '"type":"(task_started|turn_aborted|task_complete|item_completed)"') { continue }
            $entry = $line | ConvertFrom-Json
            if ($entry.type -ne 'event_msg' -or $entry.payload.type -notin 'task_started', 'turn_aborted', 'task_complete', 'item_completed') { continue }
            $at = [DateTimeOffset]::Parse($line.Substring($line.IndexOf('"timestamp":"') + 13, 24), [Globalization.CultureInfo]::InvariantCulture).ToUnixTimeMilliseconds()
            $lines.Add("{`"at`":$at,`"thread`":`"$agent`",`"line`":$line}")
        }
    }
    $source = "$Recording.whole"
    [IO.File]::WriteAllLines($source, $lines, $utf8)
}
Add-Type -Path (Join-Path $PSScriptRoot 'Scrub.cs') -ReferencedAssemblies System.Web.Extensions
[Scrub]::File($source, $To, $about)
"$([IO.File]::ReadAllLines($To).Count) lines: $To"
'Next: add its moments to Fixtures/Recorded/expected.json by what happened in the session, and run the tests of windows-app.'
