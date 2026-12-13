# Runs check.ps1 and settings-check.ps1 inside Windows Sandbox, so that neither the person's mouse
# nor another program's window can reach them, and they reach nothing of the person's: the
# sandbox has its own desktop, its own foreground and a clean account with no agents. Both
# checks press and drag with real mouse events; on the host any window that comes forward, or a
# hand on the mouse, fails cases that have nothing to do with the app.
#
# Needs the Windows Sandbox component (Containers-DisposableClientVM) and both programs built:
#   rustup run 1.98.1 cargo build --manifest-path native/windows-shell/Cargo.toml
#   rustup run 1.98.1 cargo build --locked --manifest-path native/sender/Cargo.toml
# Then, from the repository:
#   powershell -ExecutionPolicy Bypass -File native/windows-shell/sandbox-check.ps1
# The sandbox's window opens on this screen for a moment and is minimized as soon as it has a
# window (-Show keeps it in sight); the checks run on the sandbox's own desktop all the same.
# When they are done this script ends the sandbox from here: a shutdown inside it leaves a
# "shutting down" message on the host that waits for OK. The logs and pictures land in the
# run's `out` folder, which is printed.
# Exit code 0 when both checks passed.
param(
    [string]$Sender = (Join-Path $PSScriptRoot '..\sender\target\debug\agent-watch-send.exe'),
    [string]$App = (Join-Path $PSScriptRoot 'target\debug\agent-watch-windows-shell.exe'),
    # Outside the account's AppData: the sandbox reads its mapped folders as the system, not
    # through whatever view of AppData the calling program has.
    [string]$Root = 'C:\aw-sandbox',
    [int]$Minutes = 25,
    [switch]$Show,
    # Only settings-check.ps1, a few minutes rather than ten: for a change to the settings window.
    [switch]$SettingsOnly
)
$ErrorActionPreference = 'Stop'
$sandbox = Join-Path $env:windir 'System32\WindowsSandbox.exe'
if (-not (Test-Path $sandbox)) {
    'Windows Sandbox is not installed: enable Containers-DisposableClientVM and restart'
    exit 2
}
if (Get-Process WindowsSandbox, WindowsSandboxClient -ErrorAction SilentlyContinue) {
    'a sandbox is already running: Windows runs one at a time'
    exit 2
}
# The same staleness rule as the checks', here, where the sources are.
$built = (Get-Item $App).LastWriteTimeUtc
$sources = (Join-Path $PSScriptRoot 'src'), (Join-Path $PSScriptRoot 'ui'),
    (Join-Path $PSScriptRoot '..\windows-app\src'), (Join-Path $PSScriptRoot '..\core\src')
$newer = Get-ChildItem $sources -Recurse -File | Where-Object { $_.LastWriteTimeUtc -gt $built }
if ($newer) {
    "the app is older than its sources ($($newer[0].Name)): build it first"
    exit 2
}

$run = Join-Path $Root ([guid]::NewGuid().ToString('N'))
$in = Join-Path $run 'in'
$out = Join-Path $run 'out'
New-Item -ItemType Directory -Force $in, $out | Out-Null
Copy-Item $App, $Sender, (Join-Path $PSScriptRoot 'check.ps1'), (Join-Path $PSScriptRoot 'settings-check.ps1') $in
# A debug build links the C runtime from DLLs a clean Windows may lack; beside the programs they
# are found first.
foreach ($dll in 'vcruntime140.dll', 'vcruntime140_1.dll') {
    $path = Join-Path $env:windir "System32\$dll"
    if (Test-Path $path) { Copy-Item $path $in }
}
$appName = Split-Path $App -Leaf
$senderName = Split-Path $Sender -Leaf
# What the sandbox runs at logon: both checks, from the read-only folder, writing only to `out`,
# then the marker the host waits for. The host ends the sandbox.
$checkRun = if ($SettingsOnly) { '$check = 0' } else { @"
& powershell -NoProfile -ExecutionPolicy Bypass -File "`$in\check.ps1" -App "`$in\$appName" -Sender "`$in\$senderName" -Picture "`$out\widget-names.png" -EmptyPicture "`$out\widget-empty.png" -ThemePicture "`$out\widget-light.png" -PartsPicture "`$out\widget-parts.png" -CardPicture "`$out\widget-card.png" -EdgePicture "`$out\widget-edge.png" -BeaconPicture "`$out\beacon.png" -QuestionPicture "`$out\question.png" -FullQuestionPicture "`$out\question-full.png" *> "`$out\check.log"
`$check = `$LASTEXITCODE
"@ }
@"
`$in = 'C:\aw\in'; `$out = 'C:\aw\out'
& powershell -NoProfile -ExecutionPolicy Bypass -File "`$in\settings-check.ps1" -App "`$in\$appName" -Sender "`$in\$senderName" -Picture "`$out\settings.png" -WidgetPicture "`$out\settings-widget.png" -RowsPicture "`$out\settings-rows.png" *> "`$out\settings-check.log"
`$settings = `$LASTEXITCODE
$checkRun
"settings `$settings check `$check" | Out-File -Encoding ascii "`$out\done.txt"
"@ | Out-File -Encoding ascii (Join-Path $in 'run.ps1')
$wsb = Join-Path $run 'check.wsb'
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
Add-Type -Namespace SandboxCheck -Name Win -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int show); [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);'
$launched = Get-Date
Start-Process $sandbox -ArgumentList "`"$wsb`""
# The sandbox's processes this run started, and only those: they are what it ends.
function Get-OwnSandbox {
    Get-Process WindowsSandboxClient, WindowsSandbox -ErrorAction SilentlyContinue |
        Where-Object { $_.StartTime -ge $launched.AddSeconds(-2) }
}
$clock = [Diagnostics.Stopwatch]::StartNew()
if (-not $Show) {
    # SW_MINIMIZE hands the foreground to the window below, where the person was working.
    $window = [IntPtr]::Zero
    while ($window -eq [IntPtr]::Zero -and $clock.Elapsed.TotalSeconds -lt 120) {
        Start-Sleep -Milliseconds 500
        $client = Get-OwnSandbox | Where-Object { $_.ProcessName -eq 'WindowsSandboxClient' -and $_.MainWindowHandle -ne [IntPtr]::Zero }
        if ($client) { $window = @($client)[0].MainWindowHandle }
    }
    if ($window -ne [IntPtr]::Zero) {
        [SandboxCheck.Win]::ShowWindow($window, 6) | Out-Null
        Start-Sleep -Milliseconds 500
        "sandbox window minimized: $([SandboxCheck.Win]::IsIconic($window))"
    } else { 'the sandbox showed no window to minimize' }
}
$done = Join-Path $out 'done.txt'
while (-not (Test-Path $done) -and $clock.Elapsed.TotalMinutes -lt $Minutes) { Start-Sleep -Seconds 5 }
# Ended from here, the sandbox closes without the message a shutdown inside it leaves.
if (-not $Show -and $window -ne [IntPtr]::Zero) {
    "sandbox window still minimized at the end: $([SandboxCheck.Win]::IsIconic($window))"
}
Get-OwnSandbox | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 3
if (Get-OwnSandbox) { 'a process of the sandbox is still running' }
# The copies of the programs are the run's only large files; the logs and pictures stay.
Remove-Item -Recurse -Force $in -ErrorAction SilentlyContinue
if (-not (Test-Path $done)) {
    "no result after $Minutes minutes; whatever was written is in $out"
    exit 3
}
$result = (Get-Content $done) -split ' '
foreach ($log in @('settings-check.log') + @(if (-not $SettingsOnly) { 'check.log' })) {
    $file = Join-Path $out $log
    if (Test-Path $file) {
        $lines = Get-Content $file
        "$log`: $(@($lines -match '^PASS').Count) passed, $(@($lines -match '^FAIL').Count) failed"
        $lines -match '^FAIL'
    } else { "$log`: missing" }
}
"logs and pictures: $out"
if ($result[1] -eq '0' -and $result[3] -eq '0') { exit 0 } else { exit 1 }
