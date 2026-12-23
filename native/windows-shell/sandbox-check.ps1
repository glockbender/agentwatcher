# Runs check.ps1, settings-check.ps1, projects-check.ps1 and tray-check.ps1 inside Windows
# Sandbox, so that neither the person's mouse nor another program's window can reach them, and
# they reach nothing of the person's: the sandbox has its own desktop, its own foreground and a
# clean account with no agents. They press and drag with real mouse events; on the host any window
# that comes forward, or a hand on the mouse, fails cases that have nothing to do with the app.
#
# The settings check runs the app from under an account folder named in Cyrillic with a space, the
# hardest path the installer meets.
#
# Needs the Windows Sandbox component (Containers-DisposableClientVM) and three programs built:
#   rustup run 1.98.1 cargo build --manifest-path native/windows-shell/Cargo.toml
#   rustup run 1.98.1 cargo build --locked --manifest-path native/sender/Cargo.toml
#   rustup run 1.98.1 cargo build --locked --manifest-path native/git-protection/Cargo.toml
# Then, from the repository:
#   powershell -ExecutionPolicy Bypass -File native/windows-shell/sandbox-check.ps1
# The sandbox's window opens on this screen for some seconds and goes under every other window
# once the checks inside it have the pointer (-Show keeps it in front); they run on the
# sandbox's own desktop all the same.
# When they are done this script ends the sandbox from here: a shutdown inside it leaves a
# "shutting down" message on the host that waits for OK. It ends only the processes its own
# launch started (sandbox-lifecycle.ps1), so another program's sandbox is left alone. The logs
# and pictures land in the run's `out` folder, which is printed.
# Exit code 0 when every check passed, 4 when the sandbox lost its input twice: a sandbox now and
# then starts with no input desktop, and such a run is repeated once.
param(
    [string]$Sender = (Join-Path $PSScriptRoot '..\sender\target\debug\agent-watch-send.exe'),
    [string]$App = (Join-Path $PSScriptRoot 'target\debug\agent-watch-windows-shell.exe'),
    [string]$Executor = (Join-Path $PSScriptRoot '..\git-protection\target\debug\agent-watch-git.exe'),
    # Outside the account's AppData: the sandbox reads its mapped folders as the system, not
    # through whatever view of AppData the calling program has.
    [string]$Root = 'C:\aw-sandbox',
    [int]$Minutes = 25,
    [switch]$Show,
    # Only settings-check.ps1, a few minutes rather than ten: for a change to the settings window.
    [switch]$SettingsOnly,
    # Only projects-check.ps1, about two minutes: for a change to the Projects & Recent window.
    [switch]$ProjectsOnly,
    # Only tray-check.ps1, about a minute: for a change to the icon's menu.
    [switch]$TrayOnly,
    # Only check.ps1, about eight minutes: for a change to the widget or the beacon.
    [switch]$WidgetOnly,
    # No check but guide-pictures.ps1, about three minutes: draws the pictures of
    # docs/guide/windows.md again, into the run's `out` folder.
    [switch]$PicturesOnly,
    # Set on the one repeat of a run whose sandbox lost its input.
    [switch]$Repeated
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'sandbox-lifecycle.ps1')
if (-not (Test-Path $SandboxExe)) {
    'Windows Sandbox is not installed: enable Containers-DisposableClientVM and restart'
    exit 2
}
if (Test-AnySandbox) {
    'a sandbox is already running: Windows runs one at a time'
    exit 2
}
# Every program that goes in is a build of the sources as they are now.
. (Join-Path $PSScriptRoot 'freshness.ps1')
foreach ($program in $App, $Sender, $Executor) {
    if (-not (Test-Path $program)) {
        "no ${program}: build it first"
        exit 2
    }
    if ($newer = Get-NewerSource $program) {
        "$(Split-Path $program -Leaf) is older than its sources ($newer): build it first"
        exit 2
    }
}

$run = Join-Path $Root ([guid]::NewGuid().ToString('N'))
$in = Join-Path $run 'in'
$out = Join-Path $run 'out'
New-Item -ItemType Directory -Force $in, $out | Out-Null
Copy-Item $App, $Sender, (Join-Path $PSScriptRoot 'check.ps1'), (Join-Path $PSScriptRoot 'settings-check.ps1'), (Join-Path $PSScriptRoot 'projects-check.ps1'), (Join-Path $PSScriptRoot 'tray-check.ps1'), (Join-Path $PSScriptRoot 'guide-pictures.ps1'), (Join-Path (Split-Path $PSScriptRoot -Parent) 'windows-app\tests\programs\codex-app-server.ps1') $in
Copy-Item (Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) 'Fixtures\Recorded') $in -Recurse
Copy-Item $Executor (Join-Path $in 'agent-watch-git.exe')
# A debug build links the C runtime from DLLs a clean Windows may lack; beside the programs they
# are found first.
foreach ($dll in 'vcruntime140.dll', 'vcruntime140_1.dll') {
    $path = Join-Path $env:windir "System32\$dll"
    if (Test-Path $path) { Copy-Item $path $in }
}
# This machine's Git, read-only, for the Working Copies page's scan: a clean Windows has none,
# and nothing is downloaded for the check. Without it the page's scan cases say so and fail.
$gitHome = $null
$gitCommand = Get-Command git.exe -ErrorAction SilentlyContinue | Select-Object -First 1
# Git for Windows answers from `cmd`, `bin` or `mingw64\bin`: its home is the folder above that
# holds `cmd\git.exe`.
if ($gitCommand) {
    $folder = Split-Path $gitCommand.Source -Parent
    while ($folder -and -not (Test-Path (Join-Path $folder 'cmd\git.exe'))) { $folder = Split-Path $folder -Parent }
    $gitHome = $folder
}
$gitMapping = if ($gitHome) {
    "<MappedFolder><HostFolder>$gitHome</HostFolder><SandboxFolder>C:\aw\git</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>"
} else { '' }
$appName = Split-Path $App -Leaf
$senderName = Split-Path $Sender -Leaf
# What the sandbox runs at logon: the checks, from the read-only folder, writing only to `out`,
# then the marker the host waits for. The host ends the sandbox.
$settingsRun = if ($ProjectsOnly -or $WidgetOnly -or $TrayOnly -or $PicturesOnly) { '$settings = 0' } else { @"
`$person = -join [char[]](0x0418, 0x0432, 0x0430, 0x043D, 0x20, 0x041F, 0x0435, 0x0442, 0x0440, 0x043E, 0x0432)
`$installed = "C:\Users\`$person\AppData\Local\AgentWatch\current"
New-Item -ItemType Directory -Force `$installed | Out-Null
Copy-Item "`$in\*.exe", "`$in\*.dll" `$installed
& powershell -NoProfile -ExecutionPolicy Bypass -File "`$in\settings-check.ps1" -App "`$installed\$appName" -Sender "`$installed\$senderName" -Picture "`$out\settings.png" -WidgetPicture "`$out\settings-widget.png" -RowsPicture "`$out\settings-rows.png" -OrderPicture "`$out\settings-order.png" -BeaconPagePicture "`$out\settings-beacon.png" *> "`$out\settings-check.log"
`$settings = `$LASTEXITCODE
"@ }
$projectsRun = if ($SettingsOnly -or $WidgetOnly -or $TrayOnly -or $PicturesOnly) { '$projects = 0' } else { @"
& powershell -NoProfile -ExecutionPolicy Bypass -File "`$in\projects-check.ps1" -App "`$in\$appName" -Sender "`$in\$senderName" -Pictures "`$out" *> "`$out\projects-check.log"
`$projects = `$LASTEXITCODE
"@ }
$trayRun = if ($SettingsOnly -or $ProjectsOnly -or $WidgetOnly -or $PicturesOnly) { '$tray = 0' } else { @"
& powershell -NoProfile -ExecutionPolicy Bypass -File "`$in\tray-check.ps1" -App "`$in\$appName" -Sender "`$in\$senderName" -Pictures "`$out" *> "`$out\tray-check.log"
`$tray = `$LASTEXITCODE
"@ }
$checkRun = if ($SettingsOnly -or $ProjectsOnly -or $TrayOnly) { '$check = 0' } elseif ($PicturesOnly) { @"
& powershell -NoProfile -ExecutionPolicy Bypass -File "`$in\guide-pictures.ps1" -App "`$in\$appName" -Sender "`$in\$senderName" -Pictures "`$out" *> "`$out\guide-pictures.log"
`$check = `$LASTEXITCODE
"@ } else { @"
& powershell -NoProfile -ExecutionPolicy Bypass -File "`$in\check.ps1" -App "`$in\$appName" -Sender "`$in\$senderName" -Picture "`$out\widget-names.png" -EmptyPicture "`$out\widget-empty.png" -ThemePicture "`$out\widget-light.png" -PartsPicture "`$out\widget-parts.png" -CardPicture "`$out\widget-card.png" -EdgePicture "`$out\widget-edge.png" -BeaconPicture "`$out\beacon.png" -QuestionPicture "`$out\question.png" -FullQuestionPicture "`$out\question-full.png" -LimitsPicture "`$out\limits.png" *> "`$out\check.log"
`$check = `$LASTEXITCODE
"@ }
@"
`$in = 'C:\aw\in'; `$out = 'C:\aw\out'
# Some sandboxes start without an input desktop: the pointer reads 0,0, no window comes to the
# front, and it stays so for the whole run. Such a run is told apart before the checks start.
Add-Type -Namespace Probe -Name Win -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y); [DllImport("user32.dll")] public static extern bool GetCursorPos(out long p);'
`$clock = [Diagnostics.Stopwatch]::StartNew(); `$reached = `$false
while (-not `$reached -and `$clock.Elapsed.TotalSeconds -lt 20) {
    [Probe.Win]::SetCursorPos(200, 200) | Out-Null
    `$p = 0L; [Probe.Win]::GetCursorPos([ref]`$p) | Out-Null
    `$reached = (`$p -band 0xffffffffL) -eq 200 -and (`$p -shr 32) -eq 200
    if (-not `$reached) { Start-Sleep -Milliseconds 500 }
}
if (-not `$reached) {
    "input lost before the checks: the pointer stays away for 20 s" | Out-File -Encoding ascii "`$out\input.txt"
    "settings 99 check 99 projects 99 tray 99" | Out-File -Encoding ascii "`$out\done.txt"
    exit
}
"the pointer reached its place `$([int]`$clock.Elapsed.TotalSeconds) s after logon" | Out-File -Encoding ascii "`$out\input.txt"
$settingsRun
$projectsRun
$trayRun
$checkRun
"settings `$settings check `$check projects `$projects tray `$tray" | Out-File -Encoding ascii "`$out\done.txt"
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
    $gitMapping
  </MappedFolders>
  <LogonCommand><Command>powershell -NoProfile -ExecutionPolicy Bypass -File C:\aw\in\run.ps1</Command></LogonCommand>
</Configuration>
"@ | Out-File -Encoding utf8 $wsb

"run folder: $run"
Add-Type -Namespace SandboxCheck -Name Win -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int show); [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h); [DllImport("user32.dll")] public static extern bool EnableWindow(IntPtr h, bool on); [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h); [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); [StructLayout(LayoutKind.Sequential)] public struct LastInput { public uint Size; public uint Time; } [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LastInput info);'
# How long this machine had no input when the sandbox started: a clue, should a sandbox's lost
# input turn out to follow the host's.
$last = New-Object SandboxCheck.Win+LastInput
$last.Size = 8
[SandboxCheck.Win]::GetLastInputInfo([ref]$last) | Out-Null
"this machine idle for $([int](([Environment]::TickCount - $last.Time) / 1000)) s at launch"
Start-OwnSandbox $wsb
$clock = [Diagnostics.Stopwatch]::StartNew()
if (-not $Show) {
    $window = [IntPtr]::Zero
    while ($window -eq [IntPtr]::Zero -and $clock.Elapsed.TotalSeconds -lt 120) {
        Start-Sleep -Milliseconds 500
        $client = Get-OwnSandbox | Where-Object { $_.ProcessName -eq 'WindowsSandboxClient' -and $_.MainWindowHandle -ne [IntPtr]::Zero }
        if ($client) { $window = @($client)[0].MainWindowHandle }
    }
    # A sandbox whose window stays minimized loses its input: the pointer reads 0,0 and no window
    # comes to the front, for the rest of the run. So the window is minimized only for a moment,
    # which hands the foreground back to the window below, where the person was working; it is
    # then restored without being activated and put under every other window. Not before the
    # probe inside has the pointer, or has given up on it.
    $inputFile = Join-Path $out 'input.txt'
    while ($window -ne [IntPtr]::Zero -and -not (Test-Path $inputFile) -and $clock.Elapsed.TotalSeconds -lt 150) {
        Start-Sleep -Milliseconds 500
    }
    if ($window -ne [IntPtr]::Zero) {
        [SandboxCheck.Win]::ShowWindow($window, 6) | Out-Null
        Start-Sleep -Milliseconds 300
        # SW_SHOWNOACTIVATE, then HWND_BOTTOM with SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE.
        [SandboxCheck.Win]::ShowWindow($window, 4) | Out-Null
        [SandboxCheck.Win]::SetWindowPos($window, [IntPtr]1, 0, 0, 0, 0, 0x13) | Out-Null
        # The window may stay the active one all the same, and then this machine's mouse goes into
        # the sandbox: the pointer inside stood 11 pixels off where a check had put it in 5 of 60
        # moves, and clicks and hovers missed (Measured on Windows 10.0.22621). Disabled, the
        # window takes no input from here; what the checks send inside is their own.
        [SandboxCheck.Win]::EnableWindow($window, $false) | Out-Null
        Start-Sleep -Milliseconds 300
        "sandbox window behind the others: minimized $([SandboxCheck.Win]::IsIconic($window)), in front $([SandboxCheck.Win]::GetForegroundWindow() -eq $window), takes input $([SandboxCheck.Win]::IsWindowEnabled($window))"
    } else { 'the sandbox showed no window to put behind' }
}
$done = Join-Path $out 'done.txt'
Wait-SandboxDone $done $Minutes | Out-Null
# Ended from here, the sandbox closes without the message a shutdown inside it leaves.
if (-not $Show -and $window -ne [IntPtr]::Zero) {
    "sandbox window at the end: minimized $([SandboxCheck.Win]::IsIconic($window)), in front $([SandboxCheck.Win]::GetForegroundWindow() -eq $window)"
}
Stop-OwnSandbox
# The copies of the programs are the run's only large files; the logs and pictures stay.
Remove-Item -Recurse -Force $in -ErrorAction SilentlyContinue
if (-not (Test-Path $done)) {
    "no result; whatever was written is in $out"
    exit 3
}
$result = (Get-Content $done) -split ' '
# 99 from settings-check.ps1, or from the probe before it (the count of failures is the other
# exit codes): the sandbox lost its input, which says
# nothing of the app. Such a run is repeated once.
if (Test-Path (Join-Path $out 'input.txt')) { Get-Content (Join-Path $out 'input.txt') }
if ($result[1] -eq '99') {
    $why = if (Test-Path (Join-Path $out 'input.txt')) { Get-Content (Join-Path $out 'input.txt') } else { 'input lost during settings-check.ps1' }
    "the sandbox lost its input: $why; logs and pictures: $out"
    if (-not $Repeated) {
        'running it once more'
        & $PSCommandPath @PSBoundParameters -Repeated
        exit $LASTEXITCODE
    }
    exit 4
}
$logs = if ($SettingsOnly) { 'settings-check.log' } elseif ($ProjectsOnly) { 'projects-check.log' } elseif ($WidgetOnly) { 'check.log' } elseif ($TrayOnly) { 'tray-check.log' } elseif ($PicturesOnly) { 'guide-pictures.log' } else { 'settings-check.log', 'projects-check.log', 'tray-check.log', 'check.log' }
foreach ($log in $logs) {
    $file = Join-Path $out $log
    if (Test-Path $file) {
        $lines = Get-Content $file
        "$log`: $(@($lines -match '^PASS').Count) passed, $(@($lines -match '^FAIL').Count) failed"
        $lines -match '^FAIL'
    } else { "$log`: missing" }
}
"logs and pictures: $out"
if ($result[1] -eq '0' -and $result[3] -eq '0' -and $result[5] -eq '0' -and $result[7] -eq '0') { exit 0 } else { exit 1 }
