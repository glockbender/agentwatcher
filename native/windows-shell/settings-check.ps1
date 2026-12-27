# Checks the settings window end to end, by hand: a debug shell started with `--settings` opens
# it in a scratch support folder, the script presses each control of the General and Rows pages through
# UI Automation, or with a real click where Slint takes no program's choice (the lists), and
# asks the settings file what was written and the widget whether it followed. It saves a picture
# of the settings window's own window, never of the screen.
#
# Build both first, as for check.ps1:
#   rustup run 1.98.1 cargo build --manifest-path native/windows-shell/Cargo.toml
#   rustup run 1.98.1 cargo build --locked --manifest-path native/sender/Cargo.toml
# Then, from the repository:
#   powershell -ExecutionPolicy Bypass -File native/windows-shell/settings-check.ps1
# The pointer moves for the lists and the widget's edge: leave the mouse alone for the minute the
# check takes. Exit code 0 when every check passed.
param(
    [string]$Picture = (Join-Path $env:TEMP 'agent-watch-settings.png'),
    [string]$WidgetPicture = (Join-Path $env:TEMP 'agent-watch-settings-widget.png'),
    [string]$RowsPicture = (Join-Path $env:TEMP 'agent-watch-settings-rows.png'),
    [string]$OrderPicture = (Join-Path $env:TEMP 'agent-watch-settings-order.png'),
    [string]$BeaconPagePicture = (Join-Path $env:TEMP 'agent-watch-settings-beacon.png'),
    [string]$Sender = (Join-Path $PSScriptRoot '..\sender\target\debug\agent-watch-send.exe'),
    [string]$App = (Join-Path $PSScriptRoot 'target\debug\agent-watch-windows-shell.exe')
)
$ErrorActionPreference = 'Stop'
# Inside the sandbox the program comes without its sources and without this file: sandbox-check.ps1
# compared them.
$freshness = Join-Path $PSScriptRoot 'freshness.ps1'
if (Test-Path $freshness) {
    . $freshness
    if ($newer = Get-NewerSource $App) {
        "the app is older than its sources ($newer): build it first"
        exit 2
    }
}
$support = Join-Path $env:TEMP ("agent-watch-settings-" + [guid]::NewGuid().ToString('N'))
$appFolder = Join-Path $support 'AgentWatch'
New-Item -ItemType Directory -Force $appFolder | Out-Null
$file = Join-Path $appFolder 'settings.json'

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -ReferencedAssemblies System.Drawing @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class SettingsCheck {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; public POINT(int x, int y) { X = x; Y = y; } }
  [StructLayout(LayoutKind.Sequential)] struct MONITORINFO { public int Size; public RECT Monitor, Work; public uint Flags; }
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint flags);
  [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  public static bool PointerIs(int x, int y) { POINT p; return GetCursorPos(out p) && p.X == x && p.Y == y; }
  // Where the pointer is, the top window under it, whether the left button is down and which
  // window is in front: what a case of a real pointer needs said when it fails.
  public static string Pointer() {
    POINT p; GetCursorPos(out p);
    return p.X + "," + p.Y + " over " + GetAncestor(WindowFromPoint(p), 2) + " button " +
      ((GetAsyncKeyState(1) & 0x8000) != 0) + " front " + GetForegroundWindow();
  }
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  // Holds the keys down in order and lets them go in reverse: virtual keys, so the combination
  // is the same whatever layout the machine types in.
  public static void Keys(byte[] keys) {
    foreach (byte key in keys) { keybd_event(key, 0, 0, UIntPtr.Zero); }
    for (int i = keys.Length - 1; i >= 0; i--) { keybd_event(keys[i], 0, 2, UIntPtr.Zero); }
  }
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] static extern IntPtr MonitorFromPoint(POINT p, uint flags);
  [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr m, ref MONITORINFO info);
  [StructLayout(LayoutKind.Sequential)] struct CURSORINFO { public int Size, Flags; public IntPtr Cursor; public POINT At; }
  [DllImport("user32.dll")] static extern bool GetCursorInfo(ref CURSORINFO info);
  [DllImport("user32.dll")] static extern IntPtr LoadCursor(IntPtr instance, IntPtr id);
  public static bool CursorIs(int id) {
    var info = new CURSORINFO(); info.Size = Marshal.SizeOf(typeof(CURSORINFO));
    return GetCursorInfo(ref info) && info.Cursor == LoadCursor(IntPtr.Zero, (IntPtr)id);
  }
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
  public static RECT PrimaryBounds() {
    var info = new MONITORINFO(); info.Size = Marshal.SizeOf(typeof(MONITORINFO));
    GetMonitorInfo(MonitorFromPoint(new POINT(0, 0), 1), ref info);
    return info.Monitor;
  }
  public static RECT PrimaryWork() {
    var info = new MONITORINFO(); info.Size = Marshal.SizeOf(typeof(MONITORINFO));
    GetMonitorInfo(MonitorFromPoint(new POINT(0, 0), 1), ref info);
    return info.Work;
  }
  // A file dialog answered as a hand would: its parts are windows of their own, found by the
  // control's id among all the dialog's windows, its name field written and its button pressed.
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, System.Text.StringBuilder l);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  static IntPtr Part(IntPtr dialog, int id, string type) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(dialog, (h, l) => {
      var s = new System.Text.StringBuilder(64); GetClassName(h, s, 64);
      if (GetDlgCtrlID(h) == id && (type == null || s.ToString() == type)) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // The edit box of the name field: under the list of names (id 1148) in the Open dialog, the
  // Save dialog's own (id 1001), or the folder browser's Folder field (id 14148).
  static IntPtr NameBox(IntPtr dialog) {
    foreach (int id in new[] { 1148, 1001, 14148 }) {
      IntPtr field = Part(dialog, id, null);
      if (field == IntPtr.Zero) continue;
      var s = new System.Text.StringBuilder(64); GetClassName(field, s, 64);
      if (s.ToString() == "Edit") return field;
      IntPtr box = IntPtr.Zero;
      EnumChildWindows(field, (h, l) => {
        var c = new System.Text.StringBuilder(64); GetClassName(h, c, 64);
        if (c.ToString() == "Edit") { box = h; return false; }
        return true;
      }, IntPtr.Zero);
      if (box != IntPtr.Zero) return box;
    }
    return IntPtr.Zero;
  }
  public static string DialogName(IntPtr dialog) {
    IntPtr box = NameBox(dialog);
    if (box == IntPtr.Zero) return null;
    var s = new System.Text.StringBuilder(1024); SendMessage(box, 0x000D, (IntPtr)1024, s);
    return s.ToString();
  }
  public static bool AnswerDialog(IntPtr dialog, string path) {
    IntPtr box = NameBox(dialog);
    if (box == IntPtr.Zero) return false;
    SendMessage(box, 0x000C, IntPtr.Zero, path);
    return PostMessage(dialog, 0x0111, (IntPtr)1, IntPtr.Zero);
  }
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int show);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern uint GetLongPathName(string s, System.Text.StringBuilder l, uint n);
  // The long form of a path: TEMP in Windows Sandbox is `WDAGUT~1`, while the folder browser and
  // Git answer with the long name.
  public static string LongPath(string path) {
    var s = new System.Text.StringBuilder(1024);
    return GetLongPathName(path, s, 1024) > 0 ? s.ToString() : path;
  }
  public static bool CancelDialog(IntPtr dialog) { return PostMessage(dialog, 0x0111, (IntPtr)2, IntPtr.Zero); }

  // Windows' Color dialog answered as a hand would: red, green and blue typed into its mixer's
  // fields (ids 706, 707, 708), which the dialog reads as they change, and OK pressed.
  [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr d, int id);
  public static bool AnswerColour(IntPtr dialog, int red, int green, int blue) {
    int[] values = { red, green, blue };
    for (int i = 0; i < 3; i++) {
      IntPtr field = GetDlgItem(dialog, 706 + i);
      if (field == IntPtr.Zero) return false;
      SendMessage(field, 0x000C, IntPtr.Zero, values[i].ToString());
    }
    return PostMessage(dialog, 0x0111, (IntPtr)1, IntPtr.Zero);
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
# What the helpers had to wait for, said before the next case: a helper's own output would
# become part of what it returns.
$script:notes = @()
function Test-That($name, $passed) {
    $script:notes; $script:notes = @()
    if ($passed) { "PASS $name" } else { "FAIL $name"; $script:failed++ }
}
# The settings file's values, or nothing when it does not read: a case fails rather than ends
# the run.
function Read-Settings {
    try { Get-Content -Raw $file | ConvertFrom-Json } catch { $null }
}
# The element of the app's windows with this name and control type: the settings window's, or a
# list's open popup, which is a window of its own.
function Find-Element($name, $type) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $mine = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $process.Id)
    foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $mine)) {
        foreach ($element in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                (New-Object System.Windows.Automation.PropertyCondition(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty, $type)))) {
            if ($element.Current.Name -eq $name) { return $element }
        }
    }
    $null
}
function Get-Switch($name) {
    $element = Find-Element $name ([System.Windows.Automation.ControlType]::Button)
    $element.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -eq 'On'
}
function Switch-Over($name) {
    $element = Find-Element $name ([System.Windows.Automation.ControlType]::Button)
    $element.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    Start-Sleep -Milliseconds 600
}
function Press($name) {
    # A window drawn anew during the walk through its elements hides one that is there: a button
    # not found is looked for again before it counts as missing.
    for ($look = 1; $look -le 4; $look++) {
        $element = Find-Element $name ([System.Windows.Automation.ControlType]::Button)
        if ($element) { break }
        Start-Sleep -Milliseconds 400
    }
    # A button out of view or not drawn fails the case that wanted it, not the run.
    if ($null -eq $element) { $script:notes += "no button '$name' in view"; return }
    $element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    Start-Sleep -Milliseconds 800
}
function Get-Choice($list) {
    $element = Find-Element $list ([System.Windows.Automation.ControlType]::ComboBox)
    $element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
}
function Get-Text($start) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($settings)
    foreach ($element in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::Text)))) {
        # An element the window drew anew during the walk answers with no name: it is passed over.
        $name = try { $element.Current.Name } catch { $null }
        if ($name -and $name.StartsWith($start)) { return $name }
    }
    $null
}
# A text that comes after a program answered: looked for until it is there, ten seconds at most.
function Wait-Text($start) {
    for ($i = 0; $i -lt 40; $i++) {
        $found = Get-Text $start
        if ($found) { return $found }
        Start-Sleep -Milliseconds 250
    }
    $null
}
# The page the right side shows, by its name in the row across the top: the uppermost text of the
# window. The settings alone have a page; on the other tab the row says that tab's name.
function Get-Title {
    $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        (New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Text))) |
        Sort-Object { $_.Current.BoundingRectangle.Y } | Select-Object -First 1 | ForEach-Object { $_.Current.Name }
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
function Open-Tab($name) {
    (Find-Element $name ([System.Windows.Automation.ControlType]::TabItem)).GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
    Start-Sleep -Milliseconds 800
}
# The sidebar entry a screen reader hears as selected.
function Get-Marked {
    foreach ($entry in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::ListItem)))) {
        $pattern = $null
        if ($entry.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern) -and
            $pattern.Current.IsSelected) { return $entry.Current.Name }
    }
    $null
}
# A sidebar entry chosen as a screen reader chooses it: a selectable entry offers Select, not
# Invoke.
function Open-Page($name) {
    # Waited for a few seconds: once an Explorer window had come and gone, the window's tree had
    # no sidebar for a moment.
    $entry = $null
    for ($try = 0; $try -lt 20 -and -not $entry; $try++) {
        $entry = Find-Element $name ([System.Windows.Automation.ControlType]::ListItem)
        if (-not $entry) { Start-Sleep -Milliseconds 250 }
    }
    $entry.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
    Start-Sleep -Milliseconds 800
}
# The Rows page's switches, top to bottom: the ones UI Automation finds are the ones in view.
function Get-Parts {
    @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        (New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::CheckBox))) |
        Sort-Object { $_.Current.BoundingRectangle.Y })
}
function Get-Part($name) { Get-Parts | Where-Object { $_.Current.Name -eq $name } | Select-Object -First 1 }
function Test-Part($name) {
    (Get-Part $name).GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -eq 'On'
}
function Switch-Part($name) {
    (Get-Part $name).GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
    Start-Sleep -Milliseconds 600
}
# A real turn of the wheel over the page: Slint 1.19.1's scroll view offers UI Automation no
# scrolling, and an element out of view is not in its tree.
function Send-Wheel($x, $y, $notches) {
    # The wheel goes to the window under the pointer: the settings window first, in case a
    # dialog or Explorer window of an earlier case is still over it.
    [SettingsCheck]::SetForegroundWindow($settings) | Out-Null
    Set-Pointer ($x) ($y)
    Start-Sleep -Milliseconds 200
    $delta = [BitConverter]::ToUInt32([BitConverter]::GetBytes([int](120 * $notches)), 0)
    [SettingsCheck]::mouse_event(0x800, 0, 0, $delta, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 800
}
# Puts the real pointer at x, y. In some runs Windows Sandbox gives the session no input desktop
# (Measured on Windows 10.0.22621): the pointer reads 0,0, no window is in front, and a press
# reaches nothing. Why is not known. A case of a real pointer waits up to 30 s for it, and says
# how long it waited or that it gave up.
function Set-Pointer($x, $y) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        [SettingsCheck]::SetCursorPos($x, $y) | Out-Null
        if ([SettingsCheck]::PointerIs($x, $y)) { break }
        # A sandbox that loses its input does not get it back: four such runs never did. Exit 99
        # tells sandbox-check.ps1 to repeat the run instead of failing every case after this.
        if ($clock.Elapsed.TotalSeconds -gt 5) {
            "INPUT LOST: the pointer stays away from $x,$y for 5 s: $([SettingsCheck]::Pointer())"
            exit 99
        }
        Start-Sleep -Milliseconds 250
    }
    if ($clock.Elapsed.TotalSeconds -gt 0.5) {
        $script:notes += "the pointer came back after $([int]$clock.Elapsed.TotalSeconds) s"
    }
}
# A real drag of a part's line by its note, where no control is, a number of lines down (or up,
# below zero), in small steps, as a hand moves.
function Move-Part($name, $lines) {
    $box = (Get-Part $name).Current.BoundingRectangle
    Move-Line $name ([int]($box.X + $box.Width + 30)) $lines { (Get-Part $name).Current.BoundingRectangle }
}
# A real drag of a line of a list by the point x of its middle, `lines` lines down (up, below
# zero); `$where` reads the line's box again, to say how far it lifted.
function Move-Line($name, $x, $lines, $where) {
    $box = & $where
    $y = [int]($box.Y + $box.Height / 2)
    Set-Pointer ($x) ($y)
    Start-Sleep -Milliseconds 200
    $before = [SettingsCheck]::Pointer()
    [SettingsCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 150
    for ($step = 1; $step -le 15; $step++) {
        [SettingsCheck]::SetCursorPos($x, [int]($y + 30 * $lines * $step / 15)) | Out-Null
        Start-Sleep -Milliseconds 40
    }
    Start-Sleep -Milliseconds 300
    [SettingsCheck]::Shot($settings, ($RowsPicture -replace '\.png$', "-drag-$name.png"))
    "drag of $name from $x,$y by $lines lines; box $box, lifted to $((& $where).Y); settings window $settings; pointer before the press $before, before the release $([SettingsCheck]::Pointer())"
    [SettingsCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 900
}
# Turns the wheel over the page until the element is in view and in the tree, which lags.
function Show-Element($name, $type, $notches) {
    $page = [System.Windows.Automation.AutomationElement]::FromHandle($settings).Current.BoundingRectangle
    for ($turn = 0; $turn -lt 4; $turn++) {
        Send-Wheel ([int]($page.X + 330)) ([int]($page.Y + $page.Height / 2)) $notches
        for ($wait = 0; $wait -lt 10; $wait++) {
            $element = Find-Element $name $type
            if ($element) { return $element }
            Start-Sleep -Milliseconds 300
        }
    }
    $null
}

# A real click: Slint 1.19.1's lists take no choice from UI Automation, neither Select on an
# entry nor SetValue on the list.
function Send-Click($x, $y) {
    Set-Pointer ($x) ($y)
    Start-Sleep -Milliseconds 300
    [SettingsCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
    [SettingsCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 800
}
function Choose($list, $item, $open = 600) {
    $element = Find-Element $list ([System.Windows.Automation.ControlType]::ComboBox)
    if ($null -eq $element) { return }
    # The list's popup takes a real click: the settings window in front first, as for the wheel.
    [SettingsCheck]::SetForegroundWindow($settings) | Out-Null
    $element.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern).Expand()
    Start-Sleep -Milliseconds $open
    $entry = Find-Element $item ([System.Windows.Automation.ControlType]::ListItem)
    if ($null -eq $entry) { $script:notes += "no entry '$item' in the list '$list'"; return }
    $box = $entry.Current.BoundingRectangle
    Send-Click ([int]($box.X + $box.Width / 2)) ([int]($box.Y + $box.Height / 2))
}
function Send-Hook($event, $json, $source = 'claude') {
    $hook = Join-Path $support 'hook.json'
    [IO.File]::WriteAllText($hook, $json, (New-Object System.Text.UTF8Encoding $false))
    cmd /d /c "set AGENT_WATCH_SUPPORT_DIR=$support&& set AGENT_WATCH_HOME_DIR=$support&& set CODEX_HOME=$support\.codex&& `"$Sender`" --source $source --event $event < `"$hook`""
    Remove-Item $hook
}
function Get-Widget { [SettingsCheck]::Titled($process.Id, 'Agent Watch widget') }

# A file a person left: the widget 400 by 200 on the main screen, its height no longer following
# the sessions.
$work = [SettingsCheck]::PrimaryWork()
$startX = $work.R - 700; $startY = $work.T + 60
[IO.File]::WriteAllText($file, "{`"widgetOriginX`": $startX, `"widgetOriginY`": $startY, `"widgetWidth`": 400, `"widgetHeight`": 200, `"widgetSizeFollowsSessions`": false, `"sessionOrder`": `"attention`", `"rowLayout.parts`": `"lamp,name,timer,gap`"}", (New-Object System.Text.UTF8Encoding $false))

$start = New-Object System.Diagnostics.ProcessStartInfo $App
$start.UseShellExecute = $false
$start.Arguments = '--settings'
$start.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
$start.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
# In Windows Sandbox, the host's Git that sandbox-check.ps1 maps read-only, for the Working Copies
# page; on a machine, its own.
$sandboxGit = 'C:\aw\git\cmd'
if (Test-Path (Join-Path $sandboxGit 'git.exe')) {
    $env:PATH = "$sandboxGit;$env:PATH"
    $start.EnvironmentVariables['PATH'] = $env:PATH
}
# A stand-in for Codex, first on the search path: the Tooling and Git Protection pages ask it to
# trust the hooks. sandbox-check.ps1 puts its script beside this one.
$standIn = Join-Path $PSScriptRoot 'codex-app-server.ps1'
if (-not (Test-Path $standIn)) {
    $standIn = Join-Path (Split-Path $PSScriptRoot -Parent) 'windows-app\tests\programs\codex-app-server.ps1'
}
$standInFolder = Join-Path $support 'codex-stand-in'
New-Item -ItemType Directory -Force $standInFolder | Out-Null
[IO.File]::WriteAllText((Join-Path $standInFolder 'codex.cmd'),
    "@powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$standIn`"`r`n")
$start.EnvironmentVariables['PATH'] = "$standInFolder;$env:PATH"
# Where the agents' desktop apps unpack their programs: a folder of the check's own.
$localProfile = Join-Path $support 'local'
$start.EnvironmentVariables['LOCALAPPDATA'] = $localProfile
# A debug build writes its start at login here, where Windows starts nothing from.
$loginKey = 'HKCU:\Software\AgentWatch\Debug'
function Clear-Login { 'Run', 'StartupApproved' | ForEach-Object { Remove-ItemProperty "$loginKey\$_" 'Agent Watch' -ErrorAction SilentlyContinue } }
Clear-Login
$process = [System.Diagnostics.Process]::Start($start)
try {
    Start-Sleep -Milliseconds 2500
    $settings = [SettingsCheck]::Titled($process.Id, 'Agent Watch')
    Test-That 'a debug copy started with --settings opens the window on the settings' ((Get-Tab $settings) -eq 'Settings')
    if ($settings -eq [IntPtr]::Zero) { exit 1 }
    $style = [SettingsCheck]::GetWindowLong($settings, -20)
    Test-That 'the window is an ordinary one, on the taskbar: WS_EX_APPWINDOW and not WS_EX_TOOLWINDOW or WS_EX_NOACTIVATE' (
        ($style -band 0x40000) -and -not ($style -band 0x80) -and -not ($style -band 0x08000000))

    $root = [System.Windows.Automation.AutomationElement]::FromHandle($settings)
    $entries = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        (New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::ListItem))))
    $titles = ($entries | ForEach-Object { $_.Current.Name }) -join ','
    $enabled = ($entries | Where-Object { $_.Current.IsEnabled } | ForEach-Object { $_.Current.Name }) -join ','
    Test-That "the sidebar lists the core's pages in order, the drawn ones open: $titles; open: $enabled" (
        $titles -eq 'General,Tooling,Git Protection,Working Copies,Appearance,Tray Icon,Waiting Beacon,Widget,Resources,Diagnostics' -and
        $enabled -eq 'General,Tooling,Git Protection,Working Copies,Appearance,Tray Icon,Waiting Beacon,Widget,Resources,Diagnostics')
    $back = Find-Element 'Back' ([System.Windows.Automation.ControlType]::Button)
    $forward = Find-Element 'Forward' ([System.Windows.Automation.ControlType]::Button)
    Test-That 'back and forward have nowhere to go' (-not $back.Current.IsEnabled -and -not $forward.Current.IsEnabled)

    # The page is taller than the window: UI Automation sees only what is in view, so the top
    # is read, pictured, and the page wheeled down to the lists, which are pictured too.
    $top = (Get-Switch 'Show widget') -and -not (Get-Switch 'Lock position') -and -not (Get-Switch 'Lock size')
    [SettingsCheck]::Shot($settings, $Picture)
    "picture of the settings window: $Picture"
    # Starting at login, first on the page. A debug build writes it under a key Windows starts
    # nothing from, and the registry is the only place that holds it.
    function Get-LoginValue { (Get-ItemProperty "$loginKey\Run" -ErrorAction SilentlyContinue).'Agent Watch' }
    $login = (Find-Element 'Start at Login' ([System.Windows.Automation.ControlType]::Button)).Current.BoundingRectangle
    $below = (Find-Element 'Show widget' ([System.Windows.Automation.ControlType]::Button)).Current.BoundingRectangle
    Test-That "Start at Login stands above the widget's switches and is off with nothing in the registry: $($login.Y) over $($below.Y)" (
        $login.Y -lt $below.Y -and -not (Get-Switch 'Start at Login') -and -not (Get-LoginValue))
    Switch-Over 'Start at Login'
    Test-That "turned on, it writes this program in quotes and nothing into the settings file: $(Get-LoginValue)" (
        (Get-LoginValue) -eq "`"$((Get-Item $App).FullName)`"" -and (Get-Switch 'Start at Login') -and
        (Get-Content -Raw $file) -notmatch 'login')
    # Task Manager's own switch-off, made while the window stands behind.
    [SettingsCheck]::ShowWindow($settings, 6) | Out-Null
    New-Item -Force "$loginKey\StartupApproved" | Out-Null
    Set-ItemProperty "$loginKey\StartupApproved" 'Agent Watch' ([byte[]](3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)) -Type Binary
    Start-Sleep -Milliseconds 500
    # Windows refuses the front to a script, so a click on the page's name brings the window there.
    [SettingsCheck]::ShowWindow($settings, 9) | Out-Null
    Start-Sleep -Milliseconds 800
    $stale = Get-Switch 'Start at Login'
    $name = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        (New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Text))) |
        Where-Object { $_.Current.Name -eq 'General' } | Select-Object -First 1
    $box = $name.Current.BoundingRectangle
    Send-Click ([int]($box.X + $box.Width / 2)) ([int]($box.Y + $box.Height / 2))
    Test-That "switched off in Task Manager, it is off once the window comes to the front: on behind $stale, in front $([SettingsCheck]::GetForegroundWindow() -eq $settings)" (
        [SettingsCheck]::GetForegroundWindow() -eq $settings -and -not (Get-Switch 'Start at Login'))
    Switch-Over 'Start at Login'
    Test-That "turned on again, it takes Task Manager's switch-off away" ((Get-Switch 'Start at Login') -and (Get-LoginValue) -and
        -not (Get-ItemProperty "$loginKey\StartupApproved" -ErrorAction SilentlyContinue).'Agent Watch')
    Switch-Over 'Start at Login'
    Test-That 'turned off, it takes the program out of the registry' (-not (Get-Switch 'Start at Login') -and -not (Get-LoginValue))
    Show-Element 'Read transcripts' ([System.Windows.Automation.ControlType]::ComboBox) -5 | Out-Null
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-lower.png'))
    Test-That "the controls stand as a fresh file says: widget on, no locks, no headless runs, $(Get-Choice 'Closed sessions'), $(Get-Choice 'Read transcripts')" (
        $top -and -not (Get-Switch 'Show headless runs') -and (Get-Choice 'Closed sessions') -eq 'Remove after 2 minutes' -and
        (Get-Choice 'Read transcripts') -eq 'At most every 5 seconds')
    # Updates, last on the page: a debug copy is no installed one, so it says so and offers no
    # check.
    $checkNow = Show-Element 'Check Now' ([System.Windows.Automation.ControlType]::Button) -5
    Test-That "Updates says a development build and its check is off: $(Get-Text 'Development build')" (
        $checkNow -and -not $checkNow.Current.IsEnabled -and (Get-Text 'Development build') -and
        -not (Get-Switch 'Check for updates automatically'))

    # The Widget page, and the history the window keeps of the pages opened.
    Open-Page 'Widget'
    Test-That "the sidebar opens the Widget page and marks it: title $(Get-Title), marked $(Get-Marked)" (
        (Get-Title) -eq 'Widget' -and (Get-Marked) -eq 'Widget')
    Test-That 'back now has General to go to, forward still nothing' (
        (Find-Element 'Back' ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled -and
        -not (Find-Element 'Forward' ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled)
    # The file names three parts and the order by state: the links say what the file says.
    $rows = Find-Element 'Rows, 3 parts' ([System.Windows.Automation.ControlType]::Button)
    $order = Find-Element 'Order, By state' ([System.Windows.Automation.ControlType]::Button)
    Test-That "the links name the file's parts and order, both pages drawn: $($null -ne $rows) $($null -ne $order)" (
        $null -ne $rows -and $null -ne $order -and $rows.Current.IsEnabled -and $order.Current.IsEnabled)
    $items = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        (New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::ListItem)))).Count
    Test-That "the sample rows are drawings with the footnote under them: $items list items, no Dismiss" (
        $items -eq 10 -and $null -eq (Find-Element 'Dismiss' ([System.Windows.Automation.ControlType]::Button)) -and
        (Get-Text 'The same session at work and finished.') -ne $null)
    [SettingsCheck]::Shot($settings, $WidgetPicture)
    "picture of the Widget page: $WidgetPicture"
    Press 'Back'
    $wentBack = (Get-Title) -eq 'General' -and (Get-Marked) -eq 'General' -and
        (Find-Element 'Forward' ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled
    Press 'Forward'
    $wentForward = (Get-Title) -eq 'Widget'
    Press 'Back'
    Test-That "back returns to General with forward to Widget, and forward goes there again: $wentBack $wentForward, now $(Get-Title)" (
        $wentBack -and $wentForward -and (Get-Title) -eq 'General')

    # A session, so the widget has a row to show, and the clock ticks the window's refresh once a
    # second through the Rows page's cases: a list open on a tick has to stay open.
    $id = '44444444-4444-4444-8444-444444444444'
    Send-Hook 'Stop' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\settings`",`"hook_event_name`":`"Stop`"}"
    Start-Sleep -Milliseconds 1500

    # The Rows page, from the Widget page's link. The file names three parts: they come first,
    # the rest after them in the core's order.
    Open-Page 'Widget'
    Press 'Rows, 3 parts'
    Test-That "the link opens the Rows page, and the sidebar still marks Widget: title $(Get-Title), marked $(Get-Marked)" (
        (Get-Title) -eq 'Rows' -and (Get-Marked) -eq 'Widget')
    $names = (Get-Parts | ForEach-Object { $_.Current.Name }) -join ','
    $on = (Get-Parts | Where-Object { Test-Part $_.Current.Name } | ForEach-Object { $_.Current.Name }) -join ','
    Test-That "the list puts the row's own parts first, switched on: $names; on: $on" (
        $names -eq 'Lamp,Name,Elapsed,Agent,Problem,Project,Branch,Model,Runs in,Thread,Counters,Context,Memory & CPU' -and
        $on -eq 'Lamp,Name,Elapsed')
    Test-That "the gap has its line and no switch, and Memory & CPU says why it draws nothing" (
        (Get-Text "Gap $([char]0x2014) parts below it sit at the right end") -ne $null -and
        (Get-Text 'off: turn on watching in Resources') -ne $null)
    # A drag down the list and one up it: a part shown moves the row with its line, a part
    # switched off moves only its line, and keeps the place when it is switched on below.
    # The first drag starts in a window behind another, as a hand often finds it: the press
    # that brings the window forward has to drag the line as well. A small window of the check's
    # own, away from the list, takes the front.
    Add-Type -AssemblyName System.Windows.Forms
    $front = New-Object System.Windows.Forms.Form
    $front.Text = 'Agent Watch check: in front'
    $front.StartPosition = 'Manual'
    $front.Size = New-Object System.Drawing.Size(240, 120)
    $work = [SettingsCheck]::PrimaryWork()
    $front.Location = New-Object System.Drawing.Point(($work.R - 260), ($work.B - 140))
    $front.Show(); $front.Activate(); [System.Windows.Forms.Application]::DoEvents()
    Start-Sleep -Milliseconds 500
    # Activate alone took the front in some runs and not in others. A likely cause is Windows'
    # foreground lock, which refuses the front to a process the last input did not go to; that is
    # not measured, and neither is whether this click mends it. A click into the window is input,
    # and the note below says when one was needed.
    if ([SettingsCheck]::GetForegroundWindow() -ne $front.Handle) {
        Send-Click ($work.R - 140) ($work.B - 70)
        [System.Windows.Forms.Application]::DoEvents()
        $script:notes += 'the check window took the front only by a click'
    }
    Test-That "another window is in front before the first drag: $([SettingsCheck]::GetForegroundWindow()) is not $settings" (
        [SettingsCheck]::GetForegroundWindow() -eq $front.Handle)
    Move-Part 'Lamp' 2
    $front.Close(); $front.Dispose()
    $names = (Get-Parts | Select-Object -First 4 | ForEach-Object { $_.Current.Name }) -join ','
    Test-That "Lamp dragged two lines down in a window behind another stands after Elapsed, in the list and in the row: $names; $((Read-Settings).'rowLayout.parts')" (
        $names -eq 'Name,Elapsed,Lamp,Agent' -and (Read-Settings).'rowLayout.parts' -eq 'name,timer,lamp,gap')
    Move-Part 'Branch' -7
    $names = (Get-Parts | Select-Object -First 4 | ForEach-Object { $_.Current.Name }) -join ','
    # A line keeps its place on the page and takes another part: its list has to follow.
    Test-That "Branch, switched off, dragged to the top takes the first line and leaves the row; the moved lines show their own choices: $names; $((Read-Settings).'rowLayout.parts'); $(Get-Choice 'Name'), $(Get-Choice 'Context')" (
        $names -eq 'Branch,Name,Elapsed,Lamp' -and (Read-Settings).'rowLayout.parts' -eq 'name,timer,lamp,gap' -and
        (Get-Choice 'Name') -eq 'Name, else project' -and (Get-Choice 'Context') -eq 'Percent' -and
        $null -eq (Find-Element 'Branch' ([System.Windows.Automation.ControlType]::ComboBox)))
    $box = (Get-Part 'Branch').Current.BoundingRectangle
    Set-Pointer ([int]($box.X + 30)) ([int]($box.Y + $box.Height / 2))
    Start-Sleep -Milliseconds 1500
    $tip = Get-Text 'Branch: '
    Test-That "the pointer resting on a part shows when it appears: $tip; pointer $([SettingsCheck]::Pointer())" ($tip -eq 'Branch: Only in a git repository.')
    Set-Pointer ([int]($box.X - 150)) ([int]($box.Y))
    Start-Sleep -Milliseconds 400
    Switch-Part 'Branch'
    Test-That "Branch switched on joins the row where the list has it, the sample shows it: $((Read-Settings).'rowLayout.parts')" (
        (Read-Settings).'rowLayout.parts' -eq 'branch,name,timer,lamp,gap' -and (Get-Text 'row-format') -ne $null)
    Choose 'Name' 'Name only'
    Test-That "Name only writes the name style: $((Read-Settings).'rowLayout.nameStyle'), shown $(Get-Choice 'Name')" (
        (Read-Settings).'rowLayout.nameStyle' -eq 'title' -and (Get-Choice 'Name') -eq 'Name only')
    $kinds = Find-Element 'All kinds' ([System.Windows.Automation.ControlType]::Button)
    $greyed = $null -ne $kinds -and -not $kinds.Current.IsEnabled
    Switch-Part 'Counters'
    [SettingsCheck]::Shot($settings, $RowsPicture)
    "picture of the Rows page: $RowsPicture"
    Press 'All kinds'
    $tool = Find-Element 'Tool calls' ([System.Windows.Automation.ControlType]::CheckBox)
    if ($tool) {
        $tool.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Start-Sleep -Milliseconds 600
    }
    $counted = (Read-Settings).'rowLayout.counterKinds'
    # A click beside the panel closes it, on the page's title, which does nothing.
    $title = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        (New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Text))) |
        Where-Object { $_.Current.Name -eq 'Rows' } | Select-Object -First 1
    $box = $title.Current.BoundingRectangle
    Send-Click ([int]($box.X + $box.Width / 2)) ([int]($box.Y + $box.Height / 2))
    Test-That "the kinds wait for Counters, and Tool calls off is written and counted in the title: greyed $greyed, $counted" (
        $greyed -and $counted -notmatch 'tool' -and $counted.Split(',').Count -eq 6 -and
        $null -ne (Find-Element '6 of 7 kinds' ([System.Windows.Automation.ControlType]::Button)))
    $shown = $null -ne (Show-Element 'When the widget is narrow, shorten' ([System.Windows.Automation.ControlType]::ComboBox) -5)
    "the wheel brought the bottom of the page into view: $shown"
    [SettingsCheck]::Shot($settings, ($RowsPicture -replace '\.png$', '-bottom.png'))
    # Open over two ticks of the clock before the click.
    Choose 'When the widget is narrow, shorten' 'Branch' 2500
    Test-That "the part that gives way is chosen among the row's, its list open over two ticks: $((Read-Settings).'rowLayout.flexible')" (
        (Read-Settings).'rowLayout.flexible' -eq 'branch')
    Switch-Over "Keep the $([char]0xD7) column on every row"
    Test-That "Keep the x column writes it: $((Read-Settings).'rowLayout.reservesDismissColumn')" (
        (Read-Settings).'rowLayout.reservesDismissColumn' -eq $true)
    Press 'Restore Defaults'
    $values = Read-Settings
    Show-Element 'Elapsed' ([System.Windows.Automation.ControlType]::CheckBox) 5 | Out-Null
    $names = (Get-Parts | Select-Object -First 3 | ForEach-Object { $_.Current.Name }) -join ','
    Test-That "Restore Defaults writes the fresh template whole and the list starts over: $($values.'rowLayout.parts'), $($values.'rowLayout.nameStyle'), kept $($values.'rowLayout.reservesDismissColumn'); $names" (
        $values.'rowLayout.parts' -eq 'timer,lamp,agent,fault,name,gap,counters,context' -and
        $values.'rowLayout.nameStyle' -eq 'fallback' -and $values.'rowLayout.reservesDismissColumn' -eq $false -and
        $values.'rowLayout.counterKinds'.Split(',').Count -eq 7 -and $names -eq 'Elapsed,Lamp,Agent')
    foreach ($part in 'Elapsed', 'Lamp', 'Agent', 'Problem', 'Counters', 'Context') { Switch-Part $part }
    $name = Get-Part 'Name'
    Test-That "the last part cannot be switched off and says why: $((Read-Settings).'rowLayout.parts'), enabled $($name.Current.IsEnabled)" (
        (Read-Settings).'rowLayout.parts' -eq 'name,gap' -and -not $name.Current.IsEnabled -and
        (Get-Text 'stays: a row has to draw something') -ne $null)

    # The Order page, from the Widget page's link. The file orders by state. On Rows the sidebar
    # already marks Widget, and selecting a marked entry opens nothing: through General.
    Open-Page 'General'
    Open-Page 'Widget'
    Press 'Order, By state'
    $orderNames = 'Arrival', 'By state', 'Recent activity', 'By blocks'
    function Get-ChosenOrder {
        foreach ($name in $orderNames) {
            $entry = Find-Element $name ([System.Windows.Automation.ControlType]::ListItem)
            if ($entry -and $entry.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Current.IsSelected) { return $name }
        }
        $null
    }
    function Choose-Order($name) {
        Open-Page $name
        Start-Sleep -Milliseconds 400
    }
    # The made-up list's rows, top first, by where their names stand.
    $demoTitles = 'Fix the flaky login test', 'Port the probe to the new API', 'Review the release notes',
        'Refactor the ingress', 'Update the dependencies', 'Tidy the changelog'
    function Get-DemoOrder {
        $found = @()
        foreach ($title in $demoTitles) {
            $element = Find-Element $title ([System.Windows.Automation.ControlType]::Text)
            if ($element) { $found += [pscustomobject]@{ title = $title; y = $element.Current.BoundingRectangle.Y } }
        }
        ($found | Sort-Object y | ForEach-Object { $_.title.Split(' ')[0] }) -join ','
    }
    Test-That "the link opens the Order page with the file's order chosen, the sidebar still marks Widget: title $(Get-Title), chosen $(Get-ChosenOrder), marked $(Get-Marked)" (
        (Get-Title) -eq 'Order' -and (Get-ChosenOrder) -eq 'By state' -and (Get-Marked) -eq 'Widget')
    Test-That 'the footnote says the list changes every 2 seconds' (
        (Get-Text 'A made-up list, one change every 2 seconds.') -ne $null)
    $first = Get-DemoOrder
    Start-Sleep -Milliseconds 4500
    $later = Get-DemoOrder
    Test-That "by state the made-up list plays: $first, then $later" ($first.Split(',').Count -eq 6 -and $first -ne $later)
    [SettingsCheck]::Shot($settings, $OrderPicture)
    "picture of the Order page: $OrderPicture"
    Choose-Order 'Recent activity'
    $first = Get-DemoOrder
    Start-Sleep -Milliseconds 4500
    $later = Get-DemoOrder
    Test-That "Recent activity is written and plays: $((Read-Settings).sessionOrder); $first, then $later" (
        (Read-Settings).sessionOrder -eq 'recentActivity' -and $first -ne $later)
    Choose-Order 'Arrival'
    Start-Sleep -Milliseconds 800
    $first = Get-DemoOrder
    Start-Sleep -Milliseconds 4500
    $later = Get-DemoOrder
    Test-That "Arrival is written, says so and holds still: $((Read-Settings).sessionOrder); $first, then $later" (
        (Read-Settings).sessionOrder -eq 'arrival' -and $first -eq $later -and
        (Get-Text 'A made-up list. A session keeps its place until it closes.') -ne $null)
    # The blocks: off until By blocks is chosen, then dragged into a new order.
    Show-Element 'Restore Defaults' ([System.Windows.Automation.ControlType]::Button) -5 | Out-Null
    function Get-BlockOrder {
        $found = @()
        foreach ($block in 'Active', 'Inactive', 'Broken', 'Closed') {
            $element = Find-Element $block ([System.Windows.Automation.ControlType]::Text)
            if ($element) { $found += [pscustomobject]@{ name = $block; y = $element.Current.BoundingRectangle.Y } }
        }
        ($found | Sort-Object y | ForEach-Object { $_.name.ToLower() }) -join ','
    }
    function Move-Block($name, $lines) {
        $box = (Find-Element $name ([System.Windows.Automation.ControlType]::Text)).Current.BoundingRectangle
        Move-Line $name ([int]($box.X + 8)) $lines { (Find-Element $name ([System.Windows.Automation.ControlType]::Text)).Current.BoundingRectangle }
    }
    Move-Block 'Active' 3
    Test-That "while the order is not By blocks the blocks do not move: $((Read-Settings).sessionBlockOrder -join ','); $(Get-BlockOrder)" (
        ((Read-Settings).sessionBlockOrder -join ',') -eq 'active,inactive,broken,closed' -and (Get-BlockOrder) -eq 'active,inactive,broken,closed')
    Show-Element 'By blocks' ([System.Windows.Automation.ControlType]::ListItem) 5 | Out-Null
    Choose-Order 'By blocks'
    Show-Element 'Restore Defaults' ([System.Windows.Automation.ControlType]::Button) -5 | Out-Null
    Move-Block 'Active' 3
    Test-That "By blocks lets Active be dragged last, written and shown: $((Read-Settings).sessionOrder), $((Read-Settings).sessionBlockOrder -join ','); $(Get-BlockOrder)" (
        (Read-Settings).sessionOrder -eq 'blocks' -and ((Read-Settings).sessionBlockOrder -join ',') -eq 'inactive,broken,closed,active' -and
        (Get-BlockOrder) -eq 'inactive,broken,closed,active')
    [SettingsCheck]::Shot($settings, ($OrderPicture -replace '\.png$', '-blocks.png'))
    $box = (Find-Element 'Broken' ([System.Windows.Automation.ControlType]::Text)).Current.BoundingRectangle
    Set-Pointer ([int]($box.X + 8)) ([int]($box.Y + $box.Height / 2))
    Start-Sleep -Milliseconds 1500
    $said = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        (New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'its turn failed, or its terminal was closed under it')))).Count
    Test-That "the pointer on a block shows what it holds: $said elements say it" ($said -ge 2)
    Set-Pointer ([int]($box.X - 150)) ([int]($box.Y))
    Press 'Restore Defaults'
    Test-That "Restore Defaults writes the arrival order and the first blocks: $((Read-Settings).sessionOrder), $((Read-Settings).sessionBlockOrder -join ','); $(Get-BlockOrder)" (
        (Read-Settings).sessionOrder -eq 'arrival' -and ((Read-Settings).sessionBlockOrder -join ',') -eq 'active,inactive,broken,closed' -and
        (Get-BlockOrder) -eq 'active,inactive,broken,closed')

    # The Tray Icon page (Swift's Menu Bar): the icon's states and the menu's, both lists named alike, the icon's
    # first. A fresh file shows every state in the icon and lists Needs You and Done.
    Open-Page 'Tray Icon'
    function Get-States {
        @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::Button))) |
            Where-Object { $_.Current.Name -in 'Needs You', 'Working', 'Done', 'Idle' } |
            Sort-Object { $_.Current.BoundingRectangle.Y })
    }
    # Each state's switch as on (1) or off (0), and greyed (-), the icon's four then the menu's.
    function Get-StateMarks {
        (Get-States | ForEach-Object {
            $on = $_.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -eq 'On'
            "$(if ($on) { 1 } else { 0 })$(if ($_.Current.IsEnabled) { '' } else { '-' })"
        }) -join ','
    }
    function Switch-State($index) {
        $state = (Get-States)[$index]
        if ($state -and $state.Current.IsEnabled) {
            $state.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        }
        Start-Sleep -Milliseconds 800
    }
    $menuFootnote = Get-Text 'Listed sessions'
    Test-That "the sidebar opens Tray Icon as a fresh file says, without the style and the scrolling: title $(Get-Title), marked $(Get-Marked), states $(Get-StateMarks), listed $(Get-Switch 'List sessions in the menu'), footnote '$menuFootnote'" (
        (Get-Title) -eq 'Tray Icon' -and (Get-Marked) -eq 'Tray Icon' -and
        (Get-StateMarks) -eq '1,1,1,1,1,0,1,0' -and (Get-Switch 'List sessions in the menu') -and
        $menuFootnote -eq 'Listed sessions appear under the summary line; clicking one brings its window forward.' -and
        (Get-Text 'At least one state stays in the icon.') -ne $null -and
        $null -eq (Get-Text 'Style') -and $null -eq (Get-Text 'Sessions before scrolling'))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-menubar.png'))
    "picture of the Tray Icon page: $($Picture -replace '\.png$', '-menubar.png')"
    Switch-State 1
    Test-That "the icon's Working writes the states left: $((Read-Settings).menuBarIconAttentions -join ','); $(Get-StateMarks)" (
        ((Read-Settings).menuBarIconAttentions -join ',') -eq 'needsPerson,done,quiet' -and
        (Get-StateMarks) -eq '1,0,1,1,1,0,1,0')
    Switch-State 0
    Switch-State 2
    Test-That "the icon's last state is greyed and stays: $((Read-Settings).menuBarIconAttentions -join ','); $(Get-StateMarks)" (
        ((Read-Settings).menuBarIconAttentions -join ',') -eq 'quiet' -and
        (Get-StateMarks) -eq '0,0,0,1-,1,0,1,0')
    Switch-State 7
    Test-That "the menu's Idle writes the states listed: $((Read-Settings).menuSessionAttentions -join ','); $(Get-StateMarks)" (
        ((Read-Settings).menuSessionAttentions -join ',') -eq 'needsPerson,done,quiet' -and
        (Get-StateMarks) -eq '0,0,0,1-,1,0,1,1')
    Switch-Over 'List sessions in the menu'
    Test-That "List sessions in the menu off writes it and greys the menu's states: listsSessionsInMenu $((Read-Settings).listsSessionsInMenu); $(Get-StateMarks)" (
        (Read-Settings).listsSessionsInMenu -eq $false -and (Get-StateMarks) -eq '0,0,0,1-,1-,0-,1-,1-')
    Switch-Over 'List sessions in the menu'
    $link = 'Waiting Beacon, When and where to show it'
    if (-not (Find-Element $link ([System.Windows.Automation.ControlType]::Button))) {
        Show-Element $link ([System.Windows.Automation.ControlType]::Button) -5 | Out-Null
    }
    Press $link
    $linked = "$(Get-Title)/$(Get-Marked)"
    Press 'Back'
    Test-That "the menu's states turn again, and the link opens Waiting Beacon with Tray Icon one step back: listed $((Read-Settings).listsSessionsInMenu), $(Get-StateMarks), $linked, back on $(Get-Title)" (
        (Read-Settings).listsSessionsInMenu -eq $true -and (Get-StateMarks) -eq '0,0,0,1-,1,0,1,1' -and
        $linked -eq 'Waiting Beacon/Waiting Beacon' -and (Get-Title) -eq 'Tray Icon')
    # Menu details, below: the accounts' limits, off and open whatever is watched; the two figures
    # grey while nothing is watched, and a link to Resources under them.
    $agentsText = "Agents$([char]0x2019) memory and CPU"
    $resourcesLink = 'Resources, Turn on resource monitoring'
    $link = Show-Element $resourcesLink ([System.Windows.Automation.ControlType]::Button) -5
    $agents = Find-Element $agentsText ([System.Windows.Automation.ControlType]::Button)
    $pc = Find-Element 'PC memory and CPU' ([System.Windows.Automation.ControlType]::Button)
    Test-That "Menu details has the agents' and the PC's figures, grey while nothing is watched, and the link to Resources: agents $($agents.Current.IsEnabled), PC $($pc.Current.IsEnabled), link $($null -ne $link)" (
        (Get-Text 'Menu details') -and $agents -and -not $agents.Current.IsEnabled -and $pc -and -not $pc.Current.IsEnabled -and $link)
    $limits = Find-Element 'Account limits' ([System.Windows.Automation.ControlType]::Button)
    $before = $limits -and $limits.Current.IsEnabled -and $limits.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -eq 'Off'
    Switch-Over 'Account limits'
    $written = (Read-Settings).showsUsageLimitsInMenu
    Switch-Over 'Account limits'
    Test-That "Account limits is off and open with nothing watched, and writes showsUsageLimitsInMenu: off $before, written $written, then $((Read-Settings).showsUsageLimitsInMenu)" (
        $before -and $written -eq $true -and (Read-Settings).showsUsageLimitsInMenu -eq $false)
    Press $resourcesLink
    $linked = "$(Get-Title)/$(Get-Marked)"
    Press 'Back'
    Test-That "the link opens Resources, and Back returns to Tray Icon: $linked, back on $(Get-Title)" (
        $linked -eq 'Resources/Resources' -and (Get-Title) -eq 'Tray Icon')

    # The Waiting Beacon page: the file says nothing of the beacon, the theme is the built-in one.
    Open-Page 'Waiting Beacon'
    function Get-Shown($name) {
        $element = Find-Element $name ([System.Windows.Automation.ControlType]::ComboBox)
        if ($element) { $element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value }
    }
    $switch = Find-Element 'Show waiting beacon' ([System.Windows.Automation.ControlType]::Button)
    $off = $switch -and $switch.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -eq 'Off'
    $corner = Find-Element 'Corner' ([System.Windows.Automation.ControlType]::ComboBox)
    function Get-Slider($name) {
        $slider = Find-Element $name ([System.Windows.Automation.ControlType]::Slider)
        if ($slider -and $slider.Current.IsEnabled) {
            $slider.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).Current.Value
        }
    }
    $sliders = @('Ring diameter', 'Distance from the side' | ForEach-Object { Get-Slider $_ })
    $themes = Join-Path $appFolder 'Themes'
    Test-That "the sidebar opens Waiting Beacon as the file and the theme say, the theme's controls open: title $(Get-Title), marked $(Get-Marked), off $off, $(Get-Shown 'Show in'), $(Get-Shown 'Corner') enabled $($corner.Current.IsEnabled), sliders $($sliders -join ',')" (
        (Get-Title) -eq 'Waiting Beacon' -and (Get-Marked) -eq 'Waiting Beacon' -and $off -and
        (Get-Shown 'Show in') -eq 'Full screen only' -and (Get-Shown 'Corner') -eq 'Top right' -and
        $corner.Current.IsEnabled -and ($sliders -join ',') -eq '24,28' -and
        (Get-Text '24 pt') -ne $null -and (Get-Text '28 pt') -ne $null -and -not (Test-Path $themes))
    [SettingsCheck]::Shot($settings, $BeaconPagePicture)
    "picture of the Waiting Beacon page: $BeaconPagePicture"
    Switch-Over 'Show waiting beacon'
    Test-That "Show waiting beacon writes it: showsFullScreenDot $((Read-Settings).showsFullScreenDot)" (
        (Read-Settings).showsFullScreenDot -eq $true)
    Choose 'Show in' 'All modes'
    Start-Sleep -Milliseconds 600
    Test-That "All modes from the list writes the scope: $((Read-Settings).waitingBeaconScope), shown $(Get-Shown 'Show in')" (
        (Read-Settings).waitingBeaconScope -eq 'allModes' -and (Get-Shown 'Show in') -eq 'All modes')

    # The theme's numbers: the theme in use is the built-in one, so the first change writes a
    # copy of it, puts the copy in use and changes that from then on.
    function Read-Theme { Get-Content -Raw (Join-Path $themes 'Default copy.json') | ConvertFrom-Json }
    function Get-Themes { @(Get-ChildItem $themes -ErrorAction SilentlyContinue | ForEach-Object { $_.Name }) -join ',' }
    $ring = Find-Element 'Ring diameter' ([System.Windows.Automation.ControlType]::Slider)
    if ($ring) { $ring.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(31.6) }
    Start-Sleep -Milliseconds 800
    Test-That "Ring diameter from a screen reader writes a copy of the built-in theme in whole points and puts it in use: files $(Get-Themes), theme $((Read-Settings).theme), ring $((Read-Theme).timing.dot.ringDiameter), shown $(Get-Slider 'Ring diameter')" (
        (Get-Themes) -eq 'Default copy.json' -and (Read-Settings).theme -eq 'Default copy' -and
        (Read-Theme).timing.dot.ringDiameter -eq 32 -and (Get-Slider 'Ring diameter') -eq 32 -and
        (Get-Text '32 pt') -ne $null)

    # A chat waiting for a reply brings the beacon, on every screen in All modes; it follows the
    # theme's corner and distance as they are written.
    $waiter = '55555555-5555-4555-8555-555555555555'
    Send-Hook 'PermissionRequest' "{`"session_id`":`"$waiter`",`"cwd`":`"C:\\work\\beacon`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
    Start-Sleep -Milliseconds 2000
    $screen = [SettingsCheck]::PrimaryBounds()
    function Get-Beacon {
        $beacon = [SettingsCheck]::Titled($process.Id, 'Agent Watch beacon')
        if ($beacon -eq [IntPtr]::Zero) { return $null }
        $b = New-Object SettingsCheck+RECT
        [SettingsCheck]::GetWindowRect($beacon, [ref]$b) | Out-Null
        $at = [SettingsCheck]::GetDpiForWindow($beacon) / 96
        [pscustomobject]@{ Left = ($b.L - $screen.L) / $at; Right = ($screen.R - $b.R) / $at; Down = ($b.T - $screen.T) / $at }
    }
    $beacon = Get-Beacon
    Test-That "a waiting chat brings the beacon to the top right, 28 in and 4 down: $beacon" (
        $beacon -and [Math]::Abs($beacon.Right - 28) -le 1 -and [Math]::Abs($beacon.Down - 4) -le 1)
    Choose 'Corner' 'Top left'
    Start-Sleep -Milliseconds 800
    $beacon = Get-Beacon
    Test-That "Top left writes the corner into the same copy and the beacon crosses over: files $(Get-Themes), corner $((Read-Theme).timing.dot.corner), ring $((Read-Theme).timing.dot.ringDiameter), shown $(Get-Shown 'Corner'), beacon $beacon" (
        (Get-Themes) -eq 'Default copy.json' -and (Read-Theme).timing.dot.corner -eq 'topLeft' -and
        (Read-Theme).timing.dot.ringDiameter -eq 32 -and (Get-Shown 'Corner') -eq 'Top left' -and
        $beacon -and [Math]::Abs($beacon.Left - 28) -le 1)
    # A real press on the distance's track, three quarters along: the slider jumps there and
    # writes once the button is up.
    $distance = Find-Element 'Distance from the side' ([System.Windows.Automation.ControlType]::Slider)
    if ($distance) {
        $box = $distance.Current.BoundingRectangle
        Send-Click ([int]($box.X + $box.Width * 0.75)) ([int]($box.Y + $box.Height / 2))
    }
    $inset = (Read-Theme).timing.dot.inset
    $beacon = Get-Beacon
    Test-That "a press on the distance's track writes a whole number and the beacon follows: inset $inset, shown $(Get-Slider 'Distance from the side'), files $(Get-Themes), beacon $beacon" (
        $inset -gt 40 -and $inset -le 80 -and $inset -eq [Math]::Round($inset) -and
        (Get-Slider 'Distance from the side') -eq $inset -and (Get-Text "$inset pt") -ne $null -and
        (Get-Themes) -eq 'Default copy.json' -and $beacon -and [Math]::Abs($beacon.Left - $inset) -le 1)
    # A slow drag of the same slider, held past the window's refresh each second: the thumb stays
    # under the pointer, and the number written is where it was let go.
    if ($distance) {
        $box = $distance.Current.BoundingRectangle
        $at = [SettingsCheck]::GetDpiForWindow($settings) / 96
        $x = [int]($box.X + 10 * $at + ($inset / 80) * ($box.Width - 20 * $at)); $y = [int]($box.Y + $box.Height / 2)
        Set-Pointer $x $y
        Start-Sleep -Milliseconds 300
        [SettingsCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 150
        foreach ($step in 1..6) { Set-Pointer ($x - [int](8 * $at) * $step) $y; Start-Sleep -Milliseconds 60 }
        Start-Sleep -Milliseconds 2500
        $held = Get-Slider 'Distance from the side'
        $heldText = Get-Text "$([Math]::Round($held)) pt"
        $during = (Read-Theme).timing.dot.inset
        [SettingsCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800
    }
    $written = (Read-Theme).timing.dot.inset
    Test-That "a slow drag holds through the window's refresh and writes where it was let go: held $held, said $($heldText -ne $null), file while held $during, written $written, beacon $(Get-Beacon)" (
        $held -lt $inset - 5 -and $heldText -ne $null -and $during -eq $inset -and
        $written -eq [Math]::Round($held) -and [Math]::Abs((Get-Beacon).Left - $written) -le 1)
    Send-Hook 'Stop' "{`"session_id`":`"$waiter`",`"cwd`":`"C:\\work\\beacon`",`"hook_event_name`":`"Stop`"}"
    Open-Page 'General'

    # The Appearance page, after the beacon's cases: the theme in use is their copy, so the list
    # has two themes to choose between.
    function Get-Mode {
        foreach ($name in 'Auto', 'Light', 'Dark') {
            $line = Find-Element $name ([System.Windows.Automation.ControlType]::ListItem)
            if ($line -and $line.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Current.IsSelected) { return $name }
        }
        $null
    }
    function Set-Mode($name) {
        $line = Find-Element $name ([System.Windows.Automation.ControlType]::ListItem)
        if ($line) { $line.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select() }
        Start-Sleep -Milliseconds 800
    }
    # First the pictures that stand beside macOS's reference ones: the standard template, as a
    # fresh copy has it, in the light look and the dark one. The samples' lamps move as the
    # widget's do, so two pictures a moment apart differ.
    $standard = Read-Settings
    $standard | Add-Member -Force -NotePropertyName 'rowLayout.parts' -NotePropertyValue 'timer,lamp,agent,fault,name,gap,counters,context'
    [IO.File]::WriteAllText($file, ($standard | ConvertTo-Json -Depth 5), (New-Object System.Text.UTF8Encoding $false))
    Open-Page 'Appearance'
    Set-Mode 'Light'
    $light = $Picture -replace '\.png$', '-appearance-light.png'
    $moved = $Picture -replace '\.png$', '-appearance-light-later.png'
    [SettingsCheck]::Shot($settings, $light)
    Start-Sleep -Milliseconds 450
    [SettingsCheck]::Shot($settings, $moved)
    $first = (Get-FileHash $light).Hash
    $later = (Get-FileHash $moved).Hash
    Remove-Item $moved
    Test-That "the samples' lamps move as the widget's do: two pictures 450 ms apart differ $($first -ne $later)" ($first -ne $later)
    Set-Mode 'Dark'
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-appearance-dark.png'))
    Set-Mode 'Auto'
    "pictures of the Appearance page for macOS's: $light and -appearance-dark.png"
    # The Rows cases left the row only its name; a template with a lamp, written into the file by
    # hand, is read when the page opens, so the samples show the theme's lamps.
    $byHand = Read-Settings
    $byHand | Add-Member -Force -NotePropertyName 'rowLayout.parts' -NotePropertyValue 'lamp,name,timer,gap'
    [IO.File]::WriteAllText($file, ($byHand | ConvertTo-Json -Depth 5), (New-Object System.Text.UTF8Encoding $false))
    Open-Page 'Appearance'
    $editLink = Find-Element 'Edit Theme, Default copy' ([System.Windows.Automation.ControlType]::Button)
    $keptLink = Find-Element 'Your Themes, 1' ([System.Windows.Automation.ControlType]::Button)
    $plainNote = "A theme holds every colour and animation, the widget's panel included, for light and dark."
    Test-That "the sidebar opens Appearance with the theme in use, Auto and the size at 100%, Edit Theme and Your Themes open and the buttons under the themes: title $(Get-Title), marked $(Get-Marked), theme $(Get-Choice 'Theme'), mode $(Get-Mode), size $(Get-Choice 'Size'), links $($null -ne $editLink)/$($null -ne $keptLink)" (
        (Get-Title) -eq 'Appearance' -and (Get-Marked) -eq 'Appearance' -and
        (Get-Choice 'Theme') -eq 'Default copy' -and (Get-Mode) -eq 'Auto' -and
        $editLink -and $editLink.Current.IsEnabled -and $keptLink -and $keptLink.Current.IsEnabled -and
        (Get-Text $plainNote) -ne $null -and (Get-Choice 'Size') -eq '100%' -and
        $null -ne (Find-Element 'New Theme' ([System.Windows.Automation.ControlType]::Button)) -and
        $null -ne (Find-Element "Export$([char]0x2026)" ([System.Windows.Automation.ControlType]::Button)) -and
        $null -ne (Find-Element "Import$([char]0x2026)" ([System.Windows.Automation.ControlType]::Button)))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-appearance.png'))
    "picture of the Appearance page: $($Picture -replace '\.png$', '-appearance.png')"
    Choose 'Theme' 'Default'
    Start-Sleep -Milliseconds 600
    Test-That "Default from the list writes the theme, and the link names it: theme $((Read-Settings).theme), shown $(Get-Choice 'Theme')" (
        (Read-Settings).theme -eq 'Default' -and (Get-Choice 'Theme') -eq 'Default' -and
        $null -ne (Find-Element 'Edit Theme, Default' ([System.Windows.Automation.ControlType]::Button)))
    Set-Mode 'Dark'
    Test-That "Dark chosen as a screen reader chooses it writes the mode: themeMode $((Read-Settings).themeMode), marked $(Get-Mode)" (
        (Read-Settings).themeMode -eq 'dark' -and (Get-Mode) -eq 'Dark')
    Set-Mode 'Auto'
    Test-That "Auto writes the mode back: themeMode $((Read-Settings).themeMode), marked $(Get-Mode)" (
        (Read-Settings).themeMode -eq 'auto' -and (Get-Mode) -eq 'Auto')
    # A file dropped into the folder by hand is read when a page that shows themes opens.
    $broken = Join-Path $themes 'broken.json'
    [IO.File]::WriteAllText($broken, '{not json', (New-Object System.Text.UTF8Encoding $false))
    Open-Page 'General'
    Open-Page 'Appearance'
    $brokenNote = Get-Text 'Some theme files could not be read'
    Test-That "a file in the folder that is not a theme is named under the themes when the page opens: '$brokenNote'" (
        $brokenNote -eq 'Some theme files could not be read: broken.json: The file is not JSON.')
    Remove-Item $broken
    Choose 'Theme' 'Default copy'
    Start-Sleep -Milliseconds 600
    Open-Page 'General'
    Open-Page 'Appearance'
    Test-That "the copy chosen again is written, and the file taken away leaves the note: theme $((Read-Settings).theme), note $($null -ne (Get-Text $plainNote))" (
        (Read-Settings).theme -eq 'Default copy' -and (Get-Choice 'Theme') -eq 'Default copy' -and
        (Get-Text $plainNote) -ne $null)

    # Windows' own dialogs belong to the settings window and run on a thread of the app's own:
    # found among the app's windows by their class.
    function Wait-Dialog {
        $mine = New-Object System.Windows.Automation.AndCondition(
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $process.Id)),
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32770')))
        for ($wait = 0; $wait -lt 40; $wait++) {
            $found = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
                [System.Windows.Automation.TreeScope]::Descendants, $mine)
            if ($found) { Start-Sleep -Milliseconds 500; return $found }
            Start-Sleep -Milliseconds 250
        }
        $null
    }
    # UI Automation sees the dialog's parts only as panes, so they are reached as windows: the
    # dialog's number from UI Automation, the rest by `SettingsCheck`'s Win32 calls.
    function Get-DialogNumber($dialog) { [IntPtr]$dialog.Current.NativeWindowHandle }

    # The Edit Theme page, from Appearance's link, on the copy in use: its name, which looks a
    # change goes into, and the link to Timing.
    function Get-Name {
        $field = Find-Element 'Name' ([System.Windows.Automation.ControlType]::Edit)
        if ($field) { $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value }
    }
    function Get-Button($name) { Find-Element $name ([System.Windows.Automation.ControlType]::Button) }
    # A slider's number to two places: the window holds it as a float, so 0.45 reads 0.449999988.
    function Get-Round($name) {
        $value = Get-Slider $name
        if ($null -ne $value) { [Math]::Round($value, 2) }
    }
    function Get-Scope {
        foreach ($name in 'Light and Dark', 'Light', 'Dark') {
            $line = Find-Element $name ([System.Windows.Automation.ControlType]::ListItem)
            if ($line -and $line.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Current.IsSelected) { return $name }
        }
        $null
    }
    Press 'Edit Theme, Default copy'
    $timingLink = 'Timing, Widget, tray icon, waiting beacon'
    Test-That "Appearance's link opens Edit Theme on the theme in use, both looks chosen: title $(Get-Title), marked $(Get-Marked), name $(Get-Name), scope $(Get-Scope), note $($null -ne (Get-Text 'Every change is used and saved at once.'))" (
        (Get-Title) -eq 'Edit Theme' -and (Get-Marked) -eq 'Appearance' -and (Get-Name) -eq 'Default copy' -and
        (Get-Scope) -eq 'Light and Dark' -and $null -ne (Get-Text 'Every change is used and saved at once.'))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-theme.png'))
    "picture of the Edit Theme page: $($Picture -replace '\.png$', '-theme.png')"
    $light = Find-Element 'Light' ([System.Windows.Automation.ControlType]::ListItem)
    if ($light) { $light.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select() }
    Start-Sleep -Milliseconds 800
    Test-That "Light chosen as a screen reader chooses it stays chosen through the window's refresh: $(Get-Scope)" (
        (Get-Scope) -eq 'Light')
    # The Widget group, from the look a change goes into: Light shows the light look.
    function Get-Well {
        $well = Get-Button 'Background'
        if ($well) { $well.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value }
    }
    function Select-Scope($name) {
        $line = Find-Element $name ([System.Windows.Automation.ControlType]::ListItem)
        if ($line) { $line.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select() }
        Start-Sleep -Milliseconds 800
    }
    function Set-Background($red, $green, $blue) {
        Press 'Background'
        $dialog = Wait-Dialog
        $answered = $dialog -and [SettingsCheck]::AnswerColour((Get-DialogNumber $dialog), $red, $green, $blue)
        if ($dialog -and -not $answered) { [SettingsCheck]::CancelDialog((Get-DialogNumber $dialog)) | Out-Null }
        Start-Sleep -Milliseconds 1200
        $answered
    }
    function Set-Opacity($value) {
        $slider = Find-Element 'Opacity' ([System.Windows.Automation.ControlType]::Slider)
        if ($slider) { $slider.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue($value) }
        Start-Sleep -Milliseconds 800
    }
    $panelNote = 'The widget is drawn in this colour at this opacity'
    Test-That "the Widget group shows the look's background and opacity, and says what the opacity does, with no material: well $(Get-Well), opacity $(Get-Round 'Opacity'), note $($null -ne (Get-Text $panelNote)), material $($null -ne (Get-Text 'Material'))" (
        (Get-Well) -eq '#E3EAF2' -and (Get-Round 'Opacity') -eq 0.82 -and $null -ne (Get-Text '82%') -and
        $null -ne (Get-Text $panelNote) -and $null -eq (Get-Text 'Material'))
    Select-Scope 'Dark'
    $darkWell = Get-Well
    $answered = Set-Background 18 52 86
    Test-That "with Dark chosen the well shows the dark look, and Windows' Color dialog writes the colour into it alone: before $darkWell, answered $answered, dark $((Read-Theme).dark.background), light $((Read-Theme).light.background), well $(Get-Well)" (
        $darkWell -eq '#006996' -and $answered -and (Read-Theme).dark.background -eq '#123456' -and
        (Read-Theme).light.background -eq '#E3EAF2' -and (Get-Well) -eq '#123456')
    Set-Opacity 0.5
    Test-That "the opacity is written into the dark look alone, in whole percents: dark $((Read-Theme).dark.opacity), light $((Read-Theme).light.opacity), shown $($null -ne (Get-Text '50%'))" (
        (Read-Theme).dark.opacity -eq 0.5 -and (Read-Theme).light.opacity -eq 0.82 -and $null -ne (Get-Text '50%'))
    # Put back for the cases after these, which read the copy's looks.
    Set-Background 0 105 150 | Out-Null
    Set-Opacity 0.82
    Test-That "the dark look is put back: background $((Read-Theme).dark.background), opacity $((Read-Theme).dark.opacity)" (
        (Read-Theme).dark.background -eq '#006996' -and (Read-Theme).dark.opacity -eq 0.82)
    Select-Scope 'Light'
    # The Lamps group, a line for each phase, below the Widget group: in view once scrolled.
    function Get-Value($name, $type) {
        $element = Find-Element $name $type
        if ($element) { try { $element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value } catch { $null } }
    }
    function Get-Enabled($name, $type) {
        $element = Find-Element $name $type
        if ($element) { $element.Current.IsEnabled }
    }
    function Lamps-Json($look) { (Read-Theme).$look.lamps | ConvertTo-Json -Compress -Depth 4 }
    $button = [System.Windows.Automation.ControlType]::Button
    $slider = [System.Windows.Automation.ControlType]::Slider
    Show-Element 'Session closed' $button -4 | Out-Null
    # A phase's explanation is said under the table while the pointer is over its name.
    $waitingName = Find-Element 'Waiting for you' ([System.Windows.Automation.ControlType]::Text)
    $waitingHelp = $null
    if ($waitingName) {
        $box = $waitingName.Current.BoundingRectangle
        [SettingsCheck]::SetCursorPos([int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2)) | Out-Null
        Start-Sleep -Milliseconds 600
        $waitingHelp = Get-Text 'The turn has stopped'
        $page = [System.Windows.Automation.AutomationElement]::FromHandle($settings).Current.BoundingRectangle
        [SettingsCheck]::SetCursorPos([int]($page.X + 100), [int]($page.Y + 15)) | Out-Null
        Start-Sleep -Milliseconds 300
    }
    Test-That "the Lamps group gives each phase its colour, motion, second colour and cycle, open only where the motion uses them: waiting $(Get-Value 'Waiting for you' $button)/$(Get-Choice 'Waiting for you, Motion')/$(Get-Value 'Waiting for you, To color' $button), completed to color $(Get-Enabled 'Completed, To color' $button), cycle $(Get-Enabled 'Completed, Full cycle' $slider), said '$waitingHelp'" (
        (Get-Value 'Waiting for you' $button) -eq '#FF9F0A' -and (Get-Choice 'Waiting for you, Motion') -eq 'Two-color fade' -and
        (Get-Value 'Waiting for you, To color' $button) -eq '#FFFB00' -and (Get-Enabled 'Waiting for you, To color' $button) -and
        (Get-Enabled 'Completed, To color' $button) -eq $false -and (Get-Enabled 'Completed, Full cycle' $slider) -eq $false -and
        $null -ne $waitingHelp -and $waitingHelp.StartsWith('The turn has stopped until you answer'))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-lamps.png'))
    "picture of the Lamps group: $($Picture -replace '\.png$', '-lamps.png')"
    $darkLamps = Lamps-Json 'dark'
    # Working's line, above the last ones in view: its list opens downward, inside the window.
    if (-not (Find-Element 'Working, Motion' ([System.Windows.Automation.ControlType]::ComboBox))) {
        Show-Element 'Working, Motion' ([System.Windows.Automation.ControlType]::ComboBox) 2 | Out-Null
    }
    Choose 'Working, Motion' 'Two-color fade'
    Start-Sleep -Milliseconds 800
    Test-That "a motion chosen from the list goes into the light look alone and opens the second colour: light $((Read-Theme).light.lamps.executing.motion), dark $((Read-Theme).dark.lamps.executing.motion), to color $(Get-Enabled 'Working, To color' $button)" (
        (Read-Theme).light.lamps.executing.motion -eq 'gradient' -and (Read-Theme).dark.lamps.executing.motion -eq 'dim' -and
        (Get-Enabled 'Working, To color' $button))
    Press 'Working'
    $dialog = Wait-Dialog
    $answered = $dialog -and [SettingsCheck]::AnswerColour((Get-DialogNumber $dialog), 18, 52, 86)
    Start-Sleep -Milliseconds 1200
    $cycle = Find-Element 'Working, Full cycle' $slider
    if ($cycle) { $cycle.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(3.7) }
    Start-Sleep -Milliseconds 800
    Test-That "the Color dialog and the cycle's slider change the lamp, the rest of it kept: answered $answered, colour $((Read-Theme).light.lamps.executing.color), cycle $((Read-Theme).light.lamps.executing.cycle), fade $((Read-Theme).light.lamps.executing.fadeTo), well $(Get-Value 'Working' $button), shown $($null -ne (Get-Text '3.7 s'))" (
        $answered -and (Read-Theme).light.lamps.executing.color -eq '#123456' -and (Read-Theme).light.lamps.executing.cycle -eq 3.7 -and
        (Read-Theme).light.lamps.executing.fadeTo -eq '#00A900' -and (Get-Value 'Working' $button) -eq '#123456' -and
        $null -ne (Get-Text '3.7 s') -and (Lamps-Json 'dark') -eq $darkLamps)
    if (-not (Get-Button 'Restore Default Lamps')) { Show-Element 'Restore Default Lamps' $button -5 | Out-Null }
    Press 'Restore Default Lamps'
    Test-That "Restore Default Lamps puts the light look's lamps back as the dark look has them: same $((Lamps-Json 'light') -eq (Lamps-Json 'dark')), motion $((Read-Theme).light.lamps.executing.motion)" (
        (Lamps-Json 'light') -eq (Lamps-Json 'dark') -and (Read-Theme).light.lamps.executing.motion -eq 'dim')
    # The states' group: where each of the tray icon's states takes its colour from.
    $follows = 'Match the tray icon to the lamps'
    # The group high in the window, so its lists open inside it: past it, then back to its switch.
    Show-Element 'Idle, Color from' ([System.Windows.Automation.ControlType]::ComboBox) -15 | Out-Null
    if (-not (Find-Element $follows $button)) { Show-Element $follows $button 2 | Out-Null }
    $ownNeeds = (Read-Theme).light.attention.needsPerson
    Test-That "the tray icon's group gives each state its own colour at first, the switch off, the motion left out: switch $(Get-Switch $follows), needs you $(Get-Choice 'Needs You, Color from') $(Get-Value 'Needs You, Color' $button), well open $(Get-Enabled 'Needs You, Color' $button), idle $(Get-Choice 'Idle, Color from'), note $($null -ne (Get-Text 'A state can take the colour'))" (
        (Get-Switch $follows) -eq $false -and (Get-Choice 'Needs You, Color from') -eq 'Its own' -and
        (Get-Value 'Needs You, Color' $button) -eq $ownNeeds -and (Get-Enabled 'Needs You, Color' $button) -and
        (Get-Choice 'Idle, Color from') -eq 'Its own' -and $null -ne (Get-Text 'A state can take the colour') -and
        $null -eq (Find-Element 'Needs You, Motion' ([System.Windows.Automation.ControlType]::ComboBox)))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-states.png'))
    "picture of the tray icon's group: $($Picture -replace '\.png$', '-states.png')"
    Choose 'Needs You, Color from' 'Failed'
    Start-Sleep -Milliseconds 800
    $failedLamp = (Read-Theme).light.lamps.failed.color
    Test-That "a lamp chosen as a state's source goes into the light look alone and closes its well on the lamp's colour: light $((Read-Theme).light.attentionLamps.needsPerson), dark $((Read-Theme).dark.attentionLamps.needsPerson), well $(Get-Value 'Needs You, Color' $button) open $(Get-Enabled 'Needs You, Color' $button)" (
        (Read-Theme).light.attentionLamps.needsPerson -eq 'failed' -and $null -eq (Read-Theme).dark.attentionLamps.needsPerson -and
        (Get-Value 'Needs You, Color' $button) -eq $failedLamp -and (Get-Enabled 'Needs You, Color' $button) -eq $false)
    Choose 'Needs You, Color from' 'Its own'
    Start-Sleep -Milliseconds 800
    Press 'Needs You, Color'
    $dialog = Wait-Dialog
    $answered = $dialog -and [SettingsCheck]::AnswerColour((Get-DialogNumber $dialog), 18, 52, 86)
    Start-Sleep -Milliseconds 1200
    Test-That "the state's own colour comes back with its source and is chosen in the Color dialog: answered $answered, light $((Read-Theme).light.attention.needsPerson), dark $((Read-Theme).dark.attention.needsPerson), lamp $((Read-Theme).light.attentionLamps.needsPerson)" (
        $answered -and (Read-Theme).light.attention.needsPerson -eq '#123456' -and
        (Read-Theme).dark.attention.needsPerson -ne '#123456' -and $null -eq (Read-Theme).light.attentionLamps.needsPerson)
    Switch-Over $follows
    $lamps = (Read-Theme).light.attentionLamps
    Test-That "the switch gives every state the lamp most of its sessions are in, and the menu its lamps: $($lamps | ConvertTo-Json -Compress), menu $((Read-Theme).light.menu.colors), idle $(Get-Choice 'Idle, Color from')" (
        $lamps.needsPerson -eq 'mostSessions' -and $lamps.working -eq 'mostSessions' -and $lamps.done -eq 'mostSessions' -and
        $lamps.quiet -eq 'mostSessions' -and (Read-Theme).light.menu.colors -eq 'lamp' -and (Get-Choice 'Idle, Color from') -eq 'Most sessions')
    Switch-Over $follows
    Press 'Needs You, Color'
    $dialog = Wait-Dialog
    $bytes = @(1, 3, 5) | ForEach-Object { [Convert]::ToInt32($ownNeeds.Substring($_, 2), 16) }
    $answered = $dialog -and [SettingsCheck]::AnswerColour((Get-DialogNumber $dialog), $bytes[0], $bytes[1], $bytes[2])
    Start-Sleep -Milliseconds 1200
    $left = (Read-Theme).light.attentionLamps
    $leftCount = if ($left) { @($left.PSObject.Properties).Count } else { 0 }
    Test-That "the switch turned off gives every state its own colour again, and the colour is put back: answered $answered, lamps $leftCount, menu $((Read-Theme).light.menu.colors), needs you $((Read-Theme).light.attention.needsPerson)" (
        $answered -and $leftCount -eq 0 -and
        (Read-Theme).light.menu.colors -eq 'state' -and (Read-Theme).light.attention.needsPerson -eq $ownNeeds)
    # The Other colours group: the marks Windows draws, at the page's end.
    $secondary = 'Secondary text on dark'
    Show-Element $secondary $button -15 | Out-Null
    $darkColours = (Read-Theme).dark.colors | ConvertTo-Json -Compress
    Test-That "Other colours gives a well to each mark Windows draws, a translucent one with its alpha, and none to the outline or the glass: quiet $(Get-Value 'Timer, quiet' $button), secondary $(Get-Value $secondary $button), outline $($null -ne (Find-Element 'Highlight outline' $button)), glass $($null -ne (Find-Element 'Glass, light mode' $button))" (
        (Get-Value 'Timer, quiet' $button) -eq (Read-Theme).light.colors.timerQuiet -and (Get-Value $secondary $button) -eq '#FFFFFFAD' -and
        $null -eq (Find-Element 'Highlight outline' $button) -and $null -eq (Find-Element 'Glass, light mode' $button) -and
        $null -eq (Find-Element 'Glass, dark mode' $button))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-colours.png'))
    "picture of the Other colours group: $($Picture -replace '\.png$', '-colours.png')"
    Press $secondary
    $dialog = Wait-Dialog
    $answered = $dialog -and [SettingsCheck]::AnswerColour((Get-DialogNumber $dialog), 18, 52, 86)
    Start-Sleep -Milliseconds 1200
    Test-That "a colour chosen in the Color dialog keeps the role's alpha and goes into the light look alone: answered $answered, light $((Read-Theme).light.colors.inkSecondaryOnDark), well $(Get-Value $secondary $button), dark kept $(((Read-Theme).dark.colors | ConvertTo-Json -Compress) -eq $darkColours)" (
        $answered -and (Read-Theme).light.colors.inkSecondaryOnDark -eq '#123456AD' -and (Get-Value $secondary $button) -eq '#123456AD' -and
        ((Read-Theme).dark.colors | ConvertTo-Json -Compress) -eq $darkColours)
    Press $secondary
    $dialog = Wait-Dialog
    $answered = $dialog -and [SettingsCheck]::AnswerColour((Get-DialogNumber $dialog), 255, 255, 255)
    Start-Sleep -Milliseconds 1200
    Test-That "the role's colour is put back with its alpha: answered $answered, light $((Read-Theme).light.colors.inkSecondaryOnDark)" (
        $answered -and (Read-Theme).light.colors.inkSecondaryOnDark -eq '#FFFFFFAD')
    if (-not (Get-Button $timingLink)) { Show-Element $timingLink ([System.Windows.Automation.ControlType]::Button) -5 | Out-Null }    Press $timingLink
    $widgetSliders = @('Row card opens after', 'Row moves in', 'Order example changes every', 'Dimming disc lamp fades to',
        'Dimming ring lamp fades to', 'Hovered row wash, light', 'Hovered row wash, dark', 'Counter border, needs you',
        'Counter border, otherwise' | ForEach-Object { Get-Round $_ })
    $iconSliders = @('Empty mark', 'Needs You dims by', 'Other states dim by' | ForEach-Object { Get-Round $_ })
    $undrawn = @('Highlight lasts', 'Highlight pulse', 'Highlight fades to', 'Glass tint' |
        Where-Object { Find-Element $_ ([System.Windows.Automation.ControlType]::Slider) })
    Test-That "the link opens Timing with the widget's numbers Windows draws and the tray icon's: title $(Get-Title), marked $(Get-Marked), widget $($widgetSliders -join ','), icon $($iconSliders -join ','), left out but shown $($undrawn -join ',')" (
        (Get-Title) -eq 'Timing' -and (Get-Marked) -eq 'Appearance' -and
        ($widgetSliders -join ',') -eq '0.5,0.45,2,0.55,0.3,0.08,0.12,0.6,0.25' -and ($iconSliders -join ',') -eq '0.4,0.65,0.45' -and
        @($undrawn).Count -eq 0 -and $null -ne (Get-Text 'Tray icon') -and $null -ne (Get-Text '0.5 s'))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-timing.png'))
    "picture of the Timing page: $($Picture -replace '\.png$', '-timing.png')"
    # Written as the decimal the page says, not as the float behind the slider.
    $moves = Find-Element 'Row moves in' ([System.Windows.Automation.ControlType]::Slider)
    if ($moves) { $moves.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(0.7) }
    Start-Sleep -Milliseconds 800
    $mark = Find-Element 'Empty mark' ([System.Windows.Automation.ControlType]::Slider)
    if ($mark) { $mark.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(0.25) }
    Start-Sleep -Milliseconds 800
    $rowMove = (Get-Content -Raw (Join-Path $themes 'Default copy.json')) -match '"rowMoveSeconds"\s*:\s*0\.7\s*[,}\r\n]'
    Test-That "the widget's and the icon's numbers are written into the copy in use as the page says them: rowMoveSeconds 0.7 $rowMove, emptyMark $((Read-Theme).timing.menuBar.emptyMark), shown $(Get-Round 'Row moves in')/$(Get-Round 'Empty mark'), files $(Get-Themes)" (
        $rowMove -and (Read-Theme).timing.menuBar.emptyMark -eq 0.25 -and (Get-Round 'Row moves in') -eq 0.7 -and
        (Get-Text '0.7 s') -ne $null -and (Get-Themes) -eq 'Default copy.json')
    Show-Element 'Restore Default Timing' ([System.Windows.Automation.ControlType]::Button) -5 | Out-Null
    Press 'Restore Default Timing'
    Test-That "Restore Default Timing puts every number back, the beacon's too: rowMoveSeconds $((Read-Theme).timing.widget.rowMoveSeconds), emptyMark $((Read-Theme).timing.menuBar.emptyMark), ring $((Read-Theme).timing.dot.ringDiameter)" (
        (Read-Theme).timing.widget.rowMoveSeconds -eq 0.45 -and (Read-Theme).timing.menuBar.emptyMark -eq 0.4 -and
        (Read-Theme).timing.dot.ringDiameter -eq 24)
    Press 'Waiting Beacon, Size and position'
    Test-That "Timing's link opens Waiting Beacon: title $(Get-Title)" ((Get-Title) -eq 'Waiting Beacon')
    Press 'Back'
    Press 'Back'
    # A name typed and confirmed with Enter renames the theme and its file; it is named back after.
    function Set-Name($name) {
        $field = Find-Element 'Name' ([System.Windows.Automation.ControlType]::Edit)
        if (-not $field) { return }
        $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($name)
        $field.SetFocus()
        [SettingsCheck]::SetForegroundWindow($settings) | Out-Null
        [SettingsCheck]::Keys([byte[]](0x0D))
        Start-Sleep -Milliseconds 800
    }
    Set-Name 'Renamed copy'
    Test-That "a name confirmed with Enter renames the theme in use and its file: theme $((Read-Settings).theme), files $(Get-Themes), title $(Get-Title), name $(Get-Name)" (
        (Read-Settings).theme -eq 'Renamed copy' -and (Get-Themes) -eq 'Renamed copy.json' -and
        (Get-Title) -eq 'Edit Theme' -and (Get-Name) -eq 'Renamed copy')
    Set-Name 'Default copy'
    # Appearance is already marked under Edit Theme, and choosing a marked entry opens nothing.
    Open-Page 'General'
    Open-Page 'Appearance'
    # The Your Themes page, from Appearance's link: the folder's themes, each with its buttons,
    # the one in use marked.
    function Get-Button($name) { Find-Element $name ([System.Windows.Automation.ControlType]::Button) }
    function Get-ThemeLines {
        @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::Button))) |
            Where-Object { $_.Current.Name -like 'Duplicate *' } |
            Sort-Object { $_.Current.BoundingRectangle.Y } |
            ForEach-Object { $_.Current.Name.Substring('Duplicate '.Length) })
    }
    $folderNote = 'Themes are JSON files in the Themes folder, so they can also be shared and edited by hand.'
    Press 'Your Themes, 1'
    Test-That "Appearance's link opens Your Themes under Appearance: title $(Get-Title), marked $(Get-Marked), themes $((Get-ThemeLines) -join ','), in use $($null -ne (Get-Text 'In use')), note $($null -ne (Get-Text $folderNote))" (
        (Get-Title) -eq 'Your Themes' -and (Get-Marked) -eq 'Appearance' -and
        (Get-ThemeLines) -join ',' -eq 'Default copy' -and $null -ne (Get-Text 'In use') -and $null -ne (Get-Text $folderNote))
    $open = @('Edit Default copy', "Export$([char]0x2026) Default copy", "Delete$([char]0x2026) Default copy", "Import$([char]0x2026)", 'New Theme', 'Show Theme Folder') |
        Where-Object { $button = Get-Button $_; -not $button -or -not $button.Current.IsEnabled }
    Test-That "Edit, Export, Delete, Import, New Theme and Show Theme Folder open: wrong $(@($open) -join ', ')" (
        @($open).Count -eq 0)
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-themes.png'))
    "picture of the Your Themes page: $($Picture -replace '\.png$', '-themes.png')"
    # The list is in the order of the files' names, as Swift's: a space sorts before the dot, so
    # `Default copy copy.json` comes first.
    Press 'Duplicate Default copy'
    Test-That "Duplicate writes the copy into a file of its own and puts it in use: theme $((Read-Settings).theme), themes $((Get-ThemeLines) -join ','), file $(Test-Path (Join-Path $themes 'Default copy copy.json'))" (
        (Read-Settings).theme -eq 'Default copy copy' -and (Get-ThemeLines) -join ',' -eq 'Default copy copy,Default copy' -and
        (Test-Path (Join-Path $themes 'Default copy copy.json')))
    # Edit puts the theme in use and opens the editor on it, as Swift's `SettingsModel.edit`.
    Press 'Edit Default copy'
    Test-That "Edit puts the theme in use and opens Edit Theme on it: theme $((Read-Settings).theme), title $(Get-Title), name $(Get-Name)" (
        (Read-Settings).theme -eq 'Default copy' -and (Get-Title) -eq 'Edit Theme' -and (Get-Name) -eq 'Default copy')
    Press 'Back'
    Press 'New Theme'
    Test-That "New Theme writes the built-in colours under the name on offer and puts it in use: theme $((Read-Settings).theme), file $(Test-Path (Join-Path $themes 'New Theme.json'))" (
        (Read-Settings).theme -eq 'New Theme' -and (Test-Path (Join-Path $themes 'New Theme.json')) -and
        (Get-ThemeLines) -contains 'New Theme')
    # The delete asks first, in the window, naming the Recycle Bin; Cancel keeps everything.
    $question = "Move $([char]0x201C)New Theme$([char]0x201D) to the Recycle Bin?"
    Press "Delete$([char]0x2026) New Theme"
    Test-That "Delete asks first, naming the theme and the Recycle Bin: '$(Get-Text 'Move ')', answers $($null -ne (Get-Button 'Cancel'))/$($null -ne (Get-Button 'Move to Recycle Bin'))" (
        (Get-Text 'Move ') -eq $question -and $null -ne (Get-Button 'Cancel') -and $null -ne (Get-Button 'Move to Recycle Bin'))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-delete.png'))
    "picture of the delete question: $($Picture -replace '\.png$', '-delete.png')"
    Press 'Cancel'
    Test-That "Cancel puts the question away and keeps the theme: question $($null -ne (Get-Text 'Move ')), file $(Test-Path (Join-Path $themes 'New Theme.json')), theme $((Read-Settings).theme)" (
        $null -eq (Get-Text 'Move ') -and (Test-Path (Join-Path $themes 'New Theme.json')) -and (Read-Settings).theme -eq 'New Theme')
    # The answer moves the file to the Recycle Bin; the theme in use was it, so the built-in one
    # takes over. The bin keeps each file beside an `$I` record that names where it was, in
    # UTF-16: the records naming this file are counted.
    function Get-Binned($file) {
        Get-ChildItem -Force -Recurse 'C:\$Recycle.Bin' -Filter '$I*' -ErrorAction SilentlyContinue |
            Where-Object { [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($_.FullName)).IndexOf($file, [StringComparison]::OrdinalIgnoreCase) -ge 0 }
    }
    # The bin records the long path, and the folder may be named by its short one
    # (`WDAGUT~1`): the run's own folder and what follows it are what is looked for.
    $binnedFile = "$(Split-Path $support -Leaf)\AgentWatch\Themes\New Theme.json"
    $binnedBefore = @(Get-Binned $binnedFile).Count
    Press "Delete$([char]0x2026) New Theme"
    Press 'Move to Recycle Bin'
    $binned = @(Get-Binned $binnedFile).Count
    if ($binned -ne $binnedBefore + 1) {
        # What the bin holds instead, for the reader of a failure: each record's path.
        Get-ChildItem -Force -Recurse 'C:\$Recycle.Bin' -ErrorAction SilentlyContinue | ForEach-Object {
            $script:notes += "bin: $($_.FullName)"
            if ($_.Name -like '$I*') {
                $script:notes += "  names: $([Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($_.FullName)) -replace '[^\x20-\x7e]', '')"
            }
        }
        $script:notes += "looked for: $binnedFile"
        $script:notes += "shell bin items: $(@((New-Object -ComObject Shell.Application).Namespace(10).Items() | ForEach-Object { $_.Name }) -join ', ')"
    }
    Test-That "Move to Recycle Bin puts the file into the bin and the built-in theme in use: in folder $(Test-Path (Join-Path $themes 'New Theme.json')), in bin $binnedBefore then $binned, theme $((Read-Settings).theme), themes $((Get-ThemeLines) -join ',')" (
        -not (Test-Path (Join-Path $themes 'New Theme.json')) -and $binned -eq $binnedBefore + 1 -and
        (Read-Settings).theme -eq 'Default' -and (Get-ThemeLines) -join ',' -eq 'Default copy copy,Default copy')
    Press "Delete$([char]0x2026) Default copy copy"
    Press 'Move to Recycle Bin'
    Test-That "a theme not in use deleted leaves the theme in use: theme $((Read-Settings).theme), themes $((Get-ThemeLines) -join ',')" (
        (Read-Settings).theme -eq 'Default' -and (Get-ThemeLines) -join ',' -eq 'Default copy' -and
        -not (Test-Path (Join-Path $themes 'Default copy copy.json')))
    # Show Theme Folder opens the folder in Explorer: one more Explorer window, at the folder.
    function Get-Explorers { (New-Object -ComObject Shell.Application).Windows() | Where-Object { $_.LocationURL -like 'file:*' } }
    $before = @(Get-Explorers).Count
    Press 'Show Theme Folder'
    $shown = $null
    for ($wait = 0; $wait -lt 20 -and -not $shown; $wait++) {
        Start-Sleep -Milliseconds 300
        $shown = Get-Explorers | Where-Object { [uri]::UnescapeDataString($_.LocationURL) -like '*/AgentWatch*/Themes' } | Select-Object -First 1
    }
    Test-That "Show Theme Folder opens the themes folder in Explorer: windows $before then $(@(Get-Explorers).Count), at the folder $($null -ne $shown)" ($null -ne $shown)
    if ($shown) { $shown.Quit() }

    # Import and Export answer Windows' own Open and Save dialogs, which belong to the settings
    # window and run on a thread of the app's own: found among the app's windows by their class
    # and answered as Win32 windows, since UI Automation sees their parts only as panes.
    function Answer-Dialog($dialog, $path) {
        if (-not [SettingsCheck]::AnswerDialog((Get-DialogNumber $dialog), $path)) {
            # Put away, so the window it holds closed takes input again.
            [SettingsCheck]::CancelDialog((Get-DialogNumber $dialog)) | Out-Null
            $script:notes += 'the dialog had no name field'
        }
        Start-Sleep -Milliseconds 1200
    }
    $elsewhere = Join-Path $support 'elsewhere'
    New-Item -ItemType Directory -Force $elsewhere | Out-Null
    $shared = Join-Path $elsewhere 'Shared.json'
    [IO.File]::WriteAllText($shared, '{"name": "Shared"}', (New-Object System.Text.UTF8Encoding $false))
    Press "Import$([char]0x2026)"
    $dialog = Wait-Dialog
    $asked = if ($dialog) { $dialog.Current.Name } else { $null }
    if ($dialog) { Answer-Dialog $dialog $shared }
    Test-That "Import$([char]0x2026) opens Windows' Open dialog with Swift's question, and the file chosen is added and put in use: asked '$asked', theme $((Read-Settings).theme), file $(Test-Path (Join-Path $themes 'Shared.json'))" (
        $asked -eq 'Choose a theme file to add to Agent Watch.' -and (Read-Settings).theme -eq 'Shared' -and
        (Test-Path (Join-Path $themes 'Shared.json')) -and (Get-ThemeLines) -contains 'Shared')
    $before = @(Get-ChildItem $themes).Count
    Press "Import$([char]0x2026)"
    $dialog = Wait-Dialog
    if ($dialog) {
        [SettingsCheck]::CancelDialog((Get-DialogNumber $dialog)) | Out-Null
        Start-Sleep -Milliseconds 800
    }
    Test-That "Cancel in the Open dialog changes nothing: dialog $($null -ne $dialog), files $before then $(@(Get-ChildItem $themes).Count), theme $((Read-Settings).theme)" (
        $null -ne $dialog -and @(Get-ChildItem $themes).Count -eq $before -and (Read-Settings).theme -eq 'Shared')
    $notTheme = Join-Path $elsewhere 'broken.json'
    [IO.File]::WriteAllText($notTheme, '{not json', (New-Object System.Text.UTF8Encoding $false))
    Press "Import$([char]0x2026)"
    $dialog = Wait-Dialog
    if ($dialog) { Answer-Dialog $dialog $notTheme }
    $refusal = Get-Text 'Not a theme'
    Test-That "a file that is not a theme is refused in the core's words and adds nothing: '$refusal', files $(@(Get-ChildItem $themes).Count)" (
        $refusal -eq 'Not a theme: The file is not JSON.' -and @(Get-ChildItem $themes).Count -eq $before -and
        (Read-Settings).theme -eq 'Shared')
    Press "Export$([char]0x2026) Shared"
    $dialog = Wait-Dialog
    $offered = if ($dialog) { [SettingsCheck]::DialogName((Get-DialogNumber $dialog)) } else { $null }
    $out = Join-Path $elsewhere 'Out.json'
    # The Save dialog closes on a name written into its field without reading it, so the name is
    # typed there as a hand types it: the field has the focus and its name selected when the
    # dialog opens.
    if ($dialog) {
        Add-Type -AssemblyName System.Windows.Forms
        [SettingsCheck]::SetForegroundWindow((Get-DialogNumber $dialog)) | Out-Null
        Start-Sleep -Milliseconds 300
        [System.Windows.Forms.SendKeys]::SendWait(($out -replace '[+^%~(){}\[\]]', '{$0}') + '{ENTER}')
        Start-Sleep -Milliseconds 1500
    }
    $exported = try { Get-Content -Raw $out | ConvertFrom-Json } catch { $null }
    if (-not $exported -and $dialog) {
        # For the reader of a failure: whether the dialog is still open, and what it holds.
        $still = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
            [System.Windows.Automation.TreeScope]::Children,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32770')))
        $script:notes += "after the answer: dialog open $($null -ne $still), name field '$(if ($still) { [SettingsCheck]::DialogName((Get-DialogNumber $still)) })'"
        $script:notes += "files elsewhere: $(@(Get-ChildItem $elsewhere | ForEach-Object Name) -join ', ')"
        if ($still) { [SettingsCheck]::CancelDialog((Get-DialogNumber $still)) | Out-Null; Start-Sleep -Milliseconds 800 }
    }
    # The dialog shows the name without `.json` where known extensions are hidden, and adds it.
    Test-That "Export$([char]0x2026) offers the theme's file name and writes the theme where the Save dialog says, the refusal gone: offered '$offered', written $($exported.name), note $($null -ne (Get-Text $folderNote))" (
        $offered -in 'Shared', 'Shared.json' -and $exported.name -eq 'Shared' -and $null -ne (Get-Text $folderNote))
    # The imported theme goes again, so the cases after these find the folder as they expect.
    Press "Delete$([char]0x2026) Shared"
    Press 'Move to Recycle Bin'
    # Appearance is marked on Your Themes, and choosing a marked entry opens nothing.
    Open-Page 'General'
    Open-Page 'Appearance'
    Choose 'Theme' 'Default copy'
    Start-Sleep -Milliseconds 600
    # Appearance's own buttons, as Swift's: Export... sends out the theme in use, New Theme adds
    # one and puts it in use. The new theme goes again afterwards.
    Press "Export$([char]0x2026)"
    $dialog = Wait-Dialog
    $offered = if ($dialog) { [SettingsCheck]::DialogName((Get-DialogNumber $dialog)) } else { $null }
    $inUse = Join-Path $elsewhere 'InUse.json'
    if ($dialog) {
        [SettingsCheck]::SetForegroundWindow((Get-DialogNumber $dialog)) | Out-Null
        Start-Sleep -Milliseconds 300
        [System.Windows.Forms.SendKeys]::SendWait(($inUse -replace '[+^%~(){}\[\]]', '{$0}') + '{ENTER}')
        Start-Sleep -Milliseconds 1500
    }
    $sent = try { Get-Content -Raw $inUse | ConvertFrom-Json } catch { $null }
    if (-not $sent) {
        $still = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
            [System.Windows.Automation.TreeScope]::Children,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32770')))
        if ($still) { [SettingsCheck]::CancelDialog((Get-DialogNumber $still)) | Out-Null; Start-Sleep -Milliseconds 800 }
    }
    Test-That "Appearance's Export$([char]0x2026) writes the theme in use where the Save dialog says: offered '$offered', written $($sent.name)" (
        $offered -in 'Default copy', 'Default copy.json' -and $sent.name -eq 'Default copy')
    Press 'New Theme'
    Start-Sleep -Milliseconds 600
    Test-That "Appearance's New Theme adds a theme and puts it in use: theme $((Read-Settings).theme), shown $(Get-Choice 'Theme')" (
        (Read-Settings).theme -eq 'New Theme' -and (Get-Choice 'Theme') -eq 'New Theme')
    Press 'Your Themes, 2'
    Press "Delete$([char]0x2026) New Theme"
    Press 'Move to Recycle Bin'
    Open-Page 'General'
    Open-Page 'Appearance'
    Choose 'Theme' 'Default copy'
    Start-Sleep -Milliseconds 600

    # The widget's size: 200% from the list writes the scale, and the widget shown is drawn anew at
    # once, its row twice as tall; the size the file names by hand stays, being over the new
    # floor. Back at 100% the row is as it was. The list holds every size on offer, and one out of
    # its view is not in the tree: the wheel turns the list until it is.
    function Get-RowHeight {
        $item = [System.Windows.Automation.AutomationElement]::FromHandle((Get-Widget)).FindFirst(
            [System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::ListItem)))
        if ($item) { [int]$item.Current.BoundingRectangle.Height } else { 0 }
    }
    function Choose-Size-Once($item) {
        $element = Find-Element 'Size' ([System.Windows.Automation.ControlType]::ComboBox)
        if ($null -eq $element) { return }
        $element.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern).Expand()
        Start-Sleep -Milliseconds 600
        # Where the list stands: the size in force is in view when it opens.
        $open = Find-Element (Get-Choice 'Size') ([System.Windows.Automation.ControlType]::ListItem)
        if ($null -eq $open) { return }
        $at = $open.Current.BoundingRectangle
        # Down the list towards a larger size, up towards a smaller one.
        $notches = if ([int]$item.TrimEnd('%') -gt [int](Get-Choice 'Size').TrimEnd('%')) { -3 } else { 3 }
        for ($turn = 0; $turn -lt 12; $turn++) {
            $entry = Find-Element $item ([System.Windows.Automation.ControlType]::ListItem)
            if ($entry) {
                $box = $entry.Current.BoundingRectangle
                Send-Click ([int]($box.X + $box.Width / 2)) ([int]($box.Y + $box.Height / 2))
                return
            }
            Send-Wheel ([int]($at.X + $at.Width / 2)) ([int]($at.Y + $at.Height / 2)) $notches
        }
    }
    # The list turned up by the wheel from 200% missed 100% on the first try in two of four runs,
    # the choice left as it was, why not measured: the size is chosen again, up to three times,
    # and each retry noted. What the cases check is what a choice writes and draws, not the
    # list's scrolling.
    function Choose-Size($item) {
        for ($try = 1; $try -le 3; $try++) {
            Choose-Size-Once $item
            Start-Sleep -Milliseconds 400
            if ((Get-Choice 'Size') -eq $item) { return }
            $script:notes += "the size list missed $item on try $try"
            # A list still open is closed before the next try opens it.
            $box = Find-Element 'Size' ([System.Windows.Automation.ControlType]::ComboBox)
            if ($box) {
                $pattern = $box.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
                if ($pattern.Current.ExpandCollapseState -ne 'Collapsed') { $pattern.Collapse() }
            }
            Start-Sleep -Milliseconds 400
        }
    }
    $dpi = [SettingsCheck]::GetDpiForWindow((Get-Widget)) / 96
    $standardRow = Get-RowHeight
    Choose-Size '200%'
    Start-Sleep -Milliseconds 800
    $values = Read-Settings
    $larger = Get-RowHeight
    Test-That "200% from the list writes the scale and the widget's row is drawn twice as tall at once, the size by hand kept: widgetScale $($values.widgetScale), row $standardRow then $larger, size $($values.widgetWidth) by $($values.widgetHeight)" (
        $values.widgetScale -eq 2 -and [Math]::Abs($standardRow - 26 * $dpi) -le 1 -and [Math]::Abs($larger - 52 * $dpi) -le 1 -and
        $values.widgetWidth -eq 400 -and $values.widgetHeight -eq 200 -and (Get-Choice 'Size') -eq '200%')
    Choose-Size '100%'
    Start-Sleep -Milliseconds 800
    Test-That "100% writes the scale back and the row is as it was: widgetScale $((Read-Settings).widgetScale), row $(Get-RowHeight)" (
        (Read-Settings).widgetScale -eq 1 -and [Math]::Abs((Get-RowHeight) - 26 * $dpi) -le 1)
    Open-Page 'General'

    $widget = Get-Widget
    Test-That 'the widget shows the session' ($widget -ne [IntPtr]::Zero)
    $r = New-Object SettingsCheck+RECT
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $scale = [SettingsCheck]::GetDpiForWindow($widget) / 96
    Test-That "the widget opens at the width the file names: $($r.R - $r.L) pixels at scale $scale" ([math]::Abs(($r.R - $r.L) - 400 * $scale) -le 2)

    # The widget's own switch: off hides it and writes `showsWidget`, on brings it back.
    Switch-Over 'Show widget'
    Test-That "Show widget off hides the widget and writes it: showsWidget $((Read-Settings).showsWidget)" (
        (Get-Widget) -eq [IntPtr]::Zero -and (Read-Settings).showsWidget -eq $false)
    Switch-Over 'Show widget'
    Test-That "Show widget on brings it back: showsWidget $((Read-Settings).showsWidget)" (
        (Get-Widget) -ne [IntPtr]::Zero -and (Read-Settings).showsWidget -eq $true)

    # Lock size: written, and the widget's left edge no longer offers to resize.
    $widget = Get-Widget
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    # Off the widget, into its middle, then onto the left edge beside the row: the first move
    # into a window just shown is not always told, and the edge's cursor comes a pixel after the
    # pointer reaches it.
    function Test-Edge {
        Set-Pointer ($r.L - [int](60 * $scale)) ($r.B + [int](60 * $scale))
        Start-Sleep -Milliseconds 300
        Set-Pointer ([int](($r.L + $r.R) / 2)) ([int](($r.T + $r.B) / 2))
        Start-Sleep -Milliseconds 300
        Set-Pointer ($r.L + 2) ($r.T + [int](23 * $scale))
        Start-Sleep -Milliseconds 200
        Set-Pointer ($r.L + 3) ($r.T + [int](23 * $scale))
        Start-Sleep -Milliseconds 400
        [SettingsCheck]::CursorIs(32644)
    }
    Test-That 'unlocked, the widget''s left edge shows the cursor that resizes sideways' (Test-Edge)
    Switch-Over 'Lock size'
    Test-That "Lock size writes lockWidgetSize: $((Read-Settings).lockWidgetSize)" ((Read-Settings).lockWidgetSize -eq $true -and (Get-Switch 'Lock size'))
    Test-That 'locked, the same edge no longer offers to resize' (-not (Test-Edge))
    Switch-Over 'Lock size'
    Switch-Over 'Lock position'
    Test-That "Lock position writes lockWidgetPosition: $((Read-Settings).lockWidgetPosition)" ((Read-Settings).lockWidgetPosition -eq $true)
    Switch-Over 'Show headless runs'
    Test-That "Show headless runs writes showsHeadlessRuns: $((Read-Settings).showsHeadlessRuns)" ((Read-Settings).showsHeadlessRuns -eq $true)

    # The lists, with a real click on the open list's entry, wheeled into view first.
    Show-Element 'Read transcripts' ([System.Windows.Automation.ControlType]::ComboBox) -5 | Out-Null
    Choose 'Closed sessions' 'Keep until dismissed'
    Test-That "Closed sessions writes the retention: $((Read-Settings).closedSessionRetentionSeconds), shown $(Get-Choice 'Closed sessions')" (
        (Read-Settings).closedSessionRetentionSeconds -eq 0 -and (Get-Choice 'Closed sessions') -eq 'Keep until dismissed')
    $before = Get-Text 'Nothing to read'
    Choose 'Read transcripts' 'Off'
    $after = Get-Text 'Not reading'
    Test-That "Read transcripts off writes 0 and the app stops reading: $before -> $after" (
        (Read-Settings).transcriptPollIntervalSeconds -eq 0 -and $before -and $after)

    # The resets, at the top of the page again.
    Show-Element 'Reset Size' ([System.Windows.Automation.ControlType]::Button) 5 | Out-Null
    # On a widget that is switched off a reset shows it and switches it on.
    Switch-Over 'Show widget'
    $off = (Get-Widget) -eq [IntPtr]::Zero
    Press 'Reset Position'
    Start-Sleep -Milliseconds 800
    $widget = Get-Widget
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $work = [SettingsCheck]::PrimaryWork()
    $values = Read-Settings
    Test-That "Reset Position shows a hidden widget in the middle: hidden $off, at $($r.L),$($r.T) to $($r.R),$($r.B), showsWidget $($values.showsWidget)" (
        $off -and $widget -ne [IntPtr]::Zero -and $values.showsWidget -eq $true -and (Get-Switch 'Show widget') -and
        [math]::Abs(($r.L + $r.R) / 2 - ($work.L + $work.R) / 2) -le 2 -and [math]::Abs(($r.T + $r.B) / 2 - ($work.T + $work.B) / 2) -le 2)
    Press 'Reset Size'
    Start-Sleep -Milliseconds 500
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $values = Read-Settings
    Test-That "Reset Size returns the standard width and the height following the rows: $($r.R - $r.L) pixels, follows $($values.widgetSizeFollowsSessions)" (
        [math]::Abs(($r.R - $r.L) - 380 * $scale) -le 2 -and $values.widgetSizeFollowsSessions -eq $true)
    Press 'Reset Position'
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $values = Read-Settings
    # Read again: the sandbox's screen grows when somebody enlarges its window during the run.
    $work = [SettingsCheck]::PrimaryWork()
    $middle = [int](($work.L + $work.R) / 2)
    Test-That "Reset Position centres the widget on the main screen and writes the place: at $($r.L),$($r.T), written $($values.widgetOriginX),$($values.widgetOriginY)" (
        [math]::Abs(($r.L + $r.R) / 2 - $middle) -le 2 -and $values.widgetOriginX -eq $r.L -and $values.widgetOriginY -eq $r.T)
    Switch-Over 'Show widget'
    $off = (Get-Widget) -eq [IntPtr]::Zero
    Press 'Reset Size'
    Start-Sleep -Milliseconds 800
    $widget = Get-Widget
    Test-That "Reset Size shows a hidden widget: hidden $off, showsWidget $((Read-Settings).showsWidget)" (
        $off -and $widget -ne [IntPtr]::Zero -and (Read-Settings).showsWidget -eq $true)

    # A new size resizes the widget shown, now that its height follows the rows: at 200% the
    # standard width meets the floor of 400 and the height of the rows doubles, while the strip
    # with the buttons grows from 28 to 47 (`Style::navigation_height`); back at 100% the widget is
    # as it was. The file keeps the width Reset Size wrote; only the scale is written.
    Open-Page 'Appearance'
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $standard = @(($r.R - $r.L), ($r.B - $r.T))
    Choose-Size '200%'
    Start-Sleep -Milliseconds 800
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $grown = @(($r.R - $r.L), ($r.B - $r.T))
    $values = Read-Settings
    Test-That "at 200% the following widget is drawn 400 wide, its rows twice as high at once: $($standard -join ' by ') then $($grown -join ' by '), widgetWidth $($values.widgetWidth)" (
        [math]::Abs($grown[0] - 400 * $scale) -le 2 -and [math]::Abs($grown[1] - (2 * $standard[1] - 9 * $scale)) -le 2 -and
        $values.widgetWidth -eq 380 -and $values.widgetSizeFollowsSessions -eq $true)
    Choose-Size '100%'
    Start-Sleep -Milliseconds 800
    [SettingsCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    Test-That "at 100% again the widget is as it was: $($r.R - $r.L) by $($r.B - $r.T)" (
        [math]::Abs(($r.R - $r.L) - $standard[0]) -le 1 -and [math]::Abs(($r.B - $r.T) - $standard[1]) -le 1)
    Open-Page 'General'

    # A file that does not read is moved aside under a name of its moment, and a new one is
    # written from the settings in force, as Swift does; the window says where the old one went.
    $junk = 'not a settings file'
    $keptName = '^settings\.json\.unreadable-\d{4}-\d\d-\d\dT\d\d-\d\d-\d\dZ-[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$'
    function Get-Kept { @(Get-ChildItem $appFolder -Filter 'settings.json.unreadable-*' | Sort-Object Name) }
    # Every setting but the one switched below, as one text.
    function Get-Others {
        $values = Read-Settings
        ($values.PSObject.Properties | Where-Object Name -ne 'lockWidgetPosition' | Sort-Object Name |
            ForEach-Object { "$($_.Name)=$($_.Value | ConvertTo-Json -Compress -Depth 5)" }) -join ';'
    }
    $others = Get-Others
    [IO.File]::WriteAllText($file, $junk, (New-Object System.Text.UTF8Encoding $false))
    $wasLocked = Get-Switch 'Lock position'
    Switch-Over 'Lock position'
    $kept = Get-Kept
    $note = Get-Text 'The settings file could not be read'
    Test-That "an unreadable file is moved aside and a new one written: kept $($kept.Name), new $((Get-Content -Raw $file) -replace '\s+', ' '), switch $(Get-Switch 'Lock position'), said $($note -ne $null)" (
        $kept.Count -eq 1 -and $kept[0].Name -match $keptName -and
        (Get-Content -Raw $kept[0].FullName) -eq $junk -and $wasLocked -and
        (Read-Settings).lockWidgetPosition -eq $false -and (Get-Switch 'Lock position') -eq $false -and
        $note -ne $null -and $note.Contains($kept[0].Name))
    Test-That "and every other setting is in the new file as it was: $((Get-Others).Length) characters, theme $((Read-Settings).theme)" (
        $others.Length -gt 200 -and (Get-Others) -eq $others -and (Read-Settings).theme -eq 'Default copy')
    # The note under the page title, for a person to see how the long name wraps.
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-kept.png'))
    # Coming to a page that reads the file again is enough: the file is moved aside, the settings
    # in force are written, and the theme in use is still the person's own.
    [IO.File]::WriteAllText($file, $junk, (New-Object System.Text.UTF8Encoding $false))
    Open-Page 'Waiting Beacon'
    Test-That "with an unreadable file a page opened moves it aside and keeps every setting: kept $((Get-Kept).Count), theme $((Read-Settings).theme)" (
        (Get-Kept).Count -eq 2 -and (Get-Others) -eq $others)
    # A change to the theme does the same by itself, and goes into the theme in use.
    [IO.File]::WriteAllText($file, $junk, (New-Object System.Text.UTF8Encoding $false))
    $ring = Find-Element 'Ring diameter' ([System.Windows.Automation.ControlType]::Slider)
    if ($ring) { $ring.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(26) }
    Start-Sleep -Milliseconds 800
    Test-That "with an unreadable file a change to the theme moves it aside and changes the theme in use: kept $((Get-Kept).Count), files $(Get-Themes), theme $((Read-Settings).theme), ring $((Read-Theme).timing.dot.ringDiameter)" (
        (Get-Kept).Count -eq 3 -and (Get-Themes) -eq 'Default copy.json' -and
        (Get-Others) -eq $others -and (Read-Theme).timing.dot.ringDiameter -eq 26)
    # A file that cannot be moved, held open by another program, is left as it is: nothing is
    # written over it, a switch goes back, and a change to the theme says why.
    [IO.File]::WriteAllText($file, $junk, (New-Object System.Text.UTF8Encoding $false))
    $held = [IO.File]::Open($file, 'Open', 'Read', 'Read')
    try {
        $ring = Find-Element 'Ring diameter' ([System.Windows.Automation.ControlType]::Slider)
        if ($ring) { $ring.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).SetValue(30) }
        Start-Sleep -Milliseconds 800
        $ringNow = (Read-Theme).timing.dot.ringDiameter
        Test-That "with a file that cannot be moved a change to the theme writes nothing and says why: kept $((Get-Kept).Count), files $(Get-Themes), ring $ringNow, said $((Get-Text 'The settings file is not') -ne $null)" (
            (Get-Kept).Count -eq 3 -and (Get-Themes) -eq 'Default copy.json' -and
            $ringNow -eq 26 -and (Get-Text 'The settings file is not') -ne $null)
        Open-Page 'General'
        $wasLocked = Get-Switch 'Lock position'
        Switch-Over 'Lock position'
        Test-That "with a file that cannot be moved a switch writes nothing and goes back: kept $((Get-Kept).Count), switch $wasLocked -> $(Get-Switch 'Lock position')" (
            (Get-Kept).Count -eq 3 -and (Get-Switch 'Lock position') -eq $wasLocked)
        Test-That 'and the window says that changes are not kept' (
            (Get-Text 'The settings file cannot be opened or written, so changes are not kept.') -ne $null)
    }
    finally { $held.Close() }
    Test-That "the file held open is still the one written by hand: $((Get-Content -Raw $file).Trim())" (
        (Get-Content -Raw $file).Trim() -eq $junk)
    # Closed by the other program, the file can be moved: the settings come back into it, and the
    # window stops saying that changes are not kept.
    Open-Page 'Waiting Beacon'
    Open-Page 'General'
    Test-That "once it can be moved the settings in force are written: kept $((Get-Kept).Count), theme $((Read-Settings).theme)" (
        (Get-Kept).Count -eq 4 -and (Get-Others) -eq $others -and
        (Get-Text 'The settings file cannot be opened or written') -eq $null)

    # The shortcut. A debug build has none until one is recorded; the recorder takes the keys
    # the keyboard says are down, writes them, and the combination then shows and hides the
    # widget from anywhere. Keys are sent to the window in front: this one.
    [IO.File]::WriteAllText($file, '{}', (New-Object System.Text.UTF8Encoding $false))
    Open-Page 'General'
    Add-Type -AssemblyName System.Windows.Forms
    # Virtual keys, not SendKeys' text: SendKeys looks a letter up in the layout the machine types
    # in, and on a Russian one there is no 'k' to press.
    function Send-Combination([byte[]] $keys) {
        [SettingsCheck]::SetForegroundWindow($settings) | Out-Null
        [SettingsCheck]::Keys($keys)
        Start-Sleep -Milliseconds 800
    }
    $controlShiftK = [byte[]](0x11, 0x10, 0x4B)
    function Get-Recorder($shown) {
        Find-Element "Show and hide widget, $shown" ([System.Windows.Automation.ControlType]::Button)
    }
    # A real click, as a person starts the recorder: it brings the window forward and gives the
    # field the keyboard, which a program's Invoke does not do for keys sent afterwards.
    function Start-Recording($shown) {
        $recorder = Get-Recorder $shown
        if ($recorder) {
            $box = $recorder.Current.BoundingRectangle
            Send-Click ([int]($box.X + $box.Width / 2)) ([int]($box.Y + $box.Height / 2))
        }
    }
    Test-That "with no shortcut in the file a debug build has none: $(Get-Text 'No shortcut')" (
        (Get-Recorder 'Click to record') -and (Get-Text 'No shortcut.') -and
        -not (Find-Element 'Clear' ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled)
    Start-Recording 'Click to record'
    Test-That "listening, the recorder asks for a combination and the note says what one may be" (
        (Get-Recorder "Press a combination$([char]0x2026)") -and (Get-Text 'A function key but F12 works alone.'))
    Send-Combination ([byte[]](0x11, 0xBC))
    Test-That "a punctuation key is refused and the recorder keeps listening: $((Read-Settings).toggleWidgetVirtualKeyShortcut)" (
        $null -eq (Read-Settings).toggleWidgetVirtualKeyShortcut -and (Get-Recorder "Press a combination$([char]0x2026)") -and
        (Get-Text 'A function key but F12 works alone.'))
    Send-Combination $controlShiftK
    Test-That "Ctrl+Shift+K is recorded and written: $((Read-Settings).toggleWidgetVirtualKeyShortcut), $(Get-Text 'Ctrl+Shift+K')" (
        (Read-Settings).toggleWidgetVirtualKeyShortcut -eq 'ctrl+shift+K' -and (Get-Recorder 'Ctrl+Shift+K') -and
        (Get-Text 'Ctrl+Shift+K shows and hides the widget from any application.'))
    $before = (Get-Widget) -ne [IntPtr]::Zero
    Send-Combination $controlShiftK
    $pressed = (Get-Widget) -ne [IntPtr]::Zero
    Send-Combination $controlShiftK
    $again = (Get-Widget) -ne [IntPtr]::Zero
    Test-That "the combination hides the widget and shows it again: $before, $pressed, $again, showsWidget $((Read-Settings).showsWidget)" (
        $before -and -not $pressed -and $again -and (Read-Settings).showsWidget -eq $true)
    Start-Recording 'Ctrl+Shift+K'
    Send-Combination ([byte[]](0x1B))
    Test-That "Escape stops listening and keeps the shortcut: $((Read-Settings).toggleWidgetVirtualKeyShortcut)" (
        (Read-Settings).toggleWidgetVirtualKeyShortcut -eq 'ctrl+shift+K' -and (Get-Recorder 'Ctrl+Shift+K'))
    # The sidebar's edge under a hand: 60 points to the right, then further left than it goes.
    function Move-Edge([int]$by) {
        $box = (Find-Element 'General' ([System.Windows.Automation.ControlType]::ListItem)).Current.BoundingRectangle
        $x = [int]($box.Right + 10); $y = [int]($box.Y + 400)
        Set-Pointer $x $y
        Start-Sleep -Milliseconds 300
        [SettingsCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        foreach ($step in 1..10) { Set-Pointer ([int]($x + $by * $step / 10)) $y; Start-Sleep -Milliseconds 40 }
        [SettingsCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 600
        [int](Find-Element 'General' ([System.Windows.Automation.ControlType]::ListItem)).Current.BoundingRectangle.Width
    }
    $widths = @([int](Find-Element 'General' ([System.Windows.Automation.ControlType]::ListItem)).Current.BoundingRectangle.Width, (Move-Edge 60), (Move-Edge -200))
    Test-That "the sidebar's edge follows a drag and stops at 160 points: $($widths -join ', ')" (
        $widths[1] -eq $widths[0] + 60 -and $widths[2] -eq $widths[0] - 45)
    # The other tab ends a recording as another page does: the shortcut works again at once.
    Start-Recording 'Ctrl+Shift+K'
    $asked = $null -ne (Get-Recorder "Press a combination$([char]0x2026)")
    Open-Tab 'Projects & Recent'
    $other = "$(Get-Tab $settings), $(Get-Title)"
    Send-Combination $controlShiftK
    $hidden = (Get-Widget) -eq [IntPtr]::Zero
    Send-Combination $controlShiftK
    Open-Tab 'Settings'
    Test-That "the other tab ends a recording, and the settings come back on their page: $asked, $other, $hidden, $(Get-Title)" (
        $asked -and $other -eq 'Projects & Recent, Projects & Recent' -and $hidden -and (Get-Widget) -ne [IntPtr]::Zero -and
        (Get-Title) -eq 'General' -and (Get-Marked) -eq 'General' -and (Get-Recorder 'Ctrl+Shift+K'))
    $clear = Find-Element 'Clear' ([System.Windows.Automation.ControlType]::Button)
    if ($clear -and $clear.Current.IsEnabled) { Press 'Clear' }
    Test-That "Clear writes no shortcut and the note says so: '$((Read-Settings).toggleWidgetVirtualKeyShortcut)'" (
        (Read-Settings).toggleWidgetVirtualKeyShortcut -eq '' -and (Get-Recorder 'Click to record') -and
        (Get-Text 'No shortcut.'))
    $before = (Get-Widget) -ne [IntPtr]::Zero
    Send-Combination $controlShiftK
    Test-That 'cleared, the combination no longer reaches the widget' ($before -and (Get-Widget) -ne [IntPtr]::Zero)

    # Diagnostics (`ui/event_log_window.slint`): its one row opens the event log's window, which
    # holds the line the app wrote when it began to listen, and puts it away again. The file in
    # the support folder holds the same line.
    Open-Page 'Diagnostics'
    Test-That "Diagnostics has its row, its button and its note: $(Get-Title)" (
        (Get-Title) -eq 'Diagnostics' -and (Get-Text 'Event log') -and
        (Find-Element 'Show Event Log' ([System.Windows.Automation.ControlType]::Button)) -and
        (Get-Text 'Every hook event Agent Watch receives, as it arrives.'))
    Press 'Show Event Log'
    $log = [SettingsCheck]::Titled($process.Id, 'Agent Watch Event Debug')
    $logged = ''
    if ($log -ne [IntPtr]::Zero) {
        foreach ($element in [System.Windows.Automation.AutomationElement]::FromHandle($log).FindAll(
                [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
            $value = $null
            if ($element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
                $logged += $value.Current.Value
            }
        }
        [SettingsCheck]::Shot($log, ($Picture -replace '\.png$', '-event-log.png'))
    }
    Test-That "Show Event Log opens the log's window with the line of the listener: '$($logged.Trim())'" (
        $log -ne [IntPtr]::Zero -and $logged -match '(?m)^\d\d:\d\d:\d\d  Listening for local hook events')
    Test-That 'the button then says Hide Event Log' (
        Find-Element 'Hide Event Log' ([System.Windows.Automation.ControlType]::Button))
    Press 'Hide Event Log'
    Test-That 'Hide Event Log puts the window away and the button says Show again' (
        [SettingsCheck]::Titled($process.Id, 'Agent Watch Event Debug') -eq [IntPtr]::Zero -and
        (Find-Element 'Show Event Log' ([System.Windows.Automation.ControlType]::Button)))
    $logFile = Join-Path $appFolder 'event-debug.log'
    Test-That 'the support folder keeps the log in event-debug.log' (
        (Test-Path $logFile) -and (Get-Content -Raw $logFile) -match 'Listening for local hook events')

    # Tooling (`ui/tooling_page.slint`): with nothing connected the visit starts the guide. Codex
    # is connected through it into the home the copy was given, and reports from there.
    Open-Page 'Tooling'
    $arrow = [char]0x2192; $half = [char]0x25D1; $tick = [char]0x2713; $dot = [char]0xB7
    $continueName = "Continue $arrow"
    $codexHooks = Join-Path $support '.codex\hooks.json'
    Test-That "with nothing connected, Tooling opens on the guide's first step: $(Get-Title)" (
        (Get-Title) -eq 'Tooling' -and (Get-Text 'One place to see who needs you') -and
        (Find-Element 'Set Up Claude Code' ([System.Windows.Automation.ControlType]::Button)) -and
        (Find-Element 'Set Up Codex' ([System.Windows.Automation.ControlType]::Button)) -and
        (Get-Text "$([char]0x25CB) Not found in common locations") -and -not (Test-Path $codexHooks))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-tooling-guide.png'))
    Press 'Set Up Codex'
    $continue = Find-Element $continueName ([System.Windows.Automation.ControlType]::Button)
    Test-That 'Set Up Codex goes to its connection, and Continue waits for it' (
        (Get-Text 'Hooks send small local signals') -and (Get-Text 'Writes ') -and
        (Find-Element 'Install Connection' ([System.Windows.Automation.ControlType]::Button)) -and
        $continue -and -not $continue.Current.IsEnabled)
    Press 'Install Connection'
    $written = if (Test-Path $codexHooks) { Get-Content -Raw $codexHooks } else { '' }
    $continue = Find-Element $continueName ([System.Windows.Automation.ControlType]::Button)
    Test-That "Install Connection writes Codex's hooks against the sender beside the app, and Continue opens" (
        $written.Contains((Split-Path $Sender -Leaf)) -and $written.Contains('SessionStart') -and
        (Get-Text "$half Connection installed") -and $continue -and $continue.Current.IsEnabled)
    Press $continueName
    Test-That 'Continue asks to try the agent and waits for its signal' (
        (Get-Text 'Try your first session') -and (Get-Text 'Open Codex and accept its trust prompts') -and
        (Get-Text 'Waiting for a signal') -and (Get-Text "Working $arrow Needs you $arrow Done"))
    # Codex is asked to trust the hooks (ADR-0067) through the stand-in: the question first, and
    # nothing written before its yes.
    $trustName = "Trust in Codex$([char]0x2026)"
    $trustedFile = Join-Path $support '.codex\trusted'
    $trustedText = 'Codex trusts these hooks'
    Press $trustName
    $asked = Wait-Text 'Report the session to the widget: '
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-codex-trust.png'))
    Test-That "$trustName lists the hooks and their program before Codex writes anything" (
        $asked -and $asked.Contains((Split-Path $Sender -Leaf)) -and
        $asked.Contains('SessionStart') -and $asked.Contains('SubagentStop') -and
        -not (Test-Path $trustedFile))
    Press 'Cancel'
    Test-That 'Cancel leaves the hooks untrusted' (
        -not (Get-Text 'Report the session') -and -not (Test-Path $trustedFile) -and
        (Find-Element $trustName ([System.Windows.Automation.ControlType]::Button)))
    Press $trustName
    # The person looks at the chats before Codex has answered: the question waits for them.
    Open-Tab 'Projects & Recent'
    Start-Sleep -Seconds 4
    $elsewhere = Get-Text 'Report the session to the widget'
    Open-Tab 'Settings'
    Test-That "Codex's answer waits on the settings while the other tab is open" (
        -not $elsewhere -and (Wait-Text 'Report the session to the widget') -and
        (Get-Text 'Open Codex and accept its trust prompts'))
    Press 'Trust Hooks'
    $said = Wait-Text $trustedText
    $trusted = if (Test-Path $trustedFile) { @(Get-Content $trustedFile) } else { @() }
    Test-That "Trust Hooks has Codex trust the $($trusted.Count) hooks, and the guide says so" (
        $said -and $trusted.Count -eq 11 -and
        -not (Find-Element $trustName ([System.Windows.Automation.ControlType]::Button)))
    # The sender passes on a Codex thread a person started: one its index names, as Codex names
    # a thread in its first turn.
    [IO.File]::AppendAllText((Join-Path $support '.codex\session_index.jsonl'),
        "{`"id`":`"55555555-5555-4555-8555-555555555555`",`"thread_name`":`"Try Codex`"}`n",
        (New-Object System.Text.UTF8Encoding $false))
    Send-Hook 'Stop' "{`"session_id`":`"55555555-5555-4555-8555-555555555555`",`"cwd`":`"C:\\work\\tooling`",`"hook_event_name`":`"Stop`"}" 'codex'
    Start-Sleep -Milliseconds 1500
    Test-That "Codex's first event moves the guide on by itself" (
        (Get-Text "$tick Your agent has reported") -and (Find-Element 'Done' ([System.Windows.Automation.ControlType]::Button)))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-tooling-ready.png'))
    Press 'Done'
    $heard = Join-Path $appFolder 'agents-heard.json'
    Test-That "Done leaves for the overview, with Codex's section and its Remove, and the heard file says so" (
        (Get-Text 'Step-by-step setup') -and (Get-Text "Installed $dot events are arriving") -and
        (Find-Element 'Remove' ([System.Windows.Automation.ControlType]::Button)) -and
        (Test-Path $heard) -and (Get-Content -Raw $heard) -match '"codex"')
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-tooling.png'))
    # A picture of what stands under both agents, out of view.
    $page = [System.Windows.Automation.AutomationElement]::FromHandle($settings).Current.BoundingRectangle
    Send-Wheel ([int]($page.X + 330)) ([int]($page.Y + $page.Height / 2)) -20
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-tooling-end.png'))
    Show-Element 'Step-by-step setup' ([System.Windows.Automation.ControlType]::Text) 10 | Out-Null
    Press 'Remove'
    $left = if (Test-Path $codexHooks) { [IO.File]::ReadAllText($codexHooks) } else { '' }
    Test-That "Remove takes Agent Watch's entries out of Codex's file again" (
        -not $left.Contains((Split-Path $Sender -Leaf)) -and
        (Find-Element 'Install' ([System.Windows.Automation.ControlType]::Button)))

    # Codex trusts a hook by its place in the file: with somebody else's group after ours in every
    # event, Remove and Install put ours back where it was. Claude's own Install stands above.
    function Press-Codex($name) {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($settings)
        $buttons = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::NameProperty, $name))) |
            Where-Object { $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button } |
            Sort-Object { $_.Current.BoundingRectangle.Y })
        if ($buttons.Count -eq 0) { $script:notes += "no button '$name' in view"; return }
        $buttons[-1].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
        Start-Sleep -Milliseconds 800
    }
    # For each event, which program's entry each of its groups holds.
    function Get-HookPlaces {
        $hooks = (Get-Content -Raw $codexHooks | ConvertFrom-Json).hooks
        ($hooks.PSObject.Properties | Sort-Object Name | ForEach-Object {
            $places = foreach ($group in $_.Value) {
                $text = ConvertTo-Json $group -Depth 10
                if ($text.Contains((Split-Path $Sender -Leaf))) { 'ours' } elseif ($text.Contains('somebody-else')) { 'theirs' } else { 'empty' }
            }
            "$($_.Name)=$($places -join '+')"
        }) -join ' '
    }
    Press-Codex 'Install'
    # The sandbox's account has a Russian name, which Get-Content would misread.
    $document = [IO.File]::ReadAllText($codexHooks) | ConvertFrom-Json
    foreach ($event in $document.hooks.PSObject.Properties) {
        $event.Value = @($event.Value) + ('{"hooks":[{"type":"command","command":"somebody-else"}]}' | ConvertFrom-Json)
    }
    [IO.File]::WriteAllText($codexHooks, (ConvertTo-Json $document -Depth 20), (New-Object System.Text.UTF8Encoding $false))
    $before = Get-HookPlaces
    Press-Codex 'Remove'
    $between = Get-HookPlaces
    Press-Codex 'Install'
    $after = Get-HookPlaces
    Test-That "Install after Remove puts Codex's hooks back in their places before somebody else's: $before; $between; $after" (
        $before.Contains('ours+theirs') -and $between.Contains('empty+theirs') -and -not $between.Contains('ours') -and $after -eq $before)

    # Which of an agent's programs is started: a list only when there is more than one.
    $listName = 'Program to start'
    $firstCodex = Join-Path $standInFolder 'codex.cmd'
    $otherCodex = Join-Path $support '.local\bin\codex.cmd'
    $combo = [System.Windows.Automation.ControlType]::ComboBox
    $offered = Show-Element $listName $combo -5
    Test-That 'with one Codex on the machine there is no list of programs' ($null -eq $offered)
    New-Item -ItemType Directory -Force (Split-Path $otherCodex -Parent) | Out-Null
    Copy-Item $firstCodex $otherCodex
    Open-Page 'General'
    Open-Page 'Tooling'
    $offered = Show-Element $listName $combo -5
    Test-That "with a second one the list stands in Codex's section, on the first of the search path: $(if ($offered) { Get-Choice $listName })" (
        $offered -and (Get-Choice $listName) -eq $firstCodex -and (Get-Text 'Agent Watch starts it for Trust in Codex'))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-tooling-programs.png'))
    Choose $listName $otherCodex
    Test-That "a choice is written and shown: $((Read-Settings).codexProgram)" (
        (Read-Settings).codexProgram -eq $otherCodex -and (Get-Choice $listName) -eq $otherCodex)
    Remove-Item $otherCodex
    Open-Page 'General'
    Open-Page 'Tooling'
    Show-Element $listName $combo -5 | Out-Null
    Test-That "a chosen program that is gone is named, and what is started instead: $(Get-Choice $listName)" (
        (Get-Choice $listName).StartsWith($otherCodex) -and (Get-Choice $listName).EndsWith('not available') -and
        (Get-Text "The chosen program is not available now. Agent Watch uses $firstCodex") -and
        (Read-Settings).codexProgram -eq $otherCodex)
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-tooling-program-gone.png'))
    Choose $listName $firstCodex
    Test-That "the program that is there can be chosen in its place, and the list goes: $((Read-Settings).codexProgram)" (
        (Read-Settings).codexProgram -eq $firstCodex -and $null -eq (Find-Element $listName $combo))

    # The agents' desktop apps are updated while Agent Watch runs. In Windows Sandbox only: the
    # packages are registered for the account, under Codex's own name. No agent is started: the
    # desktop Codex is a program that notes its folder and hands over to the stand-in.
    if ($env:USERNAME -eq 'WDAGUtilityAccount') {
        $utf8 = New-Object System.Text.UTF8Encoding $false
        $builds = Join-Path $support 'builds'
        New-Item -ItemType Directory -Force $builds | Out-Null
        $build = Join-Path $builds 'program.exe'
        Add-Type -OutputType ConsoleApplication -OutputAssembly $build -TypeDefinition @"
using System; using System.Diagnostics; using System.IO; using System.Reflection;
static class Program {
    static int Main() {
        string home = Environment.GetEnvironmentVariable("CODEX_HOME");
        if (String.IsNullOrEmpty(home)) { return 0; }
        string folder = Path.GetFileName(Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location));
        File.AppendAllText(Path.Combine(home, "started"), folder + "\n");
        ProcessStartInfo start = new ProcessStartInfo("powershell.exe",
            "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"" + @"$standIn" + "\"");
        start.UseShellExecute = false;
        using (Process server = Process.Start(start)) { server.WaitForExit(); return server.ExitCode; }
    }
}
"@
        # A registered folder stands for an installed package, which Windows allows in developer mode.
        $unlock = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock'
        New-Item -Force $unlock | Out-Null
        Set-ItemProperty $unlock AllowDevelopmentWithoutDevLicense 1 -Type DWord
        # Gives the package's folder. $written is the date of the build it brings.
        function Install-StandIn($name, $publisher, $version, $written) {
            $folder = Join-Path $builds "$name-$version"
            $program = Join-Path $folder 'app\resources\codex.exe'
            New-Item -ItemType Directory -Force (Split-Path $program -Parent) | Out-Null
            Copy-Item $build $program
            (Get-Item $program).LastWriteTime = $written
            [IO.File]::WriteAllBytes((Join-Path $folder 'logo.png'), [Convert]::FromBase64String(
                'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='))
            $manifest = Join-Path $folder 'AppxManifest.xml'
            [IO.File]::WriteAllText($manifest, @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
  <Identity Name="$name" Publisher="$publisher" Version="$version" ProcessorArchitecture="x64" />
  <Properties><DisplayName>Stand-in</DisplayName><PublisherDisplayName>Agent Watch</PublisherDisplayName><Logo>logo.png</Logo></Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.22621.0" /></Dependencies>
  <Resources><Resource Language="en-us" /></Resources>
  <Applications><Application Id="App" Executable="app\resources\codex.exe" EntryPoint="Windows.FullTrustApplication">
    <uap:VisualElements DisplayName="Stand-in" Description="Stand-in" BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png" />
  </Application></Applications>
  <Capabilities><rescap:Capability Name="runFullTrust" /></Capabilities>
</Package>
"@, $utf8)
            Add-AppxPackage -Register $manifest
            $folder
        }
        # The folder of the Codex that a press of Trust in Codex starts. Its question is left.
        $startedFile = Join-Path $support '.codex\started'
        function Get-Started {
            if (Test-Path $startedFile) { Remove-Item $startedFile }
            Show-Element $trustName ([System.Windows.Automation.ControlType]::Button) 5 | Out-Null
            Press $trustName
            if (-not (Wait-Text 'Report the session to the widget')) { $script:notes += 'Codex did not answer' }
            Press 'Cancel'
            if (Test-Path $startedFile) { (Get-Content $startedFile) -join '+' } else { 'none' }
        }
        function Copy-Build($from, $to) {
            New-Item -ItemType Directory -Force $to | Out-Null
            Copy-Item (Join-Path $from 'app\resources\codex.exe') $to
        }
        # The hooks the stand-in has been told to trust, put aside so that it asks again.
        Move-Item $trustedFile "$trustedFile.aside"
        $publisher = 'CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B'
        $copies = Join-Path $localProfile 'OpenAI\Codex\bin'
        $old = Install-StandIn 'OpenAI.Codex' $publisher '1.0.0.0' (Get-Date).AddHours(-1)
        Copy-Build $old (Join-Path $copies '0ld')
        Open-Page 'General'
        Open-Page 'Tooling'
        Show-Element $listName $combo -5 | Out-Null
        Choose $listName 'Desktop app'
        $began = Get-Started
        Test-That "the desktop app's Codex is kept as a word and started: $((Read-Settings).codexProgram), $began" (
            (Read-Settings).codexProgram -eq 'desktop' -and $began -eq '0ld')
        # The update brings a build of an earlier date, and is caught in the middle of the copy.
        $new = Install-StandIn 'OpenAI.Codex' $publisher '2.0.0.0' (Get-Date).AddDays(-2)
        $staging = Join-Path $copies '.staging-0new-aBcDeF'
        New-Item -ItemType Directory -Force $staging | Out-Null
        [IO.File]::WriteAllBytes((Join-Path $staging 'codex.exe'), [byte[]](0x4D, 0x5A))
        $began = Get-Started
        Test-That "while the new Codex is being unpacked the old one is started: $began" ($began -eq '0ld')
        Copy-Build $new $staging
        Rename-Item $staging '0new'
        $began = Get-Started
        Test-That "the unpacked one is started at once, though the old one is there and dated later: $began" ($began -eq '0new')
        Remove-Item (Join-Path $copies '0ld\codex.exe')
        Open-Page 'General'
        Open-Page 'Tooling'
        Show-Element $listName $combo -5 | Out-Null
        Test-That "the choice outlives the update: $((Read-Settings).codexProgram), $(Get-Choice $listName)" (
            (Read-Settings).codexProgram -eq 'desktop' -and (Get-Choice $listName) -eq 'Desktop app')
        Get-AppxPackage OpenAI.Codex | Remove-AppxPackage
        Open-Page 'General'
        Open-Page 'Tooling'
        Show-Element $listName $combo -5 | Out-Null
        Test-That "without the desktop app its choice is named as gone: $(Get-Choice $listName)" (
            (Get-Choice $listName).StartsWith('Desktop app') -and (Get-Choice $listName).EndsWith('not available') -and
            (Read-Settings).codexProgram -eq 'desktop')
        Choose $listName $firstCodex
        if (Test-Path $trustedFile) { Remove-Item $trustedFile }
        Move-Item "$trustedFile.aside" $trustedFile

        # Claude's program names its version, and a file beside it says that it is whole.
        Install-StandIn 'AgentWatch.Claude' 'CN=AgentWatch' '1.0.0.0' (Get-Date) | Out-Null
        $family = (Get-AppxPackage AgentWatch.Claude).PackageFamilyName
        $versions = Join-Path $localProfile "Claude-Data\$family\claude-code"
        $otherClaude = Join-Path $support '.local\bin\claude.exe'
        function Add-Claude($version) {
            $folder = Join-Path $versions "$version\hash"
            New-Item -ItemType Directory -Force $folder | Out-Null
            Copy-Item $build (Join-Path $folder 'claude.exe')
            $folder
        }
        function Get-ClaudeChoice {
            Open-Page 'General'
            Open-Page 'Tooling'
            if (Show-Element $listName $combo 5) { Get-Choice $listName } else { 'no list' }
        }
        Copy-Item $build $otherClaude
        [IO.File]::WriteAllText((Join-Path (Add-Claude '2.1.99') '.verified'), '')
        $first = Get-ClaudeChoice
        $next = Add-Claude '2.1.100'
        $during = Get-ClaudeChoice
        [IO.File]::WriteAllText((Join-Path $next '.verified'), '')
        $then = Get-ClaudeChoice
        Test-That "an update of the desktop app's Claude is followed once it is whole: $first; $during; $then" (
            $first.EndsWith('2.1.99') -and $during -eq $first -and $then.EndsWith('2.1.100'))
        [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-tooling-updated.png'))
        Remove-Item $otherClaude
        Get-AppxPackage AgentWatch.Claude | Remove-AppxPackage
        Open-Page 'General'
        Open-Page 'Tooling'
        Show-Element $listName $combo -5 | Out-Null
    }
    Press-Codex 'Remove'
    [IO.File]::WriteAllText($codexHooks, $left, (New-Object System.Text.UTF8Encoding $false))

    # Git Protection: the switch, the hook in each agent profile, and a rule of the operation shown.
    $ellipsis = [char]0x2026
    $rulesFile = Join-Path $appFolder 'git-branch-types.json'
    $claudeProfile = Join-Path $support '.claude\settings.json'
    $executorLeaf = 'agent-watch-git.exe'
    function Read-Rules { if (Test-Path $rulesFile) { Get-Content -Raw $rulesFile | ConvertFrom-Json } else { $null } }
    Open-Page 'Git Protection'
    Test-That 'Git Protection opens with its switch on and both profiles without the hook' (
        (Get-Title) -eq 'Git Protection' -and (Get-Switch 'Protect Git commands') -and
        -not (Get-Switch 'Accept confirmations typed by other programs') -and
        (Get-Text 'Checks Git commands from connected agent profiles') -and
        (Find-Element "Install$ellipsis" ([System.Windows.Automation.ControlType]::Button)))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-git.png'))
    Press "Install$ellipsis"
    $written = if (Test-Path $claudeProfile) { Get-Content -Raw $claudeProfile } else { '' }
    Test-That "Install$ellipsis writes the executor beside the app into Claude's settings.json, and the row says so" (
        $written.Contains($executorLeaf) -and $written.Contains('PreToolUse') -and
        (Get-Text 'Open a new Claude Code chat to load the installed hook'))
    # Codex's profile is the other row, and its hook waits for the same trust.
    Press "Install$ellipsis"
    $offered = Find-Element $trustName ([System.Windows.Automation.ControlType]::Button)
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-git-trust.png'))
    Press $trustName
    $asked = Wait-Text 'Checks Git commands: PreToolUse'
    Open-Page 'General'
    Open-Page 'Git Protection'
    Test-That 'a question left by another page is gone when the page comes back' (
        $asked -and -not (Get-Text 'Checks Git commands: PreToolUse') -and -not (Find-Element 'Trust Hooks' ([System.Windows.Automation.ControlType]::Button)))
    Press $trustName
    $asked = Wait-Text 'Checks Git commands: PreToolUse'
    Press 'Trust Hooks'
    $said = Wait-Text $trustedText
    Test-That "Codex's Git hook offers $trustName, asks about that hook alone and says when it is trusted" (
        $offered -and $asked -and $asked.Contains($executorLeaf) -and
        -not $asked.Contains('Report the session') -and $said -and
        @(Get-Content $trustedFile).Count -eq 12)
    # Codex leaves its sandbox only for the plain call its rule names (ADR-0038). In the sandbox the
    # app stands under an account folder whose name needs quotes, so the rule names it in short.
    $beside = Join-Path (Split-Path $App -Parent) $executorLeaf
    if (Test-Path $beside) {
        $rule = Get-Content -Raw -Encoding UTF8 (Join-Path $support '.codex\rules\agent-watch-git.rules')
        $named = if ($rule -match 'pattern = \["([^"]+)"') { $matches[1].Replace('\\', '\') } else { '' }
        $hook = @((Get-Content -Raw -Encoding UTF8 $codexHooks | ConvertFrom-Json).hooks.PreToolUse.hooks.command) |
            Where-Object { $_ -and $_.Contains($executorLeaf) } | Select-Object -First 1
        Test-That "Codex's rule and hook name one path that needs no quotes: $named" (
            $named -match '^[A-Za-z]:[A-Za-z0-9\\._~-]+$' -and $hook -eq "& '$named' hook --host codex" -and
            (Get-FileHash $named).Hash -eq (Get-FileHash $beside).Hash)
        # Files, not a pipe: PowerShell puts a byte-order mark before what it pipes to a program
        # when the console's code page is UTF-8, and Codex sends none.
        function Invoke-AsCodex([string]$command, [string]$text) {
            $files = 'in', 'out', 'err' | ForEach-Object { Join-Path $support "as-codex.$_" }
            [IO.File]::WriteAllText($files[0], $text, (New-Object Text.UTF8Encoding $false))
            Start-Process powershell -ArgumentList "-NoProfile -NonInteractive -Command $command" -Wait -WindowStyle Hidden `
                -RedirectStandardInput $files[0] -RedirectStandardOutput $files[1] -RedirectStandardError $files[2]
            (Get-Content -Raw -Encoding UTF8 $files[1]) + (Get-Content -Raw -Encoding UTF8 $files[2])
        }
        $answer = Invoke-AsCodex $hook (@{ cwd = $support; tool_name = 'Bash'
                tool_input = @{ command = 'git push --force origin main' } } | ConvertTo-Json -Compress)
        $reason = try { ($answer | ConvertFrom-Json).hookSpecificOutput.permissionDecisionReason } catch { "$answer" }
        Test-That "the hook Codex runs advises a plain call of that very path: $reason" (
            "$reason".Contains("run $named push '"))
        $called = Invoke-AsCodex "$named push '{}'" ''
        Test-That "the plain call reaches the executor, which refuses an empty request: $called" (
            $called.Contains('Expected one JSON object'))
    } else {
        "SKIP the executor is not beside the app: Codex's plain call is not checked"
    }
    Press "Remove$ellipsis"
    Test-That "Remove$ellipsis asks before the hook goes" (Get-Text 'Remove Git hook?')
    Press 'Remove Hook'
    $written = if (Test-Path $claudeProfile) { Get-Content -Raw $claudeProfile } else { '' }
    Test-That 'Remove Hook takes it out of the profile again' (
        -not $written.Contains($executorLeaf) -and -not (Get-Text 'Open a new Claude Code chat'))
    Switch-Over 'Protect Git commands'
    Test-That 'turning protection off asks first, and the switch stands until it is answered' (
        (Get-Text 'Turn off Git Protection?') -and (Get-Switch 'Protect Git commands'))
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-git-question.png'))
    Press 'Cancel'
    Test-That 'Cancel leaves protection on and writes nothing' (
        (Get-Switch 'Protect Git commands') -and -not (Test-Path $rulesFile))
    Switch-Over 'Protect Git commands'
    Press 'Turn Off Protection'
    Test-That 'Turn Off Protection writes it into the rules file the executor reads' (
        (Read-Rules).enabled -eq $false -and -not (Get-Switch 'Protect Git commands') -and
        (Get-Text 'Protection is off for all profiles'))
    Switch-Over 'Protect Git commands'
    Test-That 'turning it on again asks nothing' ((Read-Rules).enabled -eq $true -and -not (Get-Text 'Turn off Git Protection?'))
    Switch-Over 'Accept confirmations typed by other programs'
    Press 'Accept Program Input'
    Test-That "program input is asked about, then written for the confirmation window (ADR-0037)" (
        (Read-Rules).windowAcceptsProgramInput -eq $true)
    Switch-Over 'Accept confirmations typed by other programs'
    Test-That 'turned off, the field leaves the file' (
        $null -eq (Read-Rules).PSObject.Properties['windowAcceptsProgramInput'])
    $add = Show-Element "Add Deletion Rule$ellipsis" ([System.Windows.Automation.ControlType]::Button) -5
    Press "Add Deletion Rule$ellipsis"
    $field = Find-Element 'Branch pattern' ([System.Windows.Automation.ControlType]::Edit)
    # Written through UI Automation, as a screen reader does: SendKeys looks each letter up in the
    # keyboard layout, and in the sandbox only `* /*` arrived.
    if ($field) {
        $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue('release/* hotfix/*')
        Start-Sleep -Milliseconds 500
    }
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-git-editor.png'))
    # A link or the icon's menu may turn the window to the other tab over an open editor.
    Open-Tab 'Projects & Recent'
    Open-Tab 'Settings'
    $field = Find-Element 'Branch pattern' ([System.Windows.Automation.ControlType]::Edit)
    $typed = if ($field) { $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value }
    Test-That "an open editor and what was typed in it wait on the settings: '$typed'" ($typed -eq 'release/* hotfix/*')
    Press 'Add Rule'
    $rules = Read-Rules
    # The way back from the other tab shows the page from its top.
    Show-Element "Edit$ellipsis release/* hotfix/*" ([System.Windows.Automation.ControlType]::Button) -5 | Out-Null
    Test-That 'a typed pattern becomes a deletion rule, named by its patterns, at the level the editor offered' (
        $rules.global.delete.Count -eq 1 -and $rules.global.delete[0].name -eq 'release/* hotfix/*' -and
        $rules.global.delete[0].level -eq 'click' -and (Get-Text 'release/* hotfix/*'))
    Press "Edit$ellipsis release/* hotfix/*"
    Press "Remove Rule$ellipsis"
    $asked = Get-Text 'Remove this branch rule?'
    Press 'Remove Rule'
    Test-That "Remove Rule$ellipsis asks, then the rule leaves the file" (
        $rules.global.delete.Count -eq 1 -and $asked -and (Read-Rules).global.delete.Count -eq 0)

    # Working Copies: a repository with a build folder Git ignores and a second working copy
    # with a file Git does not know, chosen in Windows' folder browser by its Folder field, then
    # scanned with the Git on PATH.
    $repo = Join-Path $support 'wc-check'
    $branchCopy = Join-Path $support 'wc-feature'
    $gitReady = [bool](Get-Command git.exe -ErrorAction SilentlyContinue)
    # Git's warnings go to its error stream, which Windows PowerShell turns into an error that
    # stops this script: they are let through, and the line endings left alone.
    function Invoke-Git {
        $before = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        & git.exe -c core.autocrlf=false @args 2>&1 | Out-Null
        $ErrorActionPreference = $before
    }
    if ($gitReady) {
        Invoke-Git init -q -b main $repo
        [IO.File]::WriteAllText((Join-Path $repo '.gitignore'), "target/`n")
        New-Item -ItemType Directory -Force (Join-Path $repo 'target') | Out-Null
        [IO.File]::WriteAllBytes((Join-Path $repo 'target\blob.bin'), (New-Object byte[] 300000))
        Invoke-Git -C $repo add .gitignore
        Invoke-Git -C $repo -c user.name=check -c user.email=check@example.invalid commit -q -m one
        Invoke-Git -C $repo worktree add -q -b feature $branchCopy
        [IO.File]::WriteAllText((Join-Path $branchCopy 'note.txt'), 'x')
        $repo = [SettingsCheck]::LongPath($repo)
    } else {
        $script:notes += 'no Git on PATH: the Working Copies scan cases cannot pass'
    }
    Open-Page 'Working Copies'
    $scanButton = Find-Element 'Scan Working Copies' ([System.Windows.Automation.ControlType]::Button)
    Test-That 'Working Copies opens asking for a repository, Scan grey until one is chosen' (
        (Get-Title) -eq 'Working Copies' -and $scanButton -and -not $scanButton.Current.IsEnabled -and
        (Find-Element "Repository: Choose Folder$ellipsis" ([System.Windows.Automation.ControlType]::Button)))
    Press "Repository: Choose Folder$ellipsis"
    $dialog = Wait-Dialog
    $answered = $dialog -and [SettingsCheck]::AnswerDialog((Get-DialogNumber $dialog), $repo)
    Start-Sleep -Milliseconds 1500
    Test-That "the folder browser's Folder field chooses the repository, and its button names it: answered $answered" (
        (Find-Element "Repository: $repo" ([System.Windows.Automation.ControlType]::Button)) -ne $null)
    Press 'Scan Working Copies'
    for ($wait = 0; $wait -lt 60 -and -not (Get-Text 'Working copies by size'); $wait++) { Start-Sleep -Milliseconds 500 }
    # A copy's line, found again each time: unfolding one draws the list anew, and an element
    # found before is gone.
    function Find-Copy($name) {
        $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object { $_.Current.Name -like "$name, *" } | Select-Object -First 1
    }
    function Switch-Copy($name) {
        $line = Find-Copy $name
        if ($line) { $line.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern).Expand() }
        Start-Sleep -Milliseconds 800
    }
    $mainCopy = Find-Copy 'main'
    $featureCopy = Find-Copy 'feature'
    Test-That "the scan lists both copies by size, the main one first: $($mainCopy.Current.Name); $($featureCopy.Current.Name)" (
        $mainCopy -and $featureCopy -and $mainCopy.Current.Name -match '^main, 3\d\d KB$' -and
        $mainCopy.Current.BoundingRectangle.Y -lt $featureCopy.Current.BoundingRectangle.Y -and
        (Get-Text 'Known build and cache folders: 3'))
    # The second copy unfolded first, while the main copy above it is folded and its lines are in
    # view: UI Automation sees only what is in the window. Then the main one, which pushes the
    # second down.
    Switch-Copy 'feature'
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-working-copies-feature.png'))
    Test-That "the second copy says the file Git does not know, and to keep its files: $(Get-Text 'Local work: ')" (
        (Get-Text 'Local work: untracked files') -and
        (Get-Text ([string][char]0x26A0 + ' This working copy has local changes. Keep its files in place.')))
    Switch-Copy 'main'
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-working-copies.png'))
    Test-That 'unfolded, the main copy says its owner, its local work, its history and its build folder in Swift''s words' (
        (Get-Text 'Owner: Unknown') -and (Get-Text 'Local work: No pending Git changes') -and
        (Get-Text 'No locally recorded remote branch contains this commit') -and
        (Get-Text 'Ignored by Git; no tracked files.'))
    Press "Copy Path $repo"
    $copied = try { Get-Clipboard } catch { $null }
    Test-That "Copy Path puts the copy's folder, with backslashes, on the clipboard: $copied" ($copied -eq $repo)

    # Resources: off until a person turns it on, every line saying so; on, the open stand-in
    # sessions are read every five seconds and the lines show what the machine reads.
    Open-Page 'Resources'
    Test-That "Resources opens off, every line of This PC now saying so, its two places grey: $(Get-Text 'Memory in use: ')" (
        (Get-Title) -eq 'Resources' -and -not (Get-Switch 'Watch what agents use') -and
        (Get-Text 'This PC now') -and (Get-Text 'Memory in use: Off') -and (Get-Text 'Agent Watch: Off') -and
        -not (Find-Element "Beside the menu's summary" ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled)
    Switch-Over 'Watch what agents use'
    $watched = Read-Settings
    $reading = $null
    for ($wait = 0; $wait -lt 30; $wait++) {
        $reading = Get-Text 'Memory in use: '
        if ($reading -and $reading -notmatch 'Off|Reading|No session open') { break }
        Start-Sleep -Milliseconds 500
    }
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-resources.png'))
    # Watching on, Tray Icon's two figures open, and the PC's line is written; the link is gone.
    Open-Page 'Tray Icon'
    $pc = Show-Element 'PC memory and CPU' ([System.Windows.Automation.ControlType]::Button) -5
    $agentsOpen = (Find-Element "Agents$([char]0x2019) memory and CPU" ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled
    Switch-Over 'PC memory and CPU'
    [SettingsCheck]::Shot($settings, ($Picture -replace '\.png$', '-menubar-details.png'))
    Test-That "watching on opens Menu details, the PC's switch writes showsMachineResourcesInMenu and the link is gone: agents $agentsOpen, PC $($pc.Current.IsEnabled), written $((Read-Settings).showsMachineResourcesInMenu)" (
        $agentsOpen -and $pc.Current.IsEnabled -and (Read-Settings).showsMachineResourcesInMenu -eq $true -and
        $null -eq (Find-Element 'Resources, Turn on resource monitoring' ([System.Windows.Automation.ControlType]::Button)))
    Open-Page 'Resources'
    Test-That "watching writes resources.enabled, and the open sessions are read within seconds: $reading; $(Get-Text 'Agent Watch: ')" (
        $watched.'resources.enabled' -eq $true -and $reading -match ' of ' -and
        (Get-Text 'Agent Watch: ') -match 'MB' -and (Get-Text 'A row shows its own figures'))
    # Both places are on by default, as on macOS: the first turn writes off, the second on.
    Switch-Over "In a widget row's card"
    $cardOff = (Read-Settings).'resources.showsInCard'
    Switch-Over "In a widget row's card"
    Test-That "the card's switch, open once watching is on, writes resources.showsInCard: $cardOff, then $((Read-Settings).'resources.showsInCard')" (
        $cardOff -eq $false -and (Read-Settings).'resources.showsInCard' -eq $true)
    Switch-Over 'Watch what agents use'
    Start-Sleep -Milliseconds 600
    Test-That 'watching off writes it, and every line says Off again' (
        (Read-Settings).'resources.enabled' -eq $false -and (Get-Text 'Memory in use: Off'))

    # Closing the window leaves the app and its widget.
    $root.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
    Start-Sleep -Milliseconds 800
    Test-That 'closing the window leaves the app running and its widget shown' (
        -not $process.HasExited -and (Get-Widget) -ne [IntPtr]::Zero -and
        [SettingsCheck]::Titled($process.Id, 'Agent Watch') -eq [IntPtr]::Zero)
}
finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    Start-Sleep -Milliseconds 300
    Clear-Login
    Remove-Item -Recurse -Force $support
}
exit $failed
