# Installs, updates and uninstalls Agent Watch the way a person does, with Velopack's own
# programs, and checks each step. Runs inside Windows Sandbox only, started by
# update-sandbox.ps1: it installs into the account it runs in and ends its processes.
#
# $In holds the old version's installer and four feeds of the new one, each a folder the app
# reads as its feed (a test build names C:\aw\feed, see release.ps1 -Feed):
#   other-key   the feed signed with a key the app does not have
#   empty       nothing at all
#   tampered    the right signature, the package changed after it was signed
#   good        the release as it is published
param(
    [string]$In = 'C:\aw\in',
    [string]$Out = 'C:\aw\out',
    [Parameter(Mandatory = $true)][string]$OldVersion,
    [Parameter(Mandatory = $true)][string]$NewVersion
)
$ErrorActionPreference = 'Continue'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -ReferencedAssemblies System.Drawing @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class UpdateCheck {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  public static IntPtr Titled(uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      var s = new System.Text.StringBuilder(64); GetWindowText(h, s, 64);
      if (p == pid && IsWindowVisible(h) && s.ToString() == title) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static void Shot(IntPtr h, string path) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      b.Save(path, ImageFormat.Png);
    }
  }
}
'@

$failed = 0
function Test-That($name, $passed) {
    if ($passed) { "PASS $name" } else { "FAIL $name"; $script:failed++ }
}
$root = Join-Path $env:LOCALAPPDATA 'AgentWatch'
$current = Join-Path $root 'current'
$feed = 'C:\aw\feed'
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Agent Watch.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Agent Watch.lnk'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\AgentWatch'
$support = Join-Path $env:APPDATA 'AgentWatch'

function Use-Feed($name) {
    New-Item -ItemType Directory -Force $feed | Out-Null
    Get-ChildItem $feed | Remove-Item -Force
    Copy-Item (Join-Path $In "feeds\$name\*") $feed
}
# The app's processes, wherever Velopack started them from.
function Get-App { Get-Process AgentWatch -ErrorAction SilentlyContinue }
function Stop-App {
    Get-App | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 1
}
function Get-InstalledVersion {
    $manifest = Join-Path $current 'sq.version'
    if (Test-Path $manifest) { ([xml](Get-Content -Raw $manifest)).package.metadata.version } else { $null }
}
# The tab open in the app's window, by the name a screen reader hears; nothing without the window.
function Get-Tab([IntPtr]$window) {
    if ($window -eq [IntPtr]::Zero) { return $null }
    foreach ($tab in [System.Windows.Automation.AutomationElement]::FromHandle($window).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::TabItem)))) {
        if ($tab.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Current.IsSelected) { return $tab.Current.Name }
    }
}
# The window of `$id` with this tab open. A version before the tabs had a window for each.
function Get-AppWindow($id, $tab) {
    $window = [UpdateCheck]::Titled($id, 'Agent Watch')
    if ((Get-Tab $window) -eq $tab) { return $window }
    [UpdateCheck]::Titled($id, $(if ($tab -eq 'Settings') { 'Agent Watch Settings' } else { $tab }))
}
# The installed copy with its settings open.
function Start-Settings {
    $script:app = Start-Process (Join-Path $current 'AgentWatch.exe') -ArgumentList '--settings' -PassThru
    $script:settings = [IntPtr]::Zero
    for ($try = 0; $try -lt 40 -and $script:settings -eq [IntPtr]::Zero; $try++) {
        Start-Sleep -Milliseconds 500
        $script:settings = Get-AppWindow $script:app.Id 'Settings'
    }
}
function Find-Element($name, $type) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $mine = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $script:app.Id)
    foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $mine)) {
        foreach ($element in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                (New-Object System.Windows.Automation.PropertyCondition(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty, $type)))) {
            if ($element.Current.Name -eq $name) { return $element }
        }
    }
    $null
}
function Press($name) {
    $element = $null
    for ($try = 0; $try -lt 20 -and -not $element; $try++) {
        $element = Find-Element $name ([System.Windows.Automation.ControlType]::Button)
        if (-not $element) { Start-Sleep -Milliseconds 250 }
    }
    if ($element) {
        $element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    Start-Sleep -Milliseconds 500
}
# Every text of the update window, joined, once it shows one with `$wanted` in it.
function Read-Update($wanted, $seconds = 20) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $window = [UpdateCheck]::Titled($script:app.Id, 'Software Update')
        if ($window -ne [IntPtr]::Zero) {
            $texts = [System.Windows.Automation.AutomationElement]::FromHandle($window).FindAll(
                [System.Windows.Automation.TreeScope]::Descendants,
                (New-Object System.Windows.Automation.PropertyCondition(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    [System.Windows.Automation.ControlType]::Text))) | ForEach-Object { $_.Current.Name }
            $joined = $texts -join ' | '
            if ($joined -like "*$wanted*") { return $joined }
        }
        Start-Sleep -Milliseconds 500
    } while ($clock.Elapsed.TotalSeconds -lt $seconds)
    $joined
}
# The wheel turned over the page until the element is in view: UI Automation sees only what is
# in the window, and the Updates group is the last of General.
function Show-Element($name, $type) {
    for ($turn = 0; $turn -lt 6; $turn++) {
        $element = Find-Element $name $type
        if ($element) { return $element }
        $page = [System.Windows.Automation.AutomationElement]::FromHandle($script:settings).Current.BoundingRectangle
        [UpdateCheck]::SetCursorPos([int]($page.X + 330), [int]($page.Y + $page.Height / 2)) | Out-Null
        Start-Sleep -Milliseconds 200
        $delta = [BitConverter]::ToUInt32([BitConverter]::GetBytes([int](-120 * 5)), 0)
        [UpdateCheck]::mouse_event(0x800, 0, 0, $delta, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800
    }
    Find-Element $name $type
}
# Whether the app checks by itself 5 s after it starts, written into its settings file before it
# starts: the checks pressed below must not meet one of its own.
function Set-AutomaticCheck($on) {
    New-Item -ItemType Directory -Force $support | Out-Null
    $value = if ($on) { 'true' } else { 'false' }
    [IO.File]::WriteAllText((Join-Path $support 'settings.json'), "{`"checkForUpdatesOnLaunch`": $value}",
        (New-Object System.Text.UTF8Encoding $false))
}
function Get-Text($start) {
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($script:settings)
    foreach ($element in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::Text)))) {
        if ($element.Current.Name.StartsWith($start)) { return $element.Current.Name }
    }
    $null
}

# Installing, as a double click on the installer does, without its window.
$setup = Get-ChildItem $In -Filter "AgentWatch-$OldVersion-windows-x64-Setup.exe" | Select-Object -First 1
$installer = Start-Process $setup.FullName -ArgumentList '--silent' -PassThru -Wait
Test-That "the installer of $OldVersion ends well: $($installer.ExitCode)" ($installer.ExitCode -eq 0)
Test-That "it installs for this account alone, into $root" (
    (Test-Path (Join-Path $current 'AgentWatch.exe')) -and (Test-Path (Join-Path $root 'Update.exe')))
Test-That 'the agents'' sender and Git protection''s executor are installed beside it' (
    (Test-Path (Join-Path $current 'agent-watch-send.exe')) -and (Test-Path (Join-Path $current 'agent-watch-git.exe')))
Test-That "the installed version is $OldVersion`: $(Get-InstalledVersion)" ((Get-InstalledVersion) -eq $OldVersion)
Test-That 'the Start menu has Agent Watch, the desktop does not' ((Test-Path $startMenu) -and -not (Test-Path $desktop))
$linkCommand = 'HKCU:\Software\Classes\agentwatch\shell\open\command'
function Get-LinkCommand { (Get-ItemProperty $linkCommand -ErrorAction SilentlyContinue).'(default)' }
Test-That "agentwatch:// links open the installed program: $(Get-LinkCommand)" (
    (Get-LinkCommand) -eq "`"$(Join-Path $current 'AgentWatch.exe')`" `"%1`"")
$entry = Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue
Test-That "Installed apps lists it: $($entry.DisplayName) $($entry.DisplayVersion)" (
    $entry -and $entry.DisplayVersion -eq $OldVersion)
Stop-App

# A link starts the app at its page; a second link reaches the copy that runs.
function Wait-AppWindow($tab) {
    for ($try = 0; $try -lt 40; $try++) {
        foreach ($one in Get-App) {
            if ((Get-AppWindow $one.Id $tab) -ne [IntPtr]::Zero) { return $one.Id }
        }
        Start-Sleep -Milliseconds 500
    }
    0
}
Start-Process 'agentwatch://projects'
$linked = Wait-AppWindow 'Projects & Recent'
Test-That 'a link starts the app with its page open' ($linked -ne 0)
Start-Process 'agentwatch://settings'
$again = Wait-AppWindow 'Settings'
Start-Sleep -Seconds 1
Test-That 'a second link opens its page in the copy that runs' ($again -ne 0 -and $again -eq $linked -and @(Get-App).Count -eq 1)
Stop-App

# A feed signed with another key: refused, and said so.
Use-Feed 'other-key'
Set-AutomaticCheck $false
Start-Settings
Test-That 'the installed copy opens its settings' ($settings -ne [IntPtr]::Zero)
$checkNow = Show-Element 'Check Now' ([System.Windows.Automation.ControlType]::Button)
Test-That "General shows the version and an open Check Now: $(Get-Text $OldVersion)" (
    (Get-Text $OldVersion) -eq $OldVersion -and $checkNow -and $checkNow.Current.IsEnabled)
Press 'Check Now'
$said = Read-Update 'not signed'
Test-That "a feed signed with another key is refused: $said" ($said -like '*not signed by Agent Watch*')
Press 'OK'

# No feed: the general sentence.
Use-Feed 'empty'
Press 'Check Now'
$said = Read-Update 'error occurred'
Test-That "no feed is an error that says try later: $said" ($said -like '*retrieving update information*')
Press 'OK'

# The package changed after the feed was signed: offered, then refused by its SHA-256.
Use-Feed 'tampered'
Press 'Check Now'
$said = Read-Update 'new version'
Test-That "the feed of $NewVersion offers it: $said" ($said -like "*Agent Watch $NewVersion is now available*you have $OldVersion*")
Press 'Install Update'
$said = Read-Update 'error occurred' 60
Test-That "a changed package is not installed: $said" ($said -like '*downloading or installing the update*')
Press 'OK'
Test-That "the version is still $OldVersion" ((Get-InstalledVersion) -eq $OldVersion)

# The release as published, found by the app's own check 5 s after it starts: offered with its
# changes, installed, started again.
Stop-App
Use-Feed 'good'
Set-AutomaticCheck $true
Start-Settings
$said = Read-Update 'new version' 30
Test-That "the app's own check offers $NewVersion with what changed: $said" (
    $said -like "*Agent Watch $NewVersion is now available*" -and $said -match "$NewVersion . \d{4}-" -and
    $said -notmatch "$OldVersion . \d{4}-")
Test-That 'its lines have no marks of Markdown' (
    -not $said.Contains('**') -and -not $said.Contains('](') -and -not $said.Contains([string][char]96))
$window = [UpdateCheck]::Titled($app.Id, 'Software Update')
if ($window -ne [IntPtr]::Zero) { [UpdateCheck]::Shot($window, (Join-Path $Out 'update-offered.png')) }
$before = $app.Id
Press 'Install Update'
$clock = [Diagnostics.Stopwatch]::StartNew()
while ((Get-Process -Id $before -ErrorAction SilentlyContinue) -and $clock.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 500 }
Test-That "the app quits for the update after $([int]$clock.Elapsed.TotalSeconds) s" (-not (Get-Process -Id $before -ErrorAction SilentlyContinue))
$clock.Restart()
while (-not (Get-App) -and $clock.Elapsed.TotalSeconds -lt 90) { Start-Sleep -Milliseconds 500 }
Test-That "the new version starts by itself, $([int]$clock.Elapsed.TotalSeconds) s later" ([bool](Get-App))
Test-That "the installed version is $NewVersion`: $(Get-InstalledVersion)" ((Get-InstalledVersion) -eq $NewVersion)
$entry = Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue
Test-That "Installed apps says $($entry.DisplayVersion)" ($entry.DisplayVersion -eq $NewVersion)
Test-That 'the sender and the executor are the new version''s, at the same place' (
    (Test-Path (Join-Path $current 'agent-watch-send.exe')) -and (Test-Path (Join-Path $current 'agent-watch-git.exe')))
Stop-App

# Nothing newer: said when asked.
Set-AutomaticCheck $false
Start-Settings
Show-Element 'Check Now' ([System.Windows.Automation.ControlType]::Button) | Out-Null
Test-That "General shows the new version: $(Get-Text $NewVersion)" ((Get-Text $NewVersion) -eq $NewVersion)
Press 'Check Now'
$said = Read-Update 'up-to-date'
Test-That "with nothing newer the check says so: $said" ($said -like "*up-to-date*Agent Watch $NewVersion is currently the newest version available*")
Press 'OK'
Stop-App

# Hooks for the uninstall to take out, written as a person writes them: Claude's through the
# Tooling page's guide, and Git protection's in both profiles through its page, both naming the
# programs in `current`. Nothing here is the person's: the sandbox's account has no agents.
# Claude's: Agent Watch's hooks in their own file, Git protection's in settings.json.
$claudeHooks = Join-Path $env:USERPROFILE '.claude\skills\agent-watch\hooks\hooks.json'
$claudeFile = Join-Path $env:USERPROFILE '.claude\settings.json'
$codexHooks = Join-Path $env:USERPROFILE '.codex\hooks.json'
$codexRule = Join-Path $env:USERPROFILE '.codex\rules\agent-watch-git.rules'
function Read-Profile($path) { if (Test-Path $path) { Get-Content -Raw $path } else { '' } }
function Open-Page($name) {
    $entry = $null
    for ($try = 0; $try -lt 20 -and -not $entry; $try++) {
        $entry = Find-Element $name ([System.Windows.Automation.ControlType]::ListItem)
        if (-not $entry) { Start-Sleep -Milliseconds 250 }
    }
    if ($entry) { $entry.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select() }
    Start-Sleep -Seconds 1
}
Start-Settings
Open-Page 'Tooling'
Press 'Set Up Claude Code'
Press 'Install Connection'
Open-Page 'Git Protection'
$install = [string]::Concat('Install', [char]0x2026)
Press $install
Press $install
Stop-App
$hooksBefore = Read-Profile $claudeHooks
$claudeBefore = Read-Profile $claudeFile
$codexBefore = Read-Profile $codexHooks
Test-That 'before the uninstall the guide wrote Claude''s hooks naming the sender in current' (
    $hooksBefore.Contains('agent-watch-send.exe') -and $hooksBefore.Contains('\\current\\'))
Test-That 'and Git Protection the executor into Claude''s settings.json and Codex''s hooks, with Codex''s rule' (
    $claudeBefore.Contains('agent-watch-git.exe') -and $codexBefore.Contains('agent-watch-git.exe') -and
    (Test-Path $codexRule))

# Uninstalling, as Installed apps does: the program goes, the person's settings stay.
# A person's own additions, which only the uninstaller's removal goes past, and the start at login,
# whose switch is in the icon's menu, where no script presses.
[IO.File]::WriteAllText($claudeFile, $claudeBefore.Replace('"onFailure"', '"statusMessage" : "mine", "onFailure"'))
Test-That 'Claude''s Git hook now holds a key of the person''s own' ((Read-Profile $claudeFile).Contains('"mine"'))
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
Set-ItemProperty $runKey 'Agent Watch' ('"' + (Join-Path $current 'AgentWatch.exe') + '"')
Test-That 'the support folder holds the event log before the uninstall' (Test-Path (Join-Path $support 'event-debug.log'))
$uninstaller = Start-Process (Join-Path $root 'Update.exe') -ArgumentList '--uninstall', '--silent' -PassThru -Wait
Test-That "the uninstall ends well: $($uninstaller.ExitCode)" ($uninstaller.ExitCode -eq 0)
Start-Sleep -Seconds 2
$hooksAfter = Read-Profile $claudeHooks
$claudeAfter = Read-Profile $claudeFile
$codexAfter = Read-Profile $codexHooks
Test-That 'the uninstall takes Agent Watch''s hooks out of Claude''s profile' (
    -not $hooksAfter.Contains('agent-watch-send.exe'))
Test-That 'and Git protection''s hook out of Claude''s settings.json' (
    $claudeAfter -ne '' -and -not $claudeAfter.Contains('agent-watch-git.exe'))
Test-That 'and Git protection''s hook and rule out of Codex''s profile' (
    -not $codexAfter.Contains('agent-watch-git.exe') -and -not (Test-Path $codexRule))
Test-That 'nothing starts the program at login any more' (
    -not (Get-ItemProperty $runKey 'Agent Watch' -ErrorAction SilentlyContinue))
Test-That 'agentwatch:// links have no program any more' (-not (Test-Path 'HKCU:\Software\Classes\agentwatch'))
Test-That 'the program is gone' (-not (Test-Path (Join-Path $current 'AgentWatch.exe')))
Test-That 'the Start menu entry is gone' (-not (Test-Path $startMenu))
Test-That 'Installed apps no longer lists it' (-not (Test-Path $uninstallKey))
Test-That 'the settings folder stays' (Test-Path (Join-Path $support 'event-debug.log'))

"$failed failed"
exit $failed
