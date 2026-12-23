# The one way to start a check in which a real model answers. Each prompt is paid for by the
# account the agent is signed in to, so nothing starts until the owner has agreed to the number of
# prompts. What is paid, what is free and how a scenario is added: docs/paid-checks.md.
#
# Free, starts no agent:
#   powershell -ExecutionPolicy Bypass -File native/windows-shell/paid/paid-check.ps1
#     lists the scenarios;
#   the same with -Scenario permission-escaped,headless-run
#     says what they would send, and to whom.
# Paid, only after the owner's yes to this very run:
#   the same with -Scenario permission-escaped,headless-run -OwnerAgreedToPrompts 2
#
# Exit code: 0 done, 1 a check failed, 2 it could not start, 3 the owner's yes is missing.
[CmdletBinding(PositionalBinding = $false)]
param(
    [string[]]$Scenario = @(),
    # How many prompts the owner agreed to pay for. Any other number than the chosen scenarios
    # send starts nothing: a yes to two prompts is not a yes to five.
    [int]$OwnerAgreedToPrompts = 0,
    # Where the runs, the app's trial settings and the agents' own folders live.
    [string]$Root = 'C:\aw-paid',
    # Signed in by the person, once, and never the account's own folder.
    [string]$ClaudeFolder = '',
    [string]$CodexFolder = '',
    # The folder the agents work in, which the person has trusted in each of them.
    [string]$Work = '',
    [string]$Claude = '',
    [string]$Codex = '',
    [string]$App = ''
)
$ErrorActionPreference = 'Stop'
$script:Agreed = $false
if (-not $ClaudeFolder) { $ClaudeFolder = Join-Path $Root 'claude' }
if (-not $CodexFolder) { $CodexFolder = Join-Path $Root 'codex' }
if (-not $Work) { $Work = Join-Path $Root 'work' }
$Shell = Split-Path $PSScriptRoot -Parent
if (-not $App) { $App = Join-Path $Shell 'target\debug\agent-watch-windows-shell.exe' }
$catalogue = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'scenarios.json')) | ConvertFrom-Json
# `powershell -File` hands a list over as one word.
$names = @($Scenario | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if (-not $names) {
    foreach ($kind in 'check', 'recording') {
        "$($kind)s, each prompt is paid:"
        foreach ($one in $catalogue | Where-Object { $_.kind -eq $kind }) {
            '  {0,-36} {1,-7} {2} prompt  {3}' -f $one.name, $one.agent, $one.prompts, $one.what
        }
    }
    exit 0
}
$unknown = @($names | Where-Object { @($catalogue.name) -notcontains $_ })
if ($unknown) { "no such scenario: $($unknown -join ', ')"; exit 2 }
$chosen = @($names | Select-Object -Unique | ForEach-Object { $name = $_; $catalogue | Where-Object { $_.name -eq $name } })
$prompts = ($chosen | Measure-Object prompts -Sum).Sum

'PAID: a real model answers, and the account the agent is signed in to pays.'
foreach ($one in $chosen) {
    $folder = if ($one.agent -eq 'codex') { $CodexFolder } else { $ClaudeFolder }
    $model = if ($one.agent -eq 'codex') { "the folder's own model" } else { 'haiku' }
    "  $($one.name): $($one.agent), $model, $($one.prompts) prompt, folder $folder"
    "    $($one.what)"
}
"  prompts in all: $prompts"
# Loading these starts nothing, and what is missing is said before the owner is asked.
. (Join-Path $PSScriptRoot 'agents.ps1')
. (Join-Path $PSScriptRoot 'recorder.ps1')
. (Join-Path $PSScriptRoot 'checks.ps1')
$missing = @(Get-Missing $chosen)
$missing | ForEach-Object { "  missing: $_" }
if ($OwnerAgreedToPrompts -ne $prompts) {
    "Nothing was started. Ask the owner about this very run, then add: -OwnerAgreedToPrompts $prompts"
    exit 3
}
if ($missing) { 'Nothing was started.'; exit 2 }
$script:Agreed = $true

$script:Failed = 0
"  this run's files: $(New-Run)"
foreach ($one in $chosen) {
    "--- $($one.name)"
    try {
        if ($one.kind -eq 'recording') { Save-Recording $one } else { & "Test-$($one.name)" $one }
    } catch {
        $script:Failed++
        "[FAIL] $($one.name) stopped: $($_.Exception.Message)"
    }
}
if ($script:Failed) { "$($script:Failed) failed"; exit 1 }
'all done'
exit 0
