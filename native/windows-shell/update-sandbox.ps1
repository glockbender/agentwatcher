# Runs update-check.ps1 in Windows Sandbox: installs an older test build, refuses three bad feeds,
# updates to a newer one and uninstalls it, in a clean account with no network, where nothing of
# the person's is reached.
#
# Two test builds first, packed by release.ps1 with the feed the sandbox gives them and a key of
# the test's own (never the owner's):
#   agent-watch-feed-key new <scratch>\test.key        prints the test's public key
#   release.ps1 -Version 0.7.90 -KeyFile <scratch>\test.key -Feed C:\aw\feed -FeedKey <public> `
#       -Notes <a changelog with sections 0.7.90 and 0.7.91> -Output <scratch>\0.7.90
#   the same with -Version 0.7.91 and -Output <scratch>\0.7.91
# Then:
#   update-sandbox.ps1 -Old <scratch>\0.7.90 -New <scratch>\0.7.91 -KeyTool <agent-watch-feed-key.exe>
# The log and the picture of the update window land in the run's `out` folder, which is printed.
param(
    [Parameter(Mandatory = $true)][string]$Old,
    [Parameter(Mandatory = $true)][string]$New,
    [Parameter(Mandatory = $true)][string]$KeyTool,
    [string]$Root = 'C:\aw-sandbox',
    [int]$Minutes = 15
)
$ErrorActionPreference = 'Stop'
$sandbox = Join-Path $env:windir 'System32\WindowsSandbox.exe'
if (Get-Process WindowsSandbox, WindowsSandboxClient -ErrorAction SilentlyContinue) {
    'a sandbox is already running: Windows runs one at a time'
    exit 2
}
$oldVersion = ((Get-Content -Raw (Join-Path $Old 'releases.win.json')) | ConvertFrom-Json).Assets[0].Version
$newVersion = ((Get-Content -Raw (Join-Path $New 'releases.win.json')) | ConvertFrom-Json).Assets[0].Version

$run = Join-Path $Root ([guid]::NewGuid().ToString('N'))
$in = Join-Path $run 'in'
$out = Join-Path $run 'out'
New-Item -ItemType Directory -Force $in, $out | Out-Null
Copy-Item (Join-Path $Old "AgentWatch-$oldVersion-windows-x64-Setup.exe"), (Join-Path $PSScriptRoot 'update-check.ps1') $in

# The four feeds of the new version.
$package = "AgentWatch-$newVersion-full.nupkg"
$published = 'releases.win.json', 'releases.win.json.sig', $package
foreach ($name in 'other-key', 'empty', 'tampered', 'good') {
    New-Item -ItemType Directory -Force (Join-Path $in "feeds\$name") | Out-Null
}
foreach ($file in $published) {
    Copy-Item (Join-Path $New $file) (Join-Path $in 'feeds\good')
    Copy-Item (Join-Path $New $file) (Join-Path $in 'feeds\tampered')
    Copy-Item (Join-Path $New $file) (Join-Path $in 'feeds\other-key')
}
# Signed again with a key made for this run alone.
$otherKey = Join-Path $run 'other.key'
& $KeyTool new $otherKey | Out-Null
& $KeyTool sign $otherKey (Join-Path $in 'feeds\other-key\releases.win.json') | Out-Null
Remove-Item $otherKey
# One byte of the package changed, its size kept: only its SHA-256 can tell.
$bytes = [IO.File]::ReadAllBytes((Join-Path $in "feeds\tampered\$package"))
$bytes[$bytes.Length - 100] = $bytes[$bytes.Length - 100] -bxor 0xFF
[IO.File]::WriteAllBytes((Join-Path $in "feeds\tampered\$package"), $bytes)

@"
& powershell -NoProfile -ExecutionPolicy Bypass -File C:\aw\in\update-check.ps1 -OldVersion $oldVersion -NewVersion $newVersion *> C:\aw\out\update-check.log
"done `$LASTEXITCODE" | Out-File -Encoding ascii C:\aw\out\done.txt
"@ | Out-File -Encoding ascii (Join-Path $in 'run.ps1')
$wsb = Join-Path $run 'update.wsb'
@"
<Configuration>
  <Networking>Disable</Networking>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <AudioInput>Disable</AudioInput>
  <VideoInput>Disable</VideoInput>
  <MappedFolders>
    <MappedFolder><HostFolder>$in</HostFolder><SandboxFolder>C:\aw\in</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$out</HostFolder><SandboxFolder>C:\aw\out</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
  </MappedFolders>
  <LogonCommand><Command>powershell -NoProfile -ExecutionPolicy Bypass -File C:\aw\in\run.ps1</Command></LogonCommand>
</Configuration>
"@ | Out-File -Encoding utf8 $wsb

"run folder: $run"
$launched = Get-Date
Start-Process $sandbox -ArgumentList "`"$wsb`""
$done = Join-Path $out 'done.txt'
$clock = [Diagnostics.Stopwatch]::StartNew()
while (-not (Test-Path $done) -and $clock.Elapsed.TotalMinutes -lt $Minutes) { Start-Sleep -Seconds 5 }
Get-Process WindowsSandboxClient, WindowsSandbox -ErrorAction SilentlyContinue |
    Where-Object { $_.StartTime -ge $launched.AddSeconds(-2) } | Stop-Process -Force -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force $in -ErrorAction SilentlyContinue
if (-not (Test-Path $done)) {
    "no result after $Minutes minutes; whatever was written is in $out"
    exit 3
}
$lines = Get-Content (Join-Path $out 'update-check.log')
"update-check.log: $(@($lines -match '^PASS').Count) passed, $(@($lines -match '^FAIL').Count) failed"
$lines -match '^FAIL'
"log and picture: $out"
if ((Get-Content $done) -eq 'done 0') { exit 0 } else { exit 1 }
