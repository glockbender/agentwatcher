# Checks the widget end to end, by hand: the real hook sender sends hooks into a scratch support
# folder, the debug shell shows a row for each session, and the script asks Windows whether the
# widget took focus — when it appeared, after a real click and a real drag, and after it hid and
# came back — and whether its window style keeps it off focus. It saves a picture of the
# widget's own window (PrintWindow on its handle), never of the screen.
#
# Build both first:
#   rustup run 1.98.1 cargo build --manifest-path native/windows-shell/Cargo.toml
#   rustup run 1.98.1 cargo build --locked --manifest-path native/sender/Cargo.toml
# Then, from the repository: powershell -ExecutionPolicy Bypass -File native/windows-shell/check.ps1
# The pointer moves to the widget for a click, a drag and the card; leave the mouse alone for the
# eight minutes the check takes. Exit code 0 when every check passed.
param(
    [string]$Picture = (Join-Path $env:TEMP 'agent-watch-widget.png'),
    [string]$EmptyPicture = (Join-Path $env:TEMP 'agent-watch-widget-empty.png'),
    [string]$ThemePicture = (Join-Path $env:TEMP 'agent-watch-widget-light.png'),
    [string]$PartsPicture = (Join-Path $env:TEMP 'agent-watch-widget-parts.png'),
    [string]$CardPicture = (Join-Path $env:TEMP 'agent-watch-card.png'),
    [string]$EdgePicture = (Join-Path $env:TEMP 'agent-watch-widget-edge.png'),
    [string]$BeaconPicture = (Join-Path $env:TEMP 'agent-watch-beacon.png'),
    [string]$QuestionPicture = (Join-Path $env:TEMP 'agent-watch-question.png'),
    [string]$LimitsPicture = (Join-Path $env:TEMP 'agent-watch-limits.png'),
    [string]$FullQuestionPicture = (Join-Path $env:TEMP 'agent-watch-question-full.png'),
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
$support = Join-Path $env:TEMP ("agent-watch-widget-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $support | Out-Null

Add-Type -ReferencedAssemblies System.Drawing @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class WidgetCheck {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  // The process that owns window `h`: which program holds the foreground, never its title.
  public static uint ProcessOf(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  // SPI_GETCLIENTAREAANIMATION, 0x1042: "Animation effects", which the beacon's light follows.
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint action, uint param, out int value, uint ini);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern int SetWindowLong(IntPtr h, int i, int v);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  // The process's visible window at least `width` pixels wide: the widget, not the hidden
  // windows winit and the notification icon keep.
  // The widest visible window of `pid` at least `width` wide: the widget, never its card, which
  // is narrower and may lie above it.
  public static IntPtr Widest(uint pid, int width) {
    IntPtr found = IntPtr.Zero; int widest = width - 1;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p); RECT r; GetWindowRect(h, out r);
      if (p == pid && IsWindowVisible(h) && r.R - r.L > widest) { found = h; widest = r.R - r.L; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  // The app's own visible windows, by the titles its markup gives them, with their sizes: what
  // a failed check about the widget's windows prints.
  public static string Visible(uint pid) {
    var list = new System.Collections.Generic.List<string>();
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p); RECT r; GetWindowRect(h, out r);
      var s = new System.Text.StringBuilder(64); GetWindowText(h, s, 64);
      if (p == pid && IsWindowVisible(h)) list.Add(s + " " + (r.R - r.L) + "x" + (r.B - r.T));
      return true;
    }, IntPtr.Zero);
    return string.Join("; ", list);
  }
  [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr h, out uint key, out byte alpha, out uint flags);
  // Whether a layered window was given its attributes, fully opaque: without them Windows leaves
  // it off the screen, while PrintWindow still draws it.
  public static bool Opaque(IntPtr h) {
    uint key, flags; byte alpha;
    return GetLayeredWindowAttributes(h, out key, out alpha, out flags) && alpha == 255 && (flags & 2) != 0;
  }
  // The app's own hover card when it is on screen: the window of `pid` its markup titles so.
  public static IntPtr CardOf(uint pid) { return Titled(pid, "Agent Watch card"); }
  // The visible window of `pid` its markup gives `title`: the widget, which a card wider than
  // a narrowed widget would pass for in `Widest`.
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
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuStringW(IntPtr menu, uint item, System.Text.StringBuilder text, int most, uint flags);
  [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint item, uint flags);
  // The lines of the open menu of `pid`, a disabled one in brackets, joined by ` | `.
  public static string MenuTexts(uint pid) {
    IntPtr window = OfClass(pid, "#32768");
    if (window == IntPtr.Zero) return "";
    IntPtr menu = SendMessage(window, 0x1E1, IntPtr.Zero, IntPtr.Zero);
    var lines = new System.Collections.Generic.List<string>();
    for (uint i = 0; i < GetMenuItemCount(menu); i++) {
      var text = new System.Text.StringBuilder(300); GetMenuStringW(menu, i, text, 300, 0x400);
      lines.Add((GetMenuState(menu, i, 0x400) & 3) != 0 ? "[" + text + "]" : text.ToString());
    }
    return string.Join(" | ", lines.ToArray());
  }
  // The window of `pid` with this class, seen or not.
  static IntPtr OfClass(uint pid, string name) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid) return true;
      var s = new System.Text.StringBuilder(64); GetClassName(h, s, 64);
      if (s.ToString() == name) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // A right click on the app's icon, as the taskbar tells its hidden window of one (Slint 1.19.1:
  // `WM_APP + 1`, icon 1, WM_RBUTTONUP).
  public static void PressIcon(uint pid) {
    PostMessage(OfClass(pid, "SlintSystemTrayWindow"), 0x8001, (IntPtr)1, (IntPtr)0x205);
  }
  // How many lines the open menu of `pid` has, asked of its window (MN_GETHMENU); -1 when none is.
  public static int MenuLines(uint pid) {
    IntPtr menu = OfClass(pid, "#32768");
    if (menu == IntPtr.Zero || !IsWindowVisible(menu)) return -1;
    return GetMenuItemCount(SendMessage(menu, 0x1E1, IntPtr.Zero, IntPtr.Zero));
  }
  // A key for the open menu, which takes what is posted to its thread.
  public static void MenuKey(uint pid, int key) { PostMessage(OfClass(pid, "SlintSystemTrayWindow"), 0x100, (IntPtr)key, IntPtr.Zero); }
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  // The classic console window the system names for process `pid`. Its title is never read.
  public static IntPtr ConsoleOf(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      var s = new System.Text.StringBuilder(64); GetClassName(h, s, 64);
      if (p == pid && s.ToString() == "ConsoleWindowClass") { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // The colour at the centre of row `row`'s lamp, as `0xRRGGBB`, in the standard template: the
  // row starts 4 in and 6 down, 26 high, and its parts follow a padding of 4 and a gap of 6 —
  // the timer 24 wide, then the lamp, 12 wide (`ui/widget.slint`).
  public static int Lamp(IntPtr h, int row) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      double s = GetDpiForWindow(h) / 96.0;
      var c = b.GetPixel((int)Math.Round(44 * s), (int)Math.Round((6 + 26 * row + 13) * s));
      return (c.R << 16) | (c.G << 8) | c.B;
    }
  }
  // The strongest colour in row `row`'s lamp box: a pause and a ring have none at the centre.
  public static int StrongestInLamp(IntPtr h, int row) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      double s = GetDpiForWindow(h) / 96.0;
      int best = 0, spread = -1;
      for (int i = 0; i < (int)Math.Round(12 * s); i++) for (int j = 0; j < (int)Math.Round(12 * s); j++) {
        int x = (int)Math.Round(38 * s) + i, y = (int)Math.Round((6 + 26 * row + 7) * s) + j;
        if (x >= b.Width || y >= b.Height) continue;
        var c = b.GetPixel(x, y);
        int wide = Math.Max(c.R, Math.Max(c.G, c.B)) - Math.Min(c.R, Math.Min(c.G, c.B));
        if (wide > spread) { spread = wide; best = (c.R << 16) | (c.G << 8) | c.B; }
      }
      return best;
    }
  }
  // How many pixels of row `row`'s lamp box, 12 logical pixels square, lean to red: a ring has
  // no colour of its own at its centre, where `Lamp` looks.
  public static int RedInLamp(IntPtr h, int row) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      double s = GetDpiForWindow(h) / 96.0;
      int red = 0;
      for (int i = 0; i < (int)Math.Round(12 * s); i++) for (int j = 0; j < (int)Math.Round(12 * s); j++) {
        var c = b.GetPixel((int)Math.Round(38 * s) + i, (int)Math.Round((6 + 26 * row + 7) * s) + j);
        if (c.R > c.G + 16 && c.R > c.B + 16) red++;
      }
      return red;
    }
  }
  // How many pixels at the right end of row `row` are not the widget's own colour: the row's inset
  // and padding, 8 wide, stay empty however much the row has to say.
  public static int PastTheRow(IntPtr h, int row) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      double s = GetDpiForWindow(h) / 96.0; int top = (int)Math.Round((6 + 26 * row + 3) * s), seen = 0;
      int plain = b.GetPixel(b.Width - 3, top).ToArgb();
      for (int x = b.Width - (int)(7 * s); x < b.Width - 2; x++) for (int y = top; y < top + (int)(20 * s); y++)
        if (b.GetPixel(x, y).ToArgb() != plain) seen++;
      return seen;
    }
  }
  // Where the scroll bar stands beside eight rows, in logical pixels, as `top-bottom`, or nothing:
  // the pixels of its column, 3.5 from the right end, that are not the widget's own colour.
  public static string ScrollBar(IntPtr h) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      double s = GetDpiForWindow(h) / 96.0; int x = b.Width - (int)Math.Round(3.5 * s), first = -1, last = -1;
      int plain = b.GetPixel(b.Width / 2, (int)Math.Round(3 * s)).ToArgb();
      for (int y = (int)Math.Round(6 * s); y < (int)Math.Round(214 * s); y++)
        if (b.GetPixel(x, y).ToArgb() != plain) { if (first < 0) first = y; last = y; }
      return first < 0 ? "" : (int)Math.Round(first / s) + "-" + (int)Math.Round((last + 1) / s);
    }
  }
  // How many colours row `row`'s agent logo shows on a grid of its box: the box is 15 logical
  // pixels at x 56, after the lamp and a gap of 6. A square of one colour shows a few, at its
  // edges; a drawn logo shows many.
  public static int LogoColours(IntPtr h, int row) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      double s = GetDpiForWindow(h) / 96.0;
      var seen = new System.Collections.Generic.HashSet<int>();
      for (int i = 0; i < 15; i++) for (int j = 0; j < 15; j++)
        seen.Add(b.GetPixel((int)Math.Round((56 + i + 0.5) * s), (int)Math.Round((6 + 26 * row + 5.5 + j) * s)).ToArgb());
      return seen.Count;
    }
  }
  [StructLayout(LayoutKind.Sequential)] struct MONITORINFO { public int Size; public RECT Monitor, Work; public uint Flags; }
  [DllImport("user32.dll")] static extern IntPtr MonitorFromPoint(POINT p, uint flags);
  [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr m, ref MONITORINFO info);
  // A fingerprint of everything the window draws: two differ when anything in it moved.
  public static long Digest(IntPtr h) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      long sum = 17;
      for (int x = 0; x < b.Width; x++) for (int y = 0; y < b.Height; y++) sum = sum * 31 + b.GetPixel(x, y).ToArgb();
      return sum;
    }
  }
  // The primary screen's whole bounds, the taskbar's part included.
  public static RECT PrimaryBounds() {
    var info = new MONITORINFO(); info.Size = Marshal.SizeOf(typeof(MONITORINFO));
    GetMonitorInfo(MonitorFromPoint(new POINT(), 1), ref info);
    return info.Monitor;
  }
  // The primary screen's work area: the screen without the taskbar.
  public static RECT PrimaryWork() {
    var info = new MONITORINFO(); info.Size = Marshal.SizeOf(typeof(MONITORINFO));
    GetMonitorInfo(MonitorFromPoint(new POINT(), 1), ref info);
    return info.Work;
  }
  // The colours along one line of the window, 2 pixels in from its top or its bottom, across its
  // middle: what changes there when that edge lights up.
  public static string Strip(IntPtr h, bool top) {
    RECT r; GetWindowRect(h, out r);
    int w = r.R - r.L, ht = r.B - r.T;
    using (var b = new Bitmap(w, ht, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      var s = new System.Text.StringBuilder();
      for (int x = w / 5; x < w * 4 / 5; x += 8) s.Append(b.GetPixel(x, top ? 1 : ht - 2).ToArgb()).Append(',');
      return s.ToString();
    }
  }
  [StructLayout(LayoutKind.Sequential)] struct CURSORINFO { public int Size, Flags; public IntPtr Cursor; public POINT At; }
  [DllImport("user32.dll")] static extern bool GetCursorInfo(ref CURSORINFO info);
  [DllImport("user32.dll")] static extern IntPtr LoadCursor(IntPtr instance, IntPtr id);
  // Whether the pointer shows the system's cursor `id`, as `IDC_SIZEWE` (32644).
  public static bool CursorIs(int id) {
    var info = new CURSORINFO(); info.Size = Marshal.SizeOf(typeof(CURSORINFO));
    return GetCursorInfo(ref info) && info.Cursor == LoadCursor(IntPtr.Zero, (IntPtr)id);
  }
  public static IntPtr At(int x, int y) { var p = new POINT(); p.X = x; p.Y = y; return WindowFromPoint(p); }
  public static void Shot(IntPtr h, string path) {
    RECT r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      g.Clear(Color.FromArgb(255, 238, 238, 238));
      IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
      b.Save(path, ImageFormat.Png);
    }
  }
}
'@

$failed = 0
# Where the settings file says the widget was left: its top-left corner, or nothing.
function Get-SavedPlace {
    $file = Join-Path $support 'AgentWatch\settings.json'
    if (-not (Test-Path $file)) { return $null }
    $values = Get-Content -Raw $file | ConvertFrom-Json
    if ($null -eq $values.widgetOriginX) { return $null }
    @([int]$values.widgetOriginX, [int]$values.widgetOriginY)
}

function Test-That($name, $passed) {
    if ($passed) { "PASS $name" } else { "FAIL $name"; $script:failed++ }
}

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
# The first part of one kind in the app's windows that a screen reader hears under that name.
function Get-Spoken($id, $kind, $name) {
    $mine = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $id)
    $part = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty, $kind)
    foreach ($window in [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $mine)) {
        foreach ($found in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $part)) {
            if ($found.Current.Name -like $name) { return $found }
        }
    }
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
# Presses it as a screen reader does, with no mouse; false when it takes no press.
function Invoke-Spoken($part) {
    $press = $null
    if (-not $part -or -not $part.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$press)) { return $false }
    $press.Invoke()
    $true
}
# Whether the widget is on the screen with no rows, saying that there are no sessions.
function Test-Empty($id) {
    [bool](Get-Spoken $id ([System.Windows.Automation.ControlType]::Text) 'No active sessions') -and (Get-RowNames $id).Count -eq 0
}
# The widget's line of the icon's menu, the fifth from its end: hides the widget or shows it.
function Switch-Widget($id) {
    [WidgetCheck]::PressIcon($id)
    Start-Sleep -Milliseconds 900
    for ($up = 0; $up -lt 5; $up++) { [WidgetCheck]::MenuKey($id, 0x26) }
    [WidgetCheck]::MenuKey($id, 0x0D)
    Start-Sleep -Milliseconds 1200
}
# Whose window is in front, by the program's name and the window's class: what a case about the
# foreground needs said when it fails.
function Get-Front {
    $front = [WidgetCheck]::GetForegroundWindow()
    $owner = Get-Process -Id ([WidgetCheck]::ProcessOf($front)) -ErrorAction SilentlyContinue
    "$front $(if ($owner) { $owner.ProcessName } else { 'none' }) $(if ($front -eq $widget) { 'the widget' })"
}
function Get-LogLines($words) {
    $log = Join-Path $support 'AgentWatch\event-debug.log'
    if (Test-Path $log) { Get-Content $log -Encoding UTF8 | Where-Object { $_ -like "*$words*" } }
}

# The names of the widget's rows as UI Automation gives them to a screen reader.
function Get-RowNames($id) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $mine = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $id)
    $names = @()
    foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $mine)) {
        $items = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::ListItem)))
        foreach ($item in $items) { $names += $item.Current.Name }
    }
    , $names
}

function Test-Style($window, $when) {
    $style = [WidgetCheck]::GetWindowLong($window, -20)
    Test-That "WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW and WS_EX_TOPMOST are set and WS_EX_APPWINDOW is not, $when" (
        ($style -band 0x08000000) -and ($style -band 0x80) -and ($style -band 0x8) -and -not ($style -band 0x40000))
}

# .NET Framework writes a byte order mark into a redirected standard input, and the sender
# rightly refuses that as no JSON object; so the hook's input goes through a file and `cmd <`.
# The scratch folder is the sender's home too (`AGENT_WATCH_HOME_DIR`): it reads no record of the
# Claude Code this check may run under, so these rows name no agent process a click could raise.
# The rows' `×` buttons, top to bottom, each with where it is drawn and whether it works.
function Get-DismissButtons($id) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $mine = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $id)
    $buttons = @()
    foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $mine)) {
        $found = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::Button)))
        foreach ($button in $found) {
            if ($button.Current.Name -eq 'Dismiss') {
                $box = $button.Current.BoundingRectangle
                $buttons += [pscustomobject]@{
                    X = [int]($box.X + $box.Width / 2); Y = [int]($box.Y + $box.Height / 2)
                    Enabled = $button.Current.IsEnabled; Element = $button
                }
            }
        }
    }
    , @($buttons | Sort-Object Y)
}

function Send-Hook($event, $json, $source = 'claude') {
    $file = Join-Path $support "hook.json"
    [IO.File]::WriteAllText($file, $json, (New-Object System.Text.UTF8Encoding $false))
    # `CODEX_HOME` too, or a value in the account's environment would lead the sender to the
    # account's own Codex index.
    cmd /d /c "set AGENT_WATCH_SUPPORT_DIR=$support&& set AGENT_WATCH_HOME_DIR=$support&& set CODEX_HOME=$support\.codex&& `"$Sender`" --source $source --event $event < `"$file`""
    Remove-Item $file
}

$start = New-Object System.Diagnostics.ProcessStartInfo $App
$start.UseShellExecute = $false
$start.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
# The app reads transcripts under the agents' folders in this home: the scratch folder's, never
# the account's own `.claude\projects`.
$start.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
# With no agent connected the empty widget is shown and says what to do, as macOS's does. Then
# Claude is connected by the app's own writer (`--connect`, a debug copy's), as the guide does it,
# and remembered as heard from, as after a person's first session: every case after this runs
# with an agent that reports, and an empty widget says there are no sessions.
$process = [System.Diagnostics.Process]::Start($start)
Start-Sleep -Milliseconds 1500
$asking = [WidgetCheck]::Widest($process.Id, 300)
Test-That 'with no agent connected the empty widget shows, asking for one' ($asking -ne [IntPtr]::Zero)
if ($asking -ne [IntPtr]::Zero) {
    [WidgetCheck]::Shot($asking, ($EmptyPicture -replace '\.png$', '-connect.png'))
    # A real click on it opens the app's window with its settings, on Tooling, as `Connect Agent` does on macOS.
    $edges = New-Object WidgetCheck+RECT
    [WidgetCheck]::GetWindowRect($asking, [ref]$edges) | Out-Null
    [WidgetCheck]::SetCursorPos([int](($edges.L + $edges.R) / 2), [int](($edges.T + $edges.B) / 2)) | Out-Null
    [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
    [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
    $opened = [IntPtr]::Zero
    for ($wait = 0; $wait -lt 20 -and $opened -eq [IntPtr]::Zero; $wait++) {
        Start-Sleep -Milliseconds 250
        $opened = [WidgetCheck]::Titled($process.Id, 'Agent Watch')
    }
    $tab = Get-Tab $opened
    Test-That "a click on the asking widget opens the settings: $tab" ($tab -eq 'Settings')
    $process.Kill(); $process.WaitForExit()
    # The same by a screen reader's press, which names the button and starts the guide.
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    $pressed = Invoke-Spoken (Get-Spoken $process.Id ([System.Windows.Automation.ControlType]::Button) 'Connect an agent. Open guided setup')
    $step = $null
    for ($wait = 0; $wait -lt 20 -and -not $step; $wait++) {
        Start-Sleep -Milliseconds 250
        $step = Get-Spoken $process.Id ([System.Windows.Automation.ControlType]::Button) 'Set Up Claude Code'
    }
    Test-That 'a screen reader''s press on Connect Agent opens the guide on its first step' ($pressed -and $step)
}
$process.Kill(); $process.WaitForExit()
$connect = New-Object System.Diagnostics.ProcessStartInfo $App
$connect.UseShellExecute = $false
$connect.Arguments = '--connect claude'
$connect.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
$connect.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
$connector = [System.Diagnostics.Process]::Start($connect)
Test-That 'a debug copy with --connect claude writes Claude''s hooks into the scratch home and leaves' (
    $connector.WaitForExit(10000) -and $connector.ExitCode -eq 0 -and
    (Test-Path (Join-Path $support '.claude\skills\agent-watch\hooks\hooks.json')))
New-Item -ItemType Directory -Force (Join-Path $support 'AgentWatch') | Out-Null
$heardAt = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
[IO.File]::WriteAllText((Join-Path $support 'AgentWatch\agents-heard.json'),
    "{`"heard`":{`"claude`":$heardAt},`"installed`":[`"claude`"]}", (New-Object System.Text.UTF8Encoding $false))
$process = [System.Diagnostics.Process]::Start($start)
try {
    Start-Sleep -Milliseconds 1500
    Test-That 'with no sessions the widget stands empty and says so' (Test-Empty $process.Id)

    $a = '11111111-1111-4111-8111-111111111111'
    $b = '22222222-2222-4222-8222-222222222222'
    $c = '33333333-3333-4333-8333-333333333333'
    # Claude names a session in its transcript (`ai-title`), and the sender reads that name off
    # the tail of the file the hook names; the third session has no transcript and keeps the
    # core's stand-in.
    $ta = Join-Path $support "$a.jsonl"
    $tb = Join-Path $support "$b.jsonl"
    [IO.File]::WriteAllText($ta, "{`"type`":`"ai-title`",`"aiTitle`":`"Fix the flaky login test`",`"sessionId`":`"$a`"}`n", (New-Object System.Text.UTF8Encoding $false))
    [IO.File]::WriteAllText($tb, "{`"type`":`"ai-title`",`"aiTitle`":`"Migrate billing to v2`",`"sessionId`":`"$b`"}`n", (New-Object System.Text.UTF8Encoding $false))
    $ja = $ta.Replace('\', '\\'); $jb = $tb.Replace('\', '\\')
    # Taken here, not at the start: the window the asking widget opened took the
    # foreground and left it to whichever window Windows chose when it closed.
    $foregroundBefore = [WidgetCheck]::GetForegroundWindow()
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$a`",`"transcript_path`":`"$ja`",`"cwd`":`"C:\\work\\agentwatcher`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Fix it`"}"
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$b`",`"transcript_path`":`"$jb`",`"cwd`":`"C:\\work\\billing`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Migrate`"}"
    Send-Hook 'PermissionRequest' "{`"session_id`":`"$b`",`"transcript_path`":`"$jb`",`"cwd`":`"C:\\work\\billing`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
    Send-Hook 'Stop' "{`"session_id`":`"$c`",`"cwd`":`"C:\\work\\docs`",`"hook_event_name`":`"Stop`"}"
    # A usage limit gives the third row its pause.
    Send-Hook 'StopFailure' "{`"session_id`":`"$c`",`"cwd`":`"C:\\work\\docs`",`"hook_event_name`":`"StopFailure`",`"error`":`"rate_limit`"}"
    # Two shell calls under way give the first row its counter block, drawn in the icon font.
    foreach ($call in 'toolu_01', 'toolu_02') {
        Send-Hook 'PreToolUse' "{`"session_id`":`"$a`",`"transcript_path`":`"$ja`",`"cwd`":`"C:\\work\\agentwatcher`",`"hook_event_name`":`"PreToolUse`",`"tool_name`":`"Bash`",`"tool_use_id`":`"$call`",`"tool_input`":{`"command`":`"cargo test`"}}"
    }
    Start-Sleep -Milliseconds 2500

    $names = Get-RowNames $process.Id
    "rows as a screen reader hears them: $($names -join ' | ')"
    Test-That 'the rows carry the names from the transcripts' (
        ($names -match 'Fix the flaky login test').Count -eq 1 -and ($names -match 'Migrate billing to v2').Count -eq 1)

    $widget = [WidgetCheck]::Widest($process.Id, 300)
    Test-That 'the widget shows the first sessions' ($widget -ne [IntPtr]::Zero)
    if ($widget -eq [IntPtr]::Zero) { exit 1 }
    $r = New-Object WidgetCheck+RECT
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $high = [int][Math]::Round(118 * [WidgetCheck]::GetDpiForWindow($widget) / 96)
    Test-That "three rows: the widget is $high pixels high, 118 logical" ($r.B - $r.T -eq $high)
    Test-That 'showing the widget left the foreground where it was' ([WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)
    Test-Style $widget 'after the first show'
    [WidgetCheck]::Shot($widget, $Picture)
    "picture: $Picture"
    # The bits come back after anyone changes the style: this reaches the subclass's
    # WM_STYLECHANGING, which the style set once at the start does not test.
    $bare = [WidgetCheck]::GetWindowLong($widget, -20) -band (-bnot (0x08000000 -bor 0x80)) -bor 0x40000
    [WidgetCheck]::SetWindowLong($widget, -20, $bare) | Out-Null
    Test-Style $widget 'after another program stripped the bits'

    $x = [int](($r.L + $r.R) / 2); $y = $r.T + [int](($r.B - $r.T) / 5)
    Test-That 'the click point is on the widget' ([WidgetCheck]::At($x, $y) -eq $widget)
    [WidgetCheck]::SetCursorPos($x, $y) | Out-Null
    [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
    [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 500
    Test-That "a click on the widget left the foreground where it was: $foregroundBefore, now $(Get-Front)" ([WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)
    $after = New-Object WidgetCheck+RECT
    [WidgetCheck]::GetWindowRect($widget, [ref]$after) | Out-Null
    Test-That 'a click did not move the widget' (($after.L -eq $r.L) -and ($after.T -eq $r.T))

    # A real drag: press, move in steps, release. The press is given a moment before the first
    # move, as a hand gives it: once in Windows Sandbox the press reached the widget where the
    # first jump had already put the pointer, and the drag came out a step short; after 60 ms it
    # happened once more.
    [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 250
    foreach ($step in 1..8) {
        [WidgetCheck]::SetCursorPos($x - 10 * $step, $y + 5 * $step) | Out-Null
        Start-Sleep -Milliseconds 30
    }
    [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 500
    # Where the pointer ended, beside where the script put it: a difference is a hand on the mouse.
    $pointer = New-Object WidgetCheck+POINT
    [WidgetCheck]::GetCursorPos([ref]$pointer) | Out-Null
    "the drag's pointer ended at $($pointer.X - $x), $($pointer.Y - $y) from the press; the script put it at -80, 40"
    [WidgetCheck]::GetWindowRect($widget, [ref]$after) | Out-Null
    Test-That "a drag of -80, +40 moved the widget by $($after.L - $r.L), $($after.T - $r.T)" (
        ([Math]::Abs($after.L - $r.L + 80) -le 4) -and ([Math]::Abs($after.T - $r.T - 40) -le 4))
    Test-That "the drag left the foreground where it was: $foregroundBefore, now $(Get-Front)" ([WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)
    # The pointer rests where the drag let go, on a row: that row opens its card with no other move.
    Start-Sleep -Milliseconds 1000
    Test-That 'after a drag the row under the resting pointer opens its card' ([WidgetCheck]::CardOf($process.Id) -ne [IntPtr]::Zero)
    # The drag's end writes the window's top-left corner into the settings file.
    $saved = Get-SavedPlace
    Test-That "the settings file keeps where the drag left the widget: $saved, the window at $($after.L), $($after.T)" (
        $saved -and $saved[0] -eq $after.L -and $saved[1] -eq $after.T)

    # The agents below are a copy of cmd.exe where Claude Code installs its versions, which is how
    # the core knows the process above a hook for Claude's.
    $agentFolder = Join-Path $support 'claude\versions'
    New-Item -ItemType Directory -Force $agentFolder | Out-Null
    $agentProgram = Join-Path $agentFolder '9.9.9.exe'
    Copy-Item (Join-Path $env:SystemRoot 'System32\cmd.exe') $agentProgram

    # An agent in a console of its own, which conhost.exe draws as a classic console: the check
    # touches no terminal of anyone's. Its row is the fourth. A drag that starts on the row raises
    # nothing; a click on it brings the console forward, restored from the taskbar. The click is
    # injected input (`mouse_event`), not a device's.
    $raiseHook = Join-Path $support 'raise-hook.json'
    [IO.File]::WriteAllText($raiseHook, "{`"session_id`":`"66666666-6666-4666-8666-666666666666`",`"cwd`":`"C:\\work\\console`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Raise`"}", (New-Object System.Text.UTF8Encoding $false))
    $consoleStart = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $env:SystemRoot 'System32\conhost.exe')
    $consoleStart.Arguments = "`"$agentProgram`" /d /c `"`"$Sender`" --source claude --event UserPromptSubmit < `"$raiseHook`" & ping -n 120 127.0.0.1 >nul`""
    $consoleStart.UseShellExecute = $false
    $consoleStart.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $consoleStart.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $console = [System.Diagnostics.Process]::Start($consoleStart)
    Start-Sleep -Milliseconds 2500
    $consoleAgent = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($console.Id) AND Name='9.9.9.exe'"
    $consoleWindow = if ($consoleAgent) { [WidgetCheck]::ConsoleOf([uint32]$consoleAgent.ProcessId) } else { [IntPtr]::Zero }
    Test-That 'the console agent has a classic console window of its own' ($consoleWindow -ne [IntPtr]::Zero)
    Test-That 'a row for the console agent' ((Get-RowNames $process.Id).Count -eq 4)
    if ($consoleWindow -ne [IntPtr]::Zero) {
        [WidgetCheck]::ShowWindow($consoleWindow, 6) | Out-Null
        Start-Sleep -Milliseconds 500
        $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $x = $r.L + [int](200 * $scale); $y = $r.T + [int]((6 + 26 * 3 + 13) * $scale)
        Test-That 'the console agent''s row is under the pointer' ([WidgetCheck]::At($x, $y) -eq $widget)
        [WidgetCheck]::SetCursorPos($x, $y) | Out-Null
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        foreach ($step in 1..6) {
            [WidgetCheck]::SetCursorPos($x + 5 * $step, $y) | Out-Null
            Start-Sleep -Milliseconds 30
        }
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 700
        Test-That 'a drag that starts on the row raises nothing' ([WidgetCheck]::IsIconic($consoleWindow))
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $x = $r.L + [int](200 * $scale); $y = $r.T + [int]((6 + 26 * 3 + 13) * $scale)
        [WidgetCheck]::SetCursorPos($x, $y) | Out-Null
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 700
        Test-That 'a click on the row brings the agent''s console forward, restored' (
            ([WidgetCheck]::GetForegroundWindow() -eq $consoleWindow) -and -not [WidgetCheck]::IsIconic($consoleWindow))
        Test-Style $widget 'after a click raised another window'
        # The far end of a row at work holds no `×`: a click there is a click on the row.
        [WidgetCheck]::ShowWindow($consoleWindow, 6) | Out-Null
        Start-Sleep -Milliseconds 500
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        [WidgetCheck]::SetCursorPos($r.R - [int](20 * $scale), $y) | Out-Null
        # The move reaches the window before the press, which Slint places where the last move was.
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 700
        Test-That 'a click at the far end of a working row, where no × is, still raises its console' (
            ([WidgetCheck]::GetForegroundWindow() -eq $consoleWindow) -and -not [WidgetCheck]::IsIconic($consoleWindow))
    }
    if ($consoleAgent) { Stop-Process -Id $consoleAgent.ProcessId -ErrorAction SilentlyContinue }
    if (-not $console.HasExited) { $console.Kill() }

    # An agent that dies without a SessionEnd. It sends one hook and lives three seconds more.
    # Its row is closed by the app watching its process, and only so: no hook ends it, and the
    # widget below is empty only once every row has gone.
    $agentHook = Join-Path $support 'agent-hook.json'
    [IO.File]::WriteAllText($agentHook, "{`"session_id`":`"55555555-5555-4555-8555-555555555555`",`"cwd`":`"C:\\work\\agent`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Die`"}", (New-Object System.Text.UTF8Encoding $false))
    $agentStart = New-Object System.Diagnostics.ProcessStartInfo $agentProgram
    $agentStart.Arguments = "/d /c `"`"$Sender`" --source claude --event UserPromptSubmit < `"$agentHook`" & ping -n 4 127.0.0.1 >nul`""
    $agentStart.UseShellExecute = $false
    $agentStart.CreateNoWindow = $true
    $agentStart.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $agentStart.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $agent = [System.Diagnostics.Process]::Start($agentStart)
    Start-Sleep -Milliseconds 1500
    $names = Get-RowNames $process.Id
    Test-That 'a row for the agent that is about to die' ($names.Count -eq 5)
    # Five rows, a minute or more in: the sessions whose transcripts are not where Claude keeps
    # them show the fault by now, beside the first row's counters.
    [WidgetCheck]::Shot([WidgetCheck]::Widest($process.Id, 300), $PartsPicture)
    "picture of the row parts: $PartsPicture"
    # Every row here is Claude's: with Claude's app installed its logo is drawn, read from the
    # package, and without it the square of Claude's colour.
    $logo = [WidgetCheck]::LogoColours([WidgetCheck]::Widest($process.Id, 300), 0)
    "colours in Claude's logo: $logo"
    if (Get-AppxPackage -Name Claude) {
        Test-That "Claude's app is installed, and the row draws its logo" ($logo -gt 12)
    }

    # The card under a hovered row. The pointer leaves the widget first and rests on the first
    # row; two hooks of that session arrive during the countdown, and each redraws the rows, which
    # must not start the countdown again. The card takes neither the foreground nor the pointer.
    $widget = [WidgetCheck]::Widest($process.Id, 300)
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
    [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
    Start-Sleep -Milliseconds 800
    $foregroundCard = [WidgetCheck]::GetForegroundWindow()
    $rowTop = $r.T + [int](6 * $scale); $rowBottom = $r.T + [int](32 * $scale)
    [WidgetCheck]::SetCursorPos($r.L + [int](200 * $scale), $r.T + [int](19 * $scale)) | Out-Null
    # Hooks keep coming for longer than the countdown, and the card is looked for right after the
    # last: had any of them started the countdown again, the card would not be up yet.
    $hovered = [Diagnostics.Stopwatch]::StartNew(); $call = 3
    while ($hovered.ElapsedMilliseconds -lt 1200) {
        Send-Hook 'PreToolUse' "{`"session_id`":`"$a`",`"transcript_path`":`"$ja`",`"cwd`":`"C:\\work\\agentwatcher`",`"hook_event_name`":`"PreToolUse`",`"tool_name`":`"Bash`",`"tool_use_id`":`"toolu_0$call`",`"tool_input`":{`"command`":`"cargo build`"}}"
        $call++
        Start-Sleep -Milliseconds 150
    }
    "hooks during the countdown: $($call - 3)"
    $card = [WidgetCheck]::CardOf($process.Id)
    Test-That 'a card opens under the hovered row while its session sends hooks' ($card -ne [IntPtr]::Zero)
    if ($card -ne [IntPtr]::Zero) {
        $cardRect = New-Object WidgetCheck+RECT
        [WidgetCheck]::GetWindowRect($card, [ref]$cardRect) | Out-Null
        Test-That "the card stands under its row: $($cardRect.T - $rowBottom) pixels below it" ($cardRect.T -ge $rowBottom -and $cardRect.T - $rowBottom -le [int](8 * $scale))
        Test-That 'the card left the foreground where it was' ([WidgetCheck]::GetForegroundWindow() -eq $foregroundCard)
        $inside = [WidgetCheck]::At([int](($cardRect.L + $cardRect.R) / 2), [int](($cardRect.T + $cardRect.B) / 2))
        Test-That 'the pointer goes through the card' ($inside -ne $card)
        Test-That 'the card is given its layered attributes, fully opaque' ([WidgetCheck]::Opaque($card))
        [WidgetCheck]::Shot($card, $CardPicture)
        "picture of the card: $CardPicture"
    }
    [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
    Start-Sleep -Milliseconds 600
    Test-That 'the card goes when the pointer leaves the widget' ([WidgetCheck]::CardOf($process.Id) -eq [IntPtr]::Zero)
    # Back on the row, at another point: winit 0.30.13 weighs every move against the last position
    # (`last_position`), which leaving does not clear, so a return to the same pixel is no move,
    # and a jump sends only one.
    [WidgetCheck]::SetCursorPos($r.L + [int](150 * $scale), $r.T + [int](22 * $scale)) | Out-Null
    Start-Sleep -Milliseconds 1500
    $again = [WidgetCheck]::CardOf($process.Id)
    Test-That 'the card opens again on the next hover' ($again -ne [IntPtr]::Zero)
    if ($again -ne [IntPtr]::Zero) {
        $cardRect = New-Object WidgetCheck+RECT
        [WidgetCheck]::GetWindowRect($again, [ref]$cardRect) | Out-Null
        $inside = [WidgetCheck]::At([int](($cardRect.L + $cardRect.R) / 2), [int](($cardRect.T + $cardRect.B) / 2))
        Test-That 'opened again, it still takes neither the foreground nor the pointer, and is opaque' (([WidgetCheck]::GetForegroundWindow() -eq $foregroundCard) -and ($inside -ne $again) -and [WidgetCheck]::Opaque($again))
    }
    [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
    Start-Sleep -Milliseconds 600
    Test-That 'the agent dies without a SessionEnd' ($agent.WaitForExit(10000))
    Start-Sleep -Milliseconds 1000

    # The rows' far ends, as the core's dismissal says: the third row has stopped at a limit and
    # shows its `×` greyed; the console agent's and the dead agent's rows are closed and show one
    # that works; the two at work show none. Where each `×` is comes from the screen reader's
    # tree, so the clicks below land where the button is drawn.
    # The screen reader's tree follows the rows a moment after they change: a read taken at once
    # once found one button of three. Read again until three stand or four seconds pass.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $buttons = Get-DismissButtons $process.Id
        if ($buttons.Count -eq 3) { break }
        Start-Sleep -Milliseconds 250
    } while ($clock.Elapsed.TotalSeconds -lt 4)
    "dismiss buttons after $([int]$clock.Elapsed.TotalMilliseconds) ms: $(($buttons | ForEach-Object { "$($_.X),$($_.Y) $($_.Enabled)" }) -join ' | ')"
    Test-That 'a greyed × on the stopped row and a working one on each closed row' (
        $buttons.Count -eq 3 -and -not $buttons[0].Enabled -and $buttons[1].Enabled -and $buttons[2].Enabled)
    if ($buttons.Count -eq 3) {
        # Resting on a `×` opens no card: the button is not the row.
        [WidgetCheck]::SetCursorPos($buttons[2].X, $buttons[2].Y) | Out-Null
        Start-Sleep -Milliseconds 1500
        Test-That 'resting on a × opens no card' ([WidgetCheck]::CardOf($process.Id) -eq [IntPtr]::Zero)
        $foregroundBefore = [WidgetCheck]::GetForegroundWindow()
        [WidgetCheck]::SetCursorPos($buttons[0].X, $buttons[0].Y) | Out-Null
        # The move reaches the window before the press, which Slint places where the last move was.
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 700
        Test-That 'a click on the greyed × keeps the row and raises nothing' (
            (Get-RowNames $process.Id).Count -eq 5 -and [WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)
        $widget = [WidgetCheck]::Widest($process.Id, 300)
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $highBefore = $r.B - $r.T
        # As above: the tree may still be following the rows.
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            $before = Get-RowNames $process.Id
            if ($before.Count -eq 5) { break }
            Start-Sleep -Milliseconds 250
        } while ($clock.Elapsed.TotalSeconds -lt 4)
        [WidgetCheck]::SetCursorPos($buttons[2].X, $buttons[2].Y) | Out-Null
        # The move reaches the window before the press, which Slint places where the last move was.
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 700
        $left = Get-RowNames $process.Id
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        "rows before the click: $($before -join ' | ')"
        "rows after the click: $($left -join ' | ')"
        Test-That 'a click on the working × of the last row takes that row only' (
            $left.Count -eq 4 -and (@($left) -join '|') -eq (@($before[0..3]) -join '|'))
        Test-That "the widget is a row shorter: $highBefore, then $($r.B - $r.T) pixels" (
            $highBefore - ($r.B - $r.T) -eq [int](26 * $scale))
        # A screen reader presses the console row's `×`, now the last working one, without the mouse.
        # Assigned first: the function hands its list back as one object, which a pipe would not open.
        $all = Get-DismissButtons $process.Id
        $last = @($all | Where-Object Enabled)
        $pressed = $false
        if ($last.Count -gt 0) {
            $invoke = $null
            if ($last[-1].Element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
                $invoke.Invoke(); $pressed = $true
            }
        }
        Start-Sleep -Milliseconds 700
        Test-That 'a screen reader presses a working × and its row goes' ($pressed -and (Get-RowNames $process.Id).Count -eq 3)
        # Its session's end arriving now is not a closed row again; its next prompt is a row.
        Send-Hook 'SessionEnd' "{`"session_id`":`"55555555-5555-4555-8555-555555555555`",`"cwd`":`"C:\\work\\agent`",`"hook_event_name`":`"SessionEnd`",`"reason`":`"other`"}"
        Start-Sleep -Milliseconds 700
        Test-That 'a late SessionEnd brings no dismissed row back' ((Get-RowNames $process.Id).Count -eq 3)
        Send-Hook 'UserPromptSubmit' "{`"session_id`":`"55555555-5555-4555-8555-555555555555`",`"cwd`":`"C:\\work\\agent`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Back`"}"
        Start-Sleep -Milliseconds 700
        Test-That 'a dismissed session that speaks again has a row again' ((Get-RowNames $process.Id).Count -eq 4)
        Send-Hook 'SessionEnd' "{`"session_id`":`"55555555-5555-4555-8555-555555555555`",`"cwd`":`"C:\\work\\agent`",`"hook_event_name`":`"SessionEnd`",`"reason`":`"other`"}"
    }
    [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null

    # Every other session ends; closed rows go after the default retention of 120 seconds, and
    # with them the widget. One new session brings it back, still without the focus.
    foreach ($id in $a, $b, $c) {
        Send-Hook 'SessionEnd' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work`",`"hook_event_name`":`"SessionEnd`",`"reason`":`"other`"}"
    }
    # The rows go by the clock on the wall, which the sandbox's host may set while the script
    # sleeps by another: how far it moved is printed, for a failure to be read by.
    "waiting 125 seconds for the closed rows to go"
    $wall = [DateTime]::UtcNow
    Start-Sleep -Seconds 125
    "the clock moved by {0:N1} s meanwhile" -f ([DateTime]::UtcNow - $wall).TotalSeconds
    "visible windows: $([WidgetCheck]::Visible($process.Id)); rows: $((Get-RowNames $process.Id) -join ' | ')"
    Test-That 'the widget stands empty once the closed rows are gone, the dead agent''s too' (Test-Empty $process.Id)
    Switch-Widget $process.Id
    Test-That 'Hide Widget hides the empty widget' ([WidgetCheck]::Widest($process.Id, 300) -eq [IntPtr]::Zero)
    $foregroundBefore = [WidgetCheck]::GetForegroundWindow()
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"44444444-4444-4444-8444-444444444444`",`"cwd`":`"C:\\work\\agentwatcher`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Again`"}"
    Start-Sleep -Milliseconds 2000
    Test-That 'hidden by hand, it stays hidden when a session comes' ([WidgetCheck]::Widest($process.Id, 300) -eq [IntPtr]::Zero)
    Switch-Widget $process.Id
    $widget = [WidgetCheck]::Widest($process.Id, 300)
    Test-That 'Show Widget brings it back with the session' ($widget -ne [IntPtr]::Zero)
    Test-That 'showing it again left the foreground where it was' ([WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)
    Test-Style $widget 'after it was hidden and shown again'

    # A second copy of the same app asks the first to show its widget and leaves (ADR-0047). A
    # fresh first copy with no sessions shows it empty, saying so, where the last drag left
    # the widget. A second session first, so the widget is left two rows high and opens one: had
    # the file kept its lower corner, the top would move.
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa`",`"cwd`":`"C:\\work\\place`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Two rows`"}"
    Start-Sleep -Milliseconds 1500
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    "left $($r.B - $r.T) pixels high"
    $draggedTo = @($r.L, $r.T)
    $saved = Get-SavedPlace
    Test-That "the settings file still keeps where the widget is: $saved, the window at $draggedTo" (
        $saved -and $saved[0] -eq $r.L -and $saved[1] -eq $r.T)
    $process.Kill(); $process.WaitForExit()
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    Test-That 'a fresh copy with no sessions shows its empty widget' (Test-Empty $process.Id)
    $foregroundBefore = [WidgetCheck]::GetForegroundWindow()
    $second = [System.Diagnostics.Process]::Start($start)
    Test-That 'a second copy leaves within five seconds' ($second.WaitForExit(5000))
    Start-Sleep -Milliseconds 1000
    $widget = [WidgetCheck]::Widest($process.Id, 300)
    Test-That 'the first copy keeps its widget on the screen when a second one starts' ($widget -ne [IntPtr]::Zero)
    if ($widget -eq [IntPtr]::Zero) { exit 1 }
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $high = [int][Math]::Round(72 * [WidgetCheck]::GetDpiForWindow($widget) / 96)
    Test-That "with no rows it is one line high: $high pixels, 72 logical" ($r.B - $r.T -eq $high)
    # Left with a row, opened with none and so of another height: its top-left corner is where the
    # widget was left.
    Test-That "a fresh copy opens where the widget was left: $($r.L), $($r.T), left at $draggedTo" (
        $r.L -eq $draggedTo[0] -and $r.T -eq $draggedTo[1])
    Test-That 'showing it for the second copy left the foreground where it was' ([WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)
    Test-Style $widget 'after a second copy asked for it'
    [WidgetCheck]::Shot($widget, $EmptyPicture)
    "picture with no sessions: $EmptyPicture"

    # The app's own transcript watcher: an interruption ends a turn without a hook (Claude sends
    # no Stop for it), and only the transcript says so. The file lies where Claude writes it,
    # under the scratch home's `.claude\projects`, and the app finds it by its name alone.
    $d = '88888888-8888-4888-8888-888888888888'
    $projects = Join-Path $support '.claude\projects\C--work-watch'
    New-Item -ItemType Directory -Force $projects | Out-Null
    $td = Join-Path $projects "$d.jsonl"
    $utf8 = New-Object System.Text.UTF8Encoding $false
    [IO.File]::WriteAllText($td, "{`"type`":`"ai-title`",`"aiTitle`":`"Watch the transcript`",`"sessionId`":`"$d`"}`n", $utf8)
    $jd = $td.Replace('\', '\\')
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$d`",`"transcript_path`":`"$jd`",`"cwd`":`"C:\\work\\watch`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Go`"}"
    Start-Sleep -Milliseconds 2500
    # The working lamp dims and brightens (`LampMotion::Dim`), read off the shared clock: its
    # centre reads differently across a second. What that costs the app is printed, beside what
    # a steady lamp costs below.
    # A second row waits for an approval: its lamp goes from #FF9F0A to #FFFB00 and back every
    # half second (`LampMotion::Gradient`), so its green moves.
    $e = '99999999-9999-4999-8999-999999999999'
    Send-Hook 'PermissionRequest' "{`"session_id`":`"$e`",`"cwd`":`"C:\\work\\wait`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
    Start-Sleep -Milliseconds 800
    $shades = @(); $waits = @()
    foreach ($i in 1..6) {
        $shades += [WidgetCheck]::Lamp($widget, 0); $waits += [WidgetCheck]::Lamp($widget, 1)
        Start-Sleep -Milliseconds 170
    }
    "lamp while working: $(($shades | ForEach-Object { '{0:X6}' -f $_ }) -join ' ')"
    "lamp while waiting: $(($waits | ForEach-Object { '{0:X6}' -f $_ }) -join ' ')"
    Test-That 'the working lamp dims and brightens' (($shades | Sort-Object -Unique).Count -gt 1)
    $greens = $waits | ForEach-Object { ($_ -shr 8) -band 0xFF }
    Test-That 'the waiting lamp goes between its two colours' (
        (($greens | Measure-Object -Maximum).Maximum - ($greens | Measure-Object -Minimum).Minimum) -gt 0x30)
    $process.Refresh(); $busyFrom = $process.TotalProcessorTime
    Start-Sleep -Seconds 5
    $process.Refresh(); $busy = ($process.TotalProcessorTime - $busyFrom).TotalMilliseconds / 50
    "processor while two lamps move: {0:N1}% of one core" -f $busy
    # The waiting session ends: its ring holds still, and the steady measure below is the idle
    # lamp's and the ring's alone.
    Send-Hook 'SessionEnd' "{`"session_id`":`"$e`",`"cwd`":`"C:\\work\\wait`",`"hook_event_name`":`"SessionEnd`",`"reason`":`"other`"}"
    $stamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
    [IO.File]::AppendAllText($td, "{`"type`":`"user`",`"timestamp`":`"$stamp`",`"interruptedMessageId`":`"m1`",`"message`":{`"role`":`"user`",`"content`":[{`"type`":`"text`",`"text`":`"[Request interrupted by user]`"}]}}`n", $utf8)
    # The next read comes within the poll interval, five seconds by default.
    Start-Sleep -Milliseconds 8000
    $after = [WidgetCheck]::Lamp($widget, 0)
    "lamp after the interruption: {0:X6}" -f $after
    # Idle's lamp, which holds its colour: the built-in theme's #98989D.
    Test-That 'an interruption in the transcript ends the turn with no hook' ($after -eq 0x98989D)
    $process.Refresh(); $stillFrom = $process.TotalProcessorTime
    Start-Sleep -Seconds 5
    $process.Refresh(); $still = ($process.TotalProcessorTime - $stillFrom).TotalMilliseconds / 50
    "processor with a steady lamp: {0:N1}% of one core" -f $still

    # The settings file, read at the start: with `showsWidget` off a new session brings no
    # widget, and a second copy's request still shows it, in the light look the file names.
    $process.Kill(); $process.WaitForExit()
    # A debug build's support folder is `AgentWatch` in AGENT_WATCH_SUPPORT_DIR, as the release's
    # is in APPDATA.
    $appFolder = Join-Path $support 'AgentWatch'
    New-Item -ItemType Directory -Force $appFolder | Out-Null
    [IO.File]::WriteAllText((Join-Path $appFolder 'settings.json'), '{"showsWidget": false, "themeMode": "light", "widgetOriginX": -30000, "widgetOriginY": -30000}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    # A Codex session, which the sender admits once Codex's index of threads names it.
    $codexHome = Join-Path $support '.codex'
    New-Item -ItemType Directory -Force $codexHome | Out-Null
    [IO.File]::WriteAllText((Join-Path $codexHome 'session_index.jsonl'), "{`"id`":`"77777777-7777-4777-8777-777777777777`",`"thread_name`":`"Show the light look`",`"updated_at`":`"2026-12-12T00:00:00Z`"}`n", (New-Object System.Text.UTF8Encoding $false))
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"77777777-7777-4777-8777-777777777777`",`"cwd`":`"C:\\work\\settings`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Hidden`"}" 'codex'
    Start-Sleep -Milliseconds 2000
    Test-That 'with showsWidget off a new session brings no widget' ([WidgetCheck]::Widest($process.Id, 300) -eq [IntPtr]::Zero)
    $second = [System.Diagnostics.Process]::Start($start)
    $second.WaitForExit(5000) | Out-Null
    Start-Sleep -Milliseconds 1500
    $widget = [WidgetCheck]::Widest($process.Id, 300)
    Test-That 'a second copy shows it all the same' ($widget -ne [IntPtr]::Zero)
    if ($widget -ne [IntPtr]::Zero) {
        # A place no screen holds, as one on a screen unplugged since: the primary screen's top
        # right, 16 logical pixels in.
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $work = [WidgetCheck]::PrimaryWork()
        $inset = [int][Math]::Round(16 * [WidgetCheck]::GetDpiForWindow($widget) / 96)
        Test-That "a place no screen holds opens at the top right: $($work.R - $r.R), $($r.T - $work.T) pixels in" (
            [Math]::Abs($work.R - $r.R - $inset) -le 1 -and [Math]::Abs($r.T - $work.T - $inset) -le 1)
        [WidgetCheck]::Shot($widget, $ThemePicture)
        "picture in the light look: $ThemePicture"
        # This session is Codex's: its logo for a light background, when its app is installed.
        $logo = [WidgetCheck]::LogoColours($widget, 0)
        "colours in Codex's logo: $logo"
        Test-That 'the Codex session has its row' (@(Get-RowNames $process.Id) -match 'Show the light look').Count -eq 1
        if (Get-AppxPackage -Name OpenAI.Codex) {
            Test-That "Codex's app is installed, and the light row draws its logo" ($logo -gt 12)
        }
    }

    # "No signal" after a long silence, for a working session whose process nobody watches. A copy
    # of its own, for a debug build takes the silence from AGENT_WATCH_DISCONNECT_AFTER: eight
    # seconds here, not the core's half hour, which would demote the rows above mid-run. Beside
    # it an agent lives through the silence, its process watched, and keeps working.
    $process.Kill(); $process.WaitForExit()
    Remove-Item (Join-Path $appFolder 'settings.json')
    $quietStart = New-Object System.Diagnostics.ProcessStartInfo $App
    $quietStart.UseShellExecute = $false
    $quietStart.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $quietStart.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $quietStart.EnvironmentVariables['AGENT_WATCH_DISCONNECT_AFTER'] = '8'
    $process = [System.Diagnostics.Process]::Start($quietStart)
    Start-Sleep -Milliseconds 1500
    $f = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$f`",`"cwd`":`"C:\\work\\quiet`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Long build`"}"
    $heard = [Diagnostics.Stopwatch]::StartNew()
    $livingHook = Join-Path $support 'living-hook.json'
    [IO.File]::WriteAllText($livingHook, "{`"session_id`":`"cccccccc-cccc-4ccc-8ccc-cccccccccccc`",`"cwd`":`"C:\\work\\living`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Live`"}", (New-Object System.Text.UTF8Encoding $false))
    $livingStart = New-Object System.Diagnostics.ProcessStartInfo $agentProgram
    $livingStart.Arguments = "/d /c `"`"$Sender`" --source claude --event UserPromptSubmit < `"$livingHook`" & ping -n 30 127.0.0.1 >nul`""
    $livingStart.UseShellExecute = $false
    $livingStart.CreateNoWindow = $true
    $livingStart.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $livingStart.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $living = [System.Diagnostics.Process]::Start($livingStart)
    Start-Sleep -Milliseconds 2500
    $widget = [WidgetCheck]::Widest($process.Id, 300)
    Test-That 'two working rows, one of them its agent''s, before the silence' (
        $widget -ne [IntPtr]::Zero -and (Get-RowNames $process.Id).Count -eq 2)
    $quiet = Get-DismissButtons $process.Id
    Test-That 'before the silence no working row offers its ×' ($quiet.Count -eq 0)
    $wait = 10000 - $heard.ElapsedMilliseconds
    if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
    if ($widget -ne [IntPtr]::Zero) {
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
        # The silence is marked on the clock's next tick after eight seconds, and the screen
        # reader's tree follows the rows a moment later: asked at exactly ten seconds it once came
        # back empty while the lamp beside it already showed the ring. So the x is waited for, up
        # to fourteen seconds after the hook.
        $quiet = Get-DismissButtons $process.Id
        while ($quiet.Count -eq 0 -and $heard.ElapsedMilliseconds -lt 14000) {
            Start-Sleep -Milliseconds 250
            $quiet = Get-DismissButtons $process.Id
        }
        "x after the silence came at $([int]($heard.ElapsedMilliseconds / 100) / 10) s"
        "× after the silence: $(($quiet | ForEach-Object { "$($_.Y - $r.T) px down, enabled $($_.Enabled)" }) -join '; ')"
        Test-That 'after the silence the unwatched row says no signal and offers a working ×, the watched one does not' (
            $quiet.Count -eq 1 -and $quiet[0].Enabled -and $quiet[0].Y -lt $r.T + [int](36 * $scale))
        # The lamp of "no signal" is a ring of the built-in theme's #BB7F7C, dimming and
        # brightening; a working one is a green disc.
        $silent = [WidgetCheck]::RedInLamp($widget, 0); $working = [WidgetCheck]::RedInLamp($widget, 1)
        $centre = [WidgetCheck]::Lamp($widget, 1)
        "reddish pixels in the lamps after the silence: $silent and $working; the watched lamp's centre {0:X6}" -f $centre
        Test-That 'the silent row''s lamp is the no-signal ring, the watched one''s still a working disc' (
            $silent -gt 3 -and $working -eq 0 -and ((($centre -shr 8) -band 0xFF) -gt (($centre -shr 16) -band 0xFF)))
        Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$f`",`"cwd`":`"C:\\work\\quiet`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Back`"}"
        Start-Sleep -Milliseconds 1500
        $quiet = Get-DismissButtons $process.Id
        Test-That 'one hook brings the silent session back to work, its × gone' ($quiet.Count -eq 0)
    }

    # A restart brings back the session whose agent still runs and leaves the one nobody can vouch
    # for: the quiet session named no process (`sessions-remembered.json`, docs/session-recovery.md).
    $process.Kill(); $process.WaitForExit()
    $memoryFile = Join-Path $appFolder 'sessions-remembered.json'
    $remembered = if (Test-Path $memoryFile) { [IO.File]::ReadAllText($memoryFile) } else { '' }
    # The file names a session by its hashed label (ADR-0001); its project's name is plain.
    Test-That 'the memory file holds both sessions of the run before' (
        $remembered.Contains('"projectName":"living"') -and $remembered.Contains('"projectName":"quiet"'))
    $process = [System.Diagnostics.Process]::Start($quietStart)
    Start-Sleep -Milliseconds 2500
    $names = Get-RowNames $process.Id
    "rows after the restart: $($names -join ' | ')"
    Test-That 'after a restart only the row whose agent still runs comes back' (
        -not $living.HasExited -and $names.Count -eq 1 -and $names[0] -match 'living')
    $remembered = [IO.File]::ReadAllText($memoryFile)
    Test-That 'the restart rewrote the memory without the session nobody vouched for' (
        $remembered.Contains('"projectName":"living"') -and -not $remembered.Contains('"projectName":"quiet"'))
    if (-not $living.HasExited) { $living.Kill() }

    # A full-screen application: a borderless window of the check's own over the whole primary
    # screen, in a process of its own, holding the foreground for a few seconds — the shape a
    # browser's or a player's full screen takes. An ordinary one stays under the widget, which is
    # always on top; one that is itself always on top and comes forward later covers it, as a
    # window of a higher level covers the widget on macOS (`docs/widget-windows.md`). Exclusive
    # full screen, which games take through Direct3D, is not drawn here.
    $standIn = Join-Path $support 'full-screen.ps1'
    [IO.File]::WriteAllText($standIn, @'
param([switch]$TopMost, [int]$Milliseconds, [string]$Out)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public static class Fg { [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); }'
$form = New-Object System.Windows.Forms.Form
$form.FormBorderStyle = 'None'; $form.StartPosition = 'Manual'; $form.ShowInTaskbar = $false
$form.Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$form.BackColor = [System.Drawing.Color]::FromArgb(20, 20, 20); $form.TopMost = [bool]$TopMost
$timer = New-Object System.Windows.Forms.Timer; $timer.Interval = $Milliseconds; $timer.Add_Tick({ $form.Close() })
$form.Add_Shown({
    [Fg]::SetForegroundWindow($form.Handle) | Out-Null; $form.Activate(); $timer.Start()
    Start-Sleep -Milliseconds 300
    "$([Int64]$form.Handle) $([Int64][Fg]::GetForegroundWindow())" | Set-Content -Encoding ascii $Out
})
[System.Windows.Forms.Application]::Run($form)
'@, (New-Object System.Text.UTF8Encoding $false))
    # Starts the stand-in and answers its window once it holds the foreground, or zero.
    function Start-FullScreen($topMost, $milliseconds) {
        $out = Join-Path $support "full-screen-$topMost.txt"
        # A later start must not read an earlier one's answer.
        Remove-Item $out -ErrorAction SilentlyContinue
        $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $standIn, '-Milliseconds', "$milliseconds", '-Out', $out)
        if ($topMost) { $arguments += '-TopMost' }
        $script:fullScreen = Start-Process powershell -ArgumentList $arguments -WindowStyle Hidden -PassThru
        $waited = [Diagnostics.Stopwatch]::StartNew()
        while (-not (Test-Path $out) -and $waited.ElapsedMilliseconds -lt 8000) { Start-Sleep -Milliseconds 100 }
        Start-Sleep -Milliseconds 200
        if (-not (Test-Path $out)) { return [IntPtr]::Zero }
        $said = (Get-Content $out).Split(' ')
        if ($said[0] -ne $said[1]) { return [IntPtr]::Zero }
        [IntPtr][Int64]$said[0]
    }
    $widget = [WidgetCheck]::Widest($process.Id, 300)
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
    $x = $r.L + [int](200 * $scale); $y = $r.T + [int](19 * $scale)
    $full = Start-FullScreen $false 4000
    Test-That 'a full-screen window of the check''s own holds the foreground' ($full -ne [IntPtr]::Zero)
    if ($full -ne [IntPtr]::Zero) {
        Test-That 'the widget stays over an ordinary full-screen window' ([WidgetCheck]::At($x, $y) -eq $widget)
        # Off the widget first and then onto the row, as the card's own case does.
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 400
        [WidgetCheck]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 1200
        $card = [WidgetCheck]::CardOf($process.Id)
        if ($card -eq [IntPtr]::Zero) { "no card; the app's windows: $([WidgetCheck]::Visible($process.Id))" }
        # The pointer goes through the card, so where it stands is asked of its style: a window
        # always on top lies over every one that is not.
        Test-That 'over it a resting pointer opens the card' ($card -ne [IntPtr]::Zero)
        Test-That 'the card over it is always on top too' (
            $card -ne [IntPtr]::Zero -and ([WidgetCheck]::GetWindowLong($card, -20) -band 0x8))
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 300
        Test-That 'a click on a row leaves the foreground with the full-screen window' ([WidgetCheck]::GetForegroundWindow() -eq $full)
        Test-Style $widget 'over a full-screen window'
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
    }
    $script:fullScreen.WaitForExit(10000) | Out-Null
    Start-Sleep -Milliseconds 500
    $full = Start-FullScreen $true 2500
    Test-That 'a full-screen window always on top that comes forward later covers the widget' (
        $full -ne [IntPtr]::Zero -and [WidgetCheck]::At($x, $y) -eq $full)
    $script:fullScreen.WaitForExit(10000) | Out-Null
    Start-Sleep -Milliseconds 500
    Test-That 'once it closes the widget is there again' ([WidgetCheck]::At($x, $y) -eq $widget)

    # The edges: a resting pointer lights the edge under it, a press there resizes the widget from
    # that edge, and the file keeps the size a hand chose (`src/edges.rs`). A copy of its own with
    # no settings file, so the size it saves reaches none of the cases above.
    $process.Kill(); $process.WaitForExit()
    Remove-Item (Join-Path $appFolder 'settings.json') -ErrorAction SilentlyContinue
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    foreach ($session in 'dddddddd-dddd-4ddd-8ddd-dddddddddddd', 'eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee') {
        Send-Hook 'Stop' "{`"session_id`":`"$session`",`"cwd`":`"C:\\work\\edges`",`"hook_event_name`":`"Stop`"}"
    }
    Start-Sleep -Milliseconds 2000
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    # Where the window is now, as left, top, width and height.
    function Get-Frame {
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        @($r.L, $r.T, ($r.R - $r.L), ($r.B - $r.T))
    }
    # Off the widget, then to `($x, $y)`, where the pointer rests: winit tells no move to the
    # pixel it last told, so the way back to a point goes through somewhere else.
    function Move-Pointer($x, $y) {
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 400
    }
    # A real drag of `($dx, $dy)` from `($x, $y)`, in ten steps.
    function Send-Drag($x, $y, $dx, $dy) {
        Move-Pointer $x $y
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        # The press has to reach the widget before the first step: a step that comes first is
        # lost to the drag, five pixels of fifty.
        Start-Sleep -Milliseconds 150
        foreach ($step in 1..10) {
            [WidgetCheck]::SetCursorPos($x + [int]($dx * $step / 10), $y + [int]($dy * $step / 10)) | Out-Null
            Start-Sleep -Milliseconds 30
        }
        Start-Sleep -Milliseconds 100
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 600
    }
    function Test-Frame($name, $frame, $expected) {
        $close = $true
        foreach ($i in 0..3) { if ([Math]::Abs($frame[$i] - $expected[$i]) -gt 2) { $close = $false } }
        Test-That "$name`: $($frame -join ' '), expected $($expected -join ' ')" $close
    }
    Test-That 'the edges'' copy shows its widget' ($widget -ne [IntPtr]::Zero)
    if ($widget -ne [IntPtr]::Zero) {
        $foregroundBefore = [WidgetCheck]::GetForegroundWindow()
        $f0 = Get-Frame
        $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
        $middle = [int]($f0[0] + $f0[2] / 2)
        Move-Pointer $middle ($f0[1] + [int]($f0[3] / 2))
        $plainBottom = [WidgetCheck]::Strip($widget, $false); $plainTop = [WidgetCheck]::Strip($widget, $true)
        Move-Pointer $middle ($f0[1] + $f0[3] - 2)
        $litBottom = [WidgetCheck]::Strip($widget, $false); $litTop = [WidgetCheck]::Strip($widget, $true)
        [WidgetCheck]::Shot($widget, $EdgePicture)
        "picture with the bottom edge lit: $EdgePicture"
        Test-That 'a pointer resting on the bottom edge lights it, and the top stays dark' (
            $litBottom -ne $plainBottom -and $litTop -eq $plainTop)
        Move-Pointer $middle ($f0[1] + [int]($f0[3] / 2))
        Test-That 'off the edge the light goes out' ([WidgetCheck]::Strip($widget, $false) -eq $plainBottom)
        # The left edge beside the first row: the edge's cursor, and no card for the row. The
        # cursor follows a move later than the light: a pointer that jumps onto the edge still
        # shows the move cursor, and the edge's one from the next pixel on.
        Move-Pointer ($f0[0] + 2) ($f0[1] + [int](23 * $scale))
        [WidgetCheck]::SetCursorPos($f0[0] + 3, $f0[1] + [int](23 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 300
        Test-That 'on the left edge the pointer shows the cursor that resizes sideways' ([WidgetCheck]::CursorIs(32644))
        Start-Sleep -Milliseconds 1000
        Test-That 'a pointer resting on the edge beside a row opens no card' ([WidgetCheck]::CardOf($process.Id) -eq [IntPtr]::Zero)
        # A press and release on an edge with no move changes nothing: no size in the file, and the
        # height still follows the sessions.
        Move-Pointer $middle ($f0[1] + $f0[3] - 2)
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 500
        $values = Get-Content -Raw (Join-Path $appFolder 'settings.json') | ConvertFrom-Json
        Test-That 'a click on an edge leaves the widget and the file as they were' (
            "$(Get-Frame)" -eq "$f0" -and $null -eq $values.widgetWidth)
        Send-Hook 'Stop' "{`"session_id`":`"abababab-abab-4bab-8bab-abababababab`",`"cwd`":`"C:\\work\\edges`",`"hook_event_name`":`"Stop`"}"
        Start-Sleep -Milliseconds 1500
        Test-Frame 'after a click on an edge a new session still grows the widget' (Get-Frame) @($f0[0], $f0[1], $f0[2], ($f0[3] + [int][Math]::Round(26 * $scale)))
        $f0 = Get-Frame
        $middle = [int]($f0[0] + $f0[2] / 2)

        Send-Drag $middle ($f0[1] + $f0[3] - 2) 0 40
        $f1 = Get-Frame
        Test-Frame 'a drag of the bottom edge by +40 grows the widget down' $f1 @($f0[0], $f0[1], $f0[2], ($f0[3] + 40))
        # Inwards: the widget opens at the screen's right, where the pointer can go no further out.
        Send-Drag ($f1[0] + $f1[2] - 2) ($f1[1] + [int]($f1[3] / 2)) (-50) 0
        $f2 = Get-Frame
        Test-Frame 'a drag of the right edge by -50 narrows it from the right' $f2 @($f1[0], $f1[1], ($f1[2] - 50), $f1[3])
        Send-Drag ($f2[0] + 2) ($f2[1] + 2) 20 10
        $f3 = Get-Frame
        Test-Frame 'a drag of the top-left corner by +20, +10 moves both its sides' $f3 @(($f2[0] + 20), ($f2[1] + 10), ($f2[2] - 20), ($f2[3] - 10))
        $foregroundNow = [WidgetCheck]::GetForegroundWindow()
        $names = @($foregroundBefore, $foregroundNow) | ForEach-Object {
            $owner = Get-Process -Id ([WidgetCheck]::ProcessOf($_)) -ErrorAction SilentlyContinue
            if ($owner) { $owner.ProcessName } else { 'none' }
        }
        Test-That "the resize left the foreground where it was: $($names -join ' -> ')" ($foregroundNow -eq $foregroundBefore)
        Test-Style $widget 'after a resize'
        Send-Drag ($f3[0] + [int]($f3[2] / 2)) ($f3[1] + 2) 0 300
        $f4 = Get-Frame
        $least = [int][Math]::Round(66 * $scale)
        Test-Frame 'the top edge dragged far down stops at the least height, the bottom held still' $f4 @($f3[0], ($f3[1] + $f3[3] - $least), $f3[2], $least)
        $values = Get-Content -Raw (Join-Path $appFolder 'settings.json') | ConvertFrom-Json
        Test-That "the file keeps the size in logical pixels and ends the following: $($values.widgetWidth) by $($values.widgetHeight), following $($values.widgetSizeFollowsSessions)" (
            [Math]::Abs($values.widgetWidth * $scale - $f4[2]) -le 1 -and [Math]::Abs($values.widgetHeight * $scale - $f4[3]) -le 1 -and
            $values.widgetSizeFollowsSessions -eq $false -and $values.widgetOriginX -eq $f4[0] -and $values.widgetOriginY -eq $f4[1])
        Send-Drag ($f4[0] + [int]($f4[2] / 2)) ($f4[1] + [int]($f4[3] / 2)) (-40) 20
        $f5 = Get-Frame
        Test-Frame 'a drag from the middle still moves the widget whole' $f5 @(($f4[0] - 40), ($f4[1] + 20), $f4[2], $f4[3])
        Send-Hook 'Stop' "{`"session_id`":`"ffffffff-ffff-4fff-8fff-ffffffffffff`",`"cwd`":`"C:\\work\\edges`",`"hook_event_name`":`"Stop`"}"
        Start-Sleep -Milliseconds 1500
        Test-Frame 'a new session leaves a size chosen by hand alone' (Get-Frame) $f5

        # A new start opens at that size and place; with `lockWidgetSize` an edge neither lights
        # nor resizes, and a press there moves the widget like one in the middle.
        $process.Kill(); $process.WaitForExit()
        $process = [System.Diagnostics.Process]::Start($start)
        Start-Sleep -Milliseconds 1500
        Send-Hook 'Stop' "{`"session_id`":`"dddddddd-dddd-4ddd-8ddd-dddddddddddd`",`"cwd`":`"C:\\work\\edges`",`"hook_event_name`":`"Stop`"}"
        Start-Sleep -Milliseconds 1500
        $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
        Test-Frame 'a new start opens at the size and the place the file keeps' (Get-Frame) $f5
        $process.Kill(); $process.WaitForExit()
        $file = Join-Path $appFolder 'settings.json'
        $values = Get-Content -Raw $file | ConvertFrom-Json
        $values | Add-Member -Force -NotePropertyName lockWidgetSize -NotePropertyValue $true
        [IO.File]::WriteAllText($file, ($values | ConvertTo-Json), (New-Object System.Text.UTF8Encoding $false))
        $process = [System.Diagnostics.Process]::Start($start)
        Start-Sleep -Milliseconds 1500
        Send-Hook 'Stop' "{`"session_id`":`"dddddddd-dddd-4ddd-8ddd-dddddddddddd`",`"cwd`":`"C:\\work\\edges`",`"hook_event_name`":`"Stop`"}"
        Start-Sleep -Milliseconds 1500
        $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
        $f6 = Get-Frame
        $middle = [int]($f6[0] + $f6[2] / 2)
        Move-Pointer $middle ($f6[1] + [int]($f6[3] / 2))
        $plainBottom = [WidgetCheck]::Strip($widget, $false)
        Move-Pointer $middle ($f6[1] + $f6[3] - 2)
        Test-That 'with the size locked the bottom edge stays dark under the pointer' ([WidgetCheck]::Strip($widget, $false) -eq $plainBottom)
        Send-Drag $middle ($f6[1] + $f6[3] - 2) 0 40
        Test-Frame 'with the size locked a drag of the bottom edge moves the widget instead' (Get-Frame) @($f6[0], ($f6[1] + 40), $f6[2], $f6[3])
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
    }

    # The waiting beacon (`src/beacon.rs`): a copy with `showsFullScreenDot` on and the widget off,
    # and a session waiting for a person. No beacon while nothing is in full screen — the case a
    # window of the desktop or an overlay counted as full screen would fail; one over the
    # check's own full-screen window, in the top right corner, whose click opens the list of
    # waiting chats over that window, until another one is chosen; none once it closes. With `allModes` it stands
    # without full screen, and goes when nobody waits.
    $process.Kill(); $process.WaitForExit()
    $file = Join-Path $appFolder 'settings.json'
    [IO.File]::WriteAllText($file, '{"showsFullScreenDot": true, "showsWidget": false}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    $waiter = '12121212-1212-4212-8212-121212121212'
    Send-Hook 'PermissionRequest' "{`"session_id`":`"$waiter`",`"cwd`":`"C:\\work\\beacon`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
    Start-Sleep -Milliseconds 2500
    Test-That 'with nothing in full screen the beacon stands on no screen' ([WidgetCheck]::Titled($process.Id, 'Agent Watch beacon') -eq [IntPtr]::Zero)
    $full = Start-FullScreen $false 13000
    Test-That 'the check''s full-screen window holds the foreground for the beacon' ($full -ne [IntPtr]::Zero)
    Start-Sleep -Milliseconds 1500
    $beacon = [WidgetCheck]::Titled($process.Id, 'Agent Watch beacon')
    Test-That 'over a full-screen window the beacon stands' ($beacon -ne [IntPtr]::Zero)
    if ($full -ne [IntPtr]::Zero -and $beacon -ne [IntPtr]::Zero) {
        [WidgetCheck]::GetWindowRect($beacon, [ref]$r) | Out-Null
        $screen = [WidgetCheck]::PrimaryBounds()
        $scale = [WidgetCheck]::GetDpiForWindow($beacon) / 96
        $side = [int][Math]::Round(44 * $scale)
        Test-That "it stands 28 in from the screen's right and 4 down, $side square: $($screen.R - $r.R) in, $($r.T - $screen.T) down, $($r.R - $r.L) by $($r.B - $r.T)" (
            [Math]::Abs($screen.R - $r.R - 28 * $scale) -le 1 -and [Math]::Abs($r.T - $screen.T - 4 * $scale) -le 1 -and
            $r.R - $r.L -eq $side -and $r.B - $r.T -eq $side)
        $bx = [int](($r.L + $r.R) / 2); $by = [int](($r.T + $r.B) / 2)
        Test-That 'the beacon lies over the full-screen window' ([WidgetCheck]::At($bx, $by) -eq $beacon)
        Test-Style $beacon 'on the beacon'
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($beacon)
        $spoken = @($root) + @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) |
            ForEach-Object { $_.Current.Name } | Where-Object { $_ -match 'waiting' }
        Test-That "a screen reader hears the exact count: $spoken" ($spoken -contains '1 chat waiting for a reply')
        [WidgetCheck]::Shot($beacon, $BeaconPicture)
        "picture of the beacon: $BeaconPicture"
        $before = [WidgetCheck]::Digest($beacon)
        Start-Sleep -Milliseconds 400
        # With "Animation effects" off, as Windows Sandbox starts, the light stands at the top.
        $animates = 1
        [WidgetCheck]::SystemParametersInfo(0x1042, 0, [ref]$animates, 0) | Out-Null
        if ($animates -ne 0) {
            Test-That 'the light goes round: two pictures 0.4 s apart differ' ([WidgetCheck]::Digest($beacon) -ne $before)
        } else {
            Test-That 'with animation effects off the light stands still: two pictures 0.4 s apart are the same' ([WidgetCheck]::Digest($beacon) -eq $before)
        }
        $process.Refresh(); $orbitFrom = $process.TotalProcessorTime
        Start-Sleep -Seconds 3
        $process.Refresh()
        "processor with the beacon's light going round: {0:N1}% of one core" -f (($process.TotalProcessorTime - $orbitFrom).TotalMilliseconds / 30)
        [WidgetCheck]::SetCursorPos($bx, $by) | Out-Null
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 1200
        $list = [WidgetCheck]::Titled($process.Id, 'Agent Watch')
        Test-That 'a click on the beacon opens the waiting chats and leaves the widget off' (
            (Get-Tab $list) -eq 'Projects & Recent' -and [WidgetCheck]::Titled($process.Id, 'Agent Watch widget') -eq [IntPtr]::Zero)
        Test-That 'the waiting chats take the foreground' ([WidgetCheck]::GetForegroundWindow() -eq $list)
        Test-That 'and float over the full-screen window' ([bool]([WidgetCheck]::GetWindowLong($list, -20) -band 0x8))
        # A press on the full-screen window, in the bottom left corner the list does not reach.
        [WidgetCheck]::SetCursorPos($screen.L + 4, $screen.B - 4) | Out-Null
        Start-Sleep -Milliseconds 200
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 600
        Test-That 'once another window is chosen the list floats no more and lies under it' (
            [WidgetCheck]::GetForegroundWindow() -eq $full -and -not ([WidgetCheck]::GetWindowLong($list, -20) -band 0x8) -and
            [WidgetCheck]::At([int](($screen.L + $screen.R) / 2), [int](($screen.T + $screen.B) / 2)) -eq $full)
    }
    $script:fullScreen.WaitForExit(15000) | Out-Null
    Start-Sleep -Milliseconds 1800
    Test-That 'once the full-screen window closes the beacon goes' ([WidgetCheck]::Titled($process.Id, 'Agent Watch beacon') -eq [IntPtr]::Zero)
    $process.Kill(); $process.WaitForExit()
    [IO.File]::WriteAllText($file, '{"showsFullScreenDot": true, "waitingBeaconScope": "allModes"}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    Send-Hook 'PermissionRequest' "{`"session_id`":`"$waiter`",`"cwd`":`"C:\\work\\beacon`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
    Start-Sleep -Milliseconds 2500
    Test-That 'with allModes the beacon stands without full screen' ([WidgetCheck]::Titled($process.Id, 'Agent Watch beacon') -ne [IntPtr]::Zero)
    # Its menu, by a real right click. A Codex thread that asked a question while it works on waits
    # beside Claude's permission: Down and Enter choose the reset, which leaves the permission and
    # the beacon with it; the reset is then disabled, and the next line opens the settings.
    function Open-BeaconMenu {
        $box = New-Object WidgetCheck+RECT
        [WidgetCheck]::GetWindowRect($beacon, [ref]$box) | Out-Null
        [WidgetCheck]::SetCursorPos([int](($box.L + $box.R) / 2), [int](($box.T + $box.B) / 2)) | Out-Null
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::mouse_event(0x8, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x10, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800
        [WidgetCheck]::MenuTexts($process.Id)
    }
    function Get-BeaconCount {
        @([System.Windows.Automation.AutomationElement]::FromHandle($beacon).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            ForEach-Object { $_.Current.Name } | Where-Object { $_ -match 'waiting for a reply' })[0]
    }
    $beacon = [WidgetCheck]::Titled($process.Id, 'Agent Watch beacon')
    if ($beacon -ne [IntPtr]::Zero) {
        Add-Type -AssemblyName System.Windows.Forms
        $settingsLine = "Waiting Beacon Settings$([char]0x2026)"
        $asker = '019a2b3c-1212-7212-8212-121212121212'
        $asked = Join-Path $support ".codex\sessions\rollout-$asker.jsonl"
        New-Item -ItemType Directory -Force (Split-Path $asked) | Out-Null
        [IO.File]::WriteAllText($asked, "{`"type`":`"session_meta`",`"payload`":{`"id`":`"$asker`",`"thread_source`":`"user`",`"source`":`"cli`"}}`n", (New-Object System.Text.UTF8Encoding $false))
        Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$asker`",`"transcript_path`":`"$($asked.Replace('\', '\\'))`",`"cwd`":`"C:\\work\\asker`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task`"}" 'codex'
        Start-Sleep -Milliseconds 500
        $stamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
        [IO.File]::AppendAllText($asked, "{`"type`":`"event_msg`",`"timestamp`":`"$stamp`",`"payload`":{`"type`":`"item_completed`",`"item`":{`"type`":`"AgentMessage`",`"id`":`"call_1`",`"delivery`":`"async`",`"questions`":[{`"title`":`"Which one?`"}]}}}`n", (New-Object System.Text.UTF8Encoding $false))
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while ($clock.Elapsed.TotalSeconds -lt 15 -and (Get-BeaconCount) -ne '2 chats waiting for a reply') { Start-Sleep -Milliseconds 250 }
        Test-That "a question Codex asked while it works joins the permission on the beacon: $(Get-BeaconCount)" ((Get-BeaconCount) -eq '2 chats waiting for a reply')
        $lines = Open-BeaconMenu
        Test-That "the beacon's menu offers the reset first: $lines" ($lines -eq "Reset Beacon | $settingsLine")
        [System.Windows.Forms.SendKeys]::SendWait('{DOWN}{ENTER}')
        Start-Sleep -Milliseconds 1200
        Test-That "the reset forgets the question and leaves the permission: $(Get-BeaconCount)" ((Get-BeaconCount) -eq '1 chat waiting for a reply')
        $lines = Open-BeaconMenu
        Test-That "with no question left the reset is disabled and says why: $lines" ($lines -eq "[Reset Beacon: No Codex Questions] | $settingsLine")
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        Start-Sleep -Milliseconds 300
        Send-Hook 'Stop' "{`"session_id`":`"$asker`",`"cwd`":`"C:\\work\\asker`",`"hook_event_name`":`"Stop`"}" 'codex'
        Open-BeaconMenu | Out-Null
        # From the end: whether Down stops at a disabled line is the menu's business.
        [System.Windows.Forms.SendKeys]::SendWait('{UP}{ENTER}')
        Start-Sleep -Milliseconds 1500
        $page = [WidgetCheck]::Titled($process.Id, 'Agent Watch')
        $heading = if ($page -ne [IntPtr]::Zero) {
            [System.Windows.Automation.AutomationElement]::FromHandle($page).FindFirst(
                [System.Windows.Automation.TreeScope]::Descendants,
                (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, 'Show waiting beacon')))
        }
        Test-That 'a right click on the beacon has a menu that opens its settings' ([bool]$heading)
        # Off the beacon's place: the next copy's widget may open under it, and would hold its rows.
        [WidgetCheck]::SetCursorPos(40, 400) | Out-Null
    }
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$waiter`",`"cwd`":`"C:\\work\\beacon`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Go on`"}"
    Start-Sleep -Milliseconds 1500
    Test-That 'once nobody waits the beacon goes' ([WidgetCheck]::Titled($process.Id, 'Agent Watch beacon') -eq [IntPtr]::Zero)
    # The icon's menu stays as it opened while it is on the screen: a session that comes meanwhile
    # would move its lines, and the click on Quit would fall on another one. The new session,
    # one that is done, as the menu lists only those and the waiting ones by default, is there when
    # the menu is opened again. Up with nothing chosen goes to the last line, Quit.
    [WidgetCheck]::PressIcon($process.Id)
    Start-Sleep -Milliseconds 900
    $opened = [WidgetCheck]::MenuLines($process.Id)
    Send-Hook 'Stop' "{`"session_id`":`"13131313-1313-4313-8313-131313131313`",`"cwd`":`"C:\\work\\menu-one`",`"hook_event_name`":`"Stop`"}"
    Start-Sleep -Milliseconds 1200
    $held = [WidgetCheck]::MenuLines($process.Id)
    Test-That "the icon's menu keeps its lines while it is open: $opened, then $held" ($opened -gt 5 -and $held -eq $opened)
    [WidgetCheck]::MenuKey($process.Id, 0x1B)
    Start-Sleep -Milliseconds 1200
    [WidgetCheck]::PressIcon($process.Id)
    Start-Sleep -Milliseconds 900
    $later = [WidgetCheck]::MenuLines($process.Id)
    Test-That "opened again it has the session that came: $later" ($later -eq $opened + 1)
    Send-Hook 'Stop' "{`"session_id`":`"14141414-1414-4414-8414-141414141414`",`"cwd`":`"C:\\work\\menu-two`",`"hook_event_name`":`"Stop`"}"
    Start-Sleep -Milliseconds 1200
    [WidgetCheck]::MenuKey($process.Id, 0x26)
    [WidgetCheck]::MenuKey($process.Id, 0x0D)
    # The settings window is still open and was read as a screen reader reads it: the app once
    # quit from here with a crash, which only the exit code told.
    $quit = $process.WaitForExit(5000)
    $code = if ($quit) { $process.ExitCode } else { 'none' }
    Test-That "Quit quits cleanly, with a session come since the menu was opened: exit code $code" ($quit -and $code -eq 0)
    if ($process.HasExited) { $process = [System.Diagnostics.Process]::Start($start) }
    # Rows hold their places while the pointer is over the widget, as Swift's do: in the order by
    # recent activity a session heard from goes on top, but not under a hand about to click it.
    # Once the pointer leaves, the list takes the order's places.
    $process.Kill(); $process.WaitForExit()
    [IO.File]::WriteAllText($file, '{"sessionOrder": "recentActivity"}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    $held = @('aaaaaaaa-1111-4111-8111-111111111111', 'bbbbbbbb-2222-4222-8222-222222222222', 'cccccccc-3333-4333-8333-333333333333')
    foreach ($index in 0..2) {
        $name = @('hold-a', 'hold-b', 'hold-c')[$index]
        Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$($held[$index])`",`"cwd`":`"C:\\work\\$name`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Go`"}"
        Start-Sleep -Milliseconds 400
    }
    Start-Sleep -Milliseconds 1200
    # The three projects in the order their rows stand, top first.
    function Get-HeldOrder {
        $order = @()
        foreach ($name in (Get-RowNames $process.Id)) {
            foreach ($project in 'hold-a', 'hold-b', 'hold-c') {
                if ($name -like "*$project*") { $order += $project }
            }
        }
        $order -join ','
    }
    $before = Get-HeldOrder
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    $box = New-Object WidgetCheck+RECT
    [WidgetCheck]::GetWindowRect($widget, [ref]$box) | Out-Null
    [WidgetCheck]::SetCursorPos([int](($box.L + $box.R) / 2), $box.B - [int](10 * $scale)) | Out-Null
    Start-Sleep -Milliseconds 600
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$($held[0])`",`"cwd`":`"C:\\work\\hold-a`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Again`"}"
    Start-Sleep -Milliseconds 1500
    $under = Get-HeldOrder
    Test-That "rows hold their places under the pointer though hold-a was heard from: $before, then $under" ($before -eq 'hold-c,hold-b,hold-a' -and $under -eq $before)
    [WidgetCheck]::SetCursorPos($box.L - [int](200 * $scale), $box.B + [int](200 * $scale)) | Out-Null
    Start-Sleep -Milliseconds 1500
    $after = Get-HeldOrder
    Test-That "once the pointer leaves, hold-a goes on top: $after" ($after -eq 'hold-a,hold-c,hold-b')
    # The list past eight rows (`src/overflow.rs`): a copy with ten sessions, the ninth waiting for
    # a person. The widget stops at eight rows, a counter below names the two out of sight and the
    # one that needs you, and a wheel notch over the widget scrolls the list without taking the
    # foreground. After the scroll the card and a click on a `×` go to the row shown under the
    # pointer, not to the one that stood there before; a list a row shorter lands as far down as it
    # now goes. A size chosen by hand keeps its height and scrolls too.
    function Get-Counters($window) {
        $found = @{ above = ''; below = '' }
        $all = [System.Windows.Automation.AutomationElement]::FromHandle($window).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        foreach ($element in $all) {
            $name = $element.Current.Name
            if ($name -match '^(\+.+) (above|below)$') { $found[$Matches[2]] = $Matches[1] }
        }
        $found
    }
    # The rows a screen reader finds over a point of the screen, and the stand-ins a pixel high of
    # the rows out of sight.
    function Get-ListItems($window) {
        [System.Windows.Automation.AutomationElement]::FromHandle($window).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::ListItem)))
    }
    function Get-RowAt($window, $y) {
        foreach ($item in (Get-ListItems $window)) {
            $box = $item.Current.BoundingRectangle
            if ($box.Height -gt 2 -and $box.Top -le $y -and $box.Bottom -gt $y) { return $item.Current.Name }
        }
        ''
    }
    # A middle dot, which this file cannot hold as itself: Windows PowerShell 5.1 reads a file
    # without a byte-order mark in the system's code page.
    $dot = [char]0x00B7
    $process.Kill(); $process.WaitForExit()
    [IO.File]::WriteAllText($file, '{}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    $long = @()
    foreach ($n in 1..10) {
        $id = '565656{0:D2}-5656-4656-8656-5656565656{0:D2}' -f $n
        $long += $id
        if ($n -eq 9) {
            Send-Hook 'PermissionRequest' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\project$n`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
        } else {
            Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\project$n`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task $n`"}"
        }
    }
    Start-Sleep -Milliseconds 1500
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    Test-That 'the long list''s copy shows its widget' ($widget -ne [IntPtr]::Zero)
    if ($widget -ne [IntPtr]::Zero) {
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
        $eight = [int][Math]::Round(248 * $scale)
        Test-That "ten rows make the widget eight rows high: $($r.B - $r.T), expected $eight" ([Math]::Abs($r.B - $r.T - $eight) -le 1)
        # As with the buttons, the tree may not have the counters yet: read until it does.
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            $counters = Get-Counters $widget
            if ($counters.below) { break }
            Start-Sleep -Milliseconds 250
        } while ($clock.Elapsed.TotalSeconds -lt 4)
        Test-That "below the list a counter names the two rows out of sight and the one that needs you: '$($counters.below)', above '$($counters.above)'" (
            $counters.below -eq "+2 $dot 1 needs you" -and $counters.above -eq '')
        $names = Get-RowNames $process.Id
        Test-That "a screen reader still finds every row, once each, the two out of sight as well: $($names.Count)" (
            $names.Count -eq 10 -and @($names | Select-Object -Unique).Count -eq 10)
        $foregroundLong = [WidgetCheck]::GetForegroundWindow()
        $thirdY = $r.T + [int]((6 + 26 * 3 + 13) * $scale)
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 300
        $away = [WidgetCheck]::ScrollBar($widget)
        [WidgetCheck]::SetCursorPos($r.L + [int](150 * $scale), $thirdY) | Out-Null
        Start-Sleep -Milliseconds 400
        $atTop = [WidgetCheck]::ScrollBar($widget)
        # One notch down, as a wheel sends it: 120 below zero.
        [WidgetCheck]::mouse_event(0x800, 0, 0, [BitConverter]::ToUInt32([BitConverter]::GetBytes([int]-120), 0), [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 1500
        $counters = Get-Counters $widget
        Test-That "a wheel notch down scrolls the list to its end: above '$($counters.above)', below '$($counters.below)'" (
            $counters.above -eq '+2' -and $counters.below -eq '')
        # Eight rows of ten: the bar is four fifths of the 208 beside them, give or take the pixel
        # its round ends fade in.
        $atEnd = [WidgetCheck]::ScrollBar($widget)
        [WidgetCheck]::Shot($widget, ($Picture -replace '\.png$', '-scrolled.png'))
        Test-That "a scroll bar stands at the top while the pointer is over the list, then at its end, and is gone without the pointer: '$away', '$atTop', '$atEnd'" (
            $away -eq '' -and $atTop -match '^[67]-17[123]$' -and $atEnd -match '^4[789]-21[34]$')
        Test-That 'the wheel left the foreground where it was' ([WidgetCheck]::GetForegroundWindow() -eq $foregroundLong)
        $card = [WidgetCheck]::CardOf($process.Id)
        Test-That 'on the scrolled list a resting pointer opens a card' ($card -ne [IntPtr]::Zero)
        if ($card -ne [IntPtr]::Zero) {
            $cardRect = New-Object WidgetCheck+RECT
            [WidgetCheck]::GetWindowRect($card, [ref]$cardRect) | Out-Null
            $rowBottom = $r.T + [int]((6 + 26 * 4) * $scale)
            Test-That "the card stands under the row shown there: $($cardRect.T - $rowBottom) pixels below it" (
                $cardRect.T -ge $rowBottom -and $cardRect.T - $rowBottom -le [int](8 * $scale))
            $folder = [regex]::Match((Get-RowAt $widget $thirdY), 'project\d+').Value
            $said = ([System.Windows.Automation.AutomationElement]::FromHandle($card).FindAll(
                [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                ForEach-Object { $_.Current.Name }) -join ' '
            Test-That "the card is the session of the row shown there, $folder" ($folder -ne '' -and $said -match "\b$folder\b")
        }
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 600
        foreach ($n in 1..10) {
            Send-Hook 'SessionEnd' "{`"session_id`":`"$($long[$n - 1])`",`"cwd`":`"C:\\work\\project$n`",`"hook_event_name`":`"SessionEnd`",`"reason`":`"other`"}"
        }
        Start-Sleep -Milliseconds 1500
        $shown = Get-RowAt $widget $thirdY
        [WidgetCheck]::SetCursorPos($r.R - [int](20 * $scale), $thirdY) | Out-Null
        Start-Sleep -Milliseconds 400
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 400
        $after = Get-RowNames $process.Id
        Test-That "after the scroll a click on the fourth row's × takes the row shown there, '$shown', and no other: $($after.Count) left" (
            $after.Count -eq 9 -and $after -notcontains $shown)
        $counters = Get-Counters $widget
        Test-That "a row fewer, the list lands as far down as it now goes: above '$($counters.above)', below '$($counters.below)'" (
            $counters.above -eq '+1' -and $counters.below -eq '')
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        Test-That "nine rows keep the widget eight rows high: $($r.B - $r.T)" ([Math]::Abs($r.B - $r.T - $eight) -le 1)
        $standIn = @(Get-ListItems $widget | Where-Object { $_.Current.BoundingRectangle.Height -le 2 })
        if ($standIn.Count -gt 0) {
            $standIn[0].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
            Start-Sleep -Milliseconds 800
        }
        $counters = Get-Counters $widget
        Test-That "a screen reader that presses the row out of sight above brings it into view: $($standIn.Count) stand-in, above '$($counters.above)', below '$($counters.below)'" (
            $standIn.Count -eq 1 -and $counters.above -eq '' -and $counters.below -eq '+1')
        # Down again, a row fewer so the list fits, then two more sessions: the list opens at its top.
        [WidgetCheck]::SetCursorPos($r.L + [int](150 * $scale), $thirdY) | Out-Null
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::mouse_event(0x800, 0, 0, [BitConverter]::ToUInt32([BitConverter]::GetBytes([int]-120), 0), [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 600
        [WidgetCheck]::SetCursorPos($r.R - [int](20 * $scale), $r.T + [int]((6 + 13) * $scale)) | Out-Null
        Start-Sleep -Milliseconds 400
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        $fits = (Get-RowNames $process.Id).Count
        foreach ($n in 11..12) {
            Send-Hook 'UserPromptSubmit' "{`"session_id`":`"565656$n-5656-4656-8656-5656565656$n`",`"cwd`":`"C:\\work\\project$n`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task $n`"}"
        }
        Start-Sleep -Milliseconds 1500
        $counters = Get-Counters $widget
        Test-That "a list that shrank to fit after a scroll and grew again opens at its top: $fits rows, then above '$($counters.above)', below '$($counters.below)'" (
            $fits -eq 8 -and $counters.above -eq '' -and $counters.below -eq '+2')
    }
    $process.Kill(); $process.WaitForExit()
    [IO.File]::WriteAllText($file, '{"widgetWidth": 200, "widgetHeight": 120, "widgetSizeFollowsSessions": false}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    foreach ($n in 1..10) {
        $id = '787878{0:D2}-7878-4878-8878-7878787878{0:D2}' -f $n
        Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\hand$n`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task $n`"}"
    }
    Start-Sleep -Milliseconds 1500
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    if ($widget -ne [IntPtr]::Zero) {
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
        $counters = Get-Counters $widget
        Test-That "a height chosen by hand stays with ten rows and scrolls: $($r.B - $r.T), below '$($counters.below)'" (
            [Math]::Abs($r.B - $r.T - [int][Math]::Round(120 * $scale)) -le 1 -and $counters.below -eq '+7')
        # A working row with every counter, in the narrowest widget: it says less and stays inside.
        $id = '78787801-7878-4878-8878-787878787801'
        foreach ($call in @('Bash', 'Read')) {
            Send-Hook 'PreToolUse' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\hand1`",`"hook_event_name`":`"PreToolUse`",`"tool_name`":`"$call`",`"tool_use_id`":`"narrow$call`",`"tool_input`":{`"command`":`"npm test`"}}"
        }
        Send-Hook 'SubagentStart' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\hand1`",`"hook_event_name`":`"SubagentStart`",`"agent_id`":`"narrow`"}"
        Start-Sleep -Milliseconds 800
        # Off the widget: a row under the pointer is washed to its end.
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 400
        $past = @(0..2 | ForEach-Object { [WidgetCheck]::PastTheRow($widget, $_) })
        Test-That "in the narrowest widget no row runs past its end: $($past -join ', ') pixels" (($past | Measure-Object -Sum).Sum -eq 0)
        [WidgetCheck]::Shot($widget, ($Picture -replace '\.png$', '-narrow.png'))
        $buttons = @([System.Windows.Automation.AutomationElement]::FromHandle($widget).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            ForEach-Object { $_.Current.Name } | Where-Object { $_ -in @('Open Projects', 'Open Settings') })
        Test-That "a screen reader still finds both buttons under it: $($buttons -join ', ')" ($buttons.Count -eq 2)
        # Scrolled to the middle, with a session that waits past either end: both counters and both
        # buttons share the strip, and none lies on another.
        foreach ($n in 1, 10) {
            $id = '787878{0:D2}-7878-4878-8878-7878787878{0:D2}' -f $n
            Send-Hook 'PermissionRequest' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\hand$n`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
        }
        [WidgetCheck]::SetCursorPos($r.L + [int](100 * $scale), $r.T + [int](45 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 400
        [WidgetCheck]::mouse_event(0x800, 0, 0, [BitConverter]::ToUInt32([BitConverter]::GetBytes([int]-120), 0), [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800
        $strip = @([System.Windows.Automation.AutomationElement]::FromHandle($widget).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object { $_.Current.Name -match '^Open (Projects|Settings)$|^\+.+ (above|below)$' } |
            ForEach-Object { [pscustomobject]@{ Name = $_.Current.Name; Left = $_.Current.BoundingRectangle.Left; Right = $_.Current.BoundingRectangle.Right } } |
            Sort-Object Left)
        $apart = $true
        for ($k = 1; $k -lt $strip.Count; $k++) { if ($strip[$k].Left -lt $strip[$k - 1].Right) { $apart = $false } }
        Test-That "in the narrowest strip nothing lies on another: $(($strip | ForEach-Object { "$($_.Name) $($_.Left)-$($_.Right)" }) -join ', ')" (
            $strip.Count -eq 4 -and @($strip | Where-Object { $_.Name -like '*1 needs you*' }).Count -eq 2 -and $apart)
        $said = @([System.Windows.Automation.AutomationElement]::FromHandle($widget).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object { $_.Current.Name -match '\+\d' } | ForEach-Object { $_.Current.Name })
        Test-That "a screen reader hears each counter once: $($said -join ', ')" ($said.Count -eq 2)
        [WidgetCheck]::Shot($widget, ($Picture -replace '\.png$', '-narrow-scrolled.png'))
    } else {
        Test-That 'the hand-sized copy shows its widget' $false
    }

    # The widget at another size (`widgetScale`, `src/style.rs`): at 200% and at 50% a copy with
    # ten sessions, the ninth waiting, is eight of its rows high and at least its floor wide; the
    # counter names the rows out of sight; a resting pointer opens the card under the row it rests
    # on, for that row's session; and once the sessions end, a click on a row's `x` takes that row
    # and no other. Every length is the tuned one times the size, rounded, as `src/style.rs` says.
    foreach ($size in 2.0, 0.5) {
        $process.Kill(); $process.WaitForExit()
        [IO.File]::WriteAllText($file, "{`"widgetScale`": $size}", (New-Object System.Text.UTF8Encoding $false))
        $process = [System.Diagnostics.Process]::Start($start)
        Start-Sleep -Milliseconds 1500
        $sized = @()
        foreach ($n in 1..10) {
            $id = '9{1}9{1}9{1}{0:D2}-9{1}9{1}-49{1}9-89{1}9-9{1}9{1}9{1}9{1}9{1}{0:D2}' -f $n, [int]($size * 2)
            $sized += $id
            if ($n -eq 9) {
                Send-Hook 'PermissionRequest' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\sized$n`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
            } else {
                Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$id`",`"cwd`":`"C:\\work\\sized$n`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task $n`"}"
            }
        }
        Start-Sleep -Milliseconds 1500
        $percent = [int]($size * 100)
        $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
        if ($widget -eq [IntPtr]::Zero) {
            Test-That "the copy at $percent% shows its widget" $false
            continue
        }
        [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
        $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
        # Rounded half away from zero, as the core's `points`.
        $row = [Math]::Round(26 * $size, [MidpointRounding]::AwayFromZero)
        $pad = [Math]::Round(6 * $size, [MidpointRounding]::AwayFromZero)
        $inset = [Math]::Round(4 * $size, [MidpointRounding]::AwayFromZero)
        $cross = [Math]::Round(26 * $size, [MidpointRounding]::AwayFromZero)
        $wide = [Math]::Max(380, [Math]::Round(200 * $size, [MidpointRounding]::AwayFromZero))
        $high = 2 * $pad + 8 * $row + [Math]::Max(21, [Math]::Round(20 * $size, [MidpointRounding]::AwayFromZero)) + 7
        Test-That "at $percent% ten rows make the widget eight of its rows high and its width: $($r.R - $r.L) by $($r.B - $r.T), expected $([int][Math]::Round($wide * $scale)) by $([int][Math]::Round($high * $scale))" (
            [Math]::Abs($r.B - $r.T - $high * $scale) -le 1 -and [Math]::Abs($r.R - $r.L - $wide * $scale) -le 1)
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            $counters = Get-Counters $widget
            if ($counters.below) { break }
            Start-Sleep -Milliseconds 250
        } while ($clock.Elapsed.TotalSeconds -lt 4)
        Test-That "at $percent% the counter below names the two rows out of sight and the one that needs you: '$($counters.below)'" (
            $counters.below -eq "+2 $dot 1 needs you" -and $counters.above -eq '')
        [WidgetCheck]::Shot($widget, ($Picture -replace '\.png$', "-scale$percent.png"))
        "picture of the widget at ${percent}%: $($Picture -replace '\.png$', "-scale$percent.png")"
        $thirdY = $r.T + [int](($pad + $row * 3 + $row / 2) * $scale)
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 300
        [WidgetCheck]::SetCursorPos($r.L + [int](($r.R - $r.L) / 3), $thirdY) | Out-Null
        Start-Sleep -Milliseconds 1200
        $card = [WidgetCheck]::CardOf($process.Id)
        Test-That "at $percent% a resting pointer opens a card" ($card -ne [IntPtr]::Zero)
        if ($card -ne [IntPtr]::Zero) {
            $cardRect = New-Object WidgetCheck+RECT
            [WidgetCheck]::GetWindowRect($card, [ref]$cardRect) | Out-Null
            $rowBottom = $r.T + [int](($pad + $row * 4) * $scale)
            $folder = [regex]::Match((Get-RowAt $widget $thirdY), 'sized\d+').Value
            $said = ([System.Windows.Automation.AutomationElement]::FromHandle($card).FindAll(
                [System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                ForEach-Object { $_.Current.Name }) -join ' '
            Test-That "at $percent% the card stands under the row the pointer rests on, for its session ${folder}: $($cardRect.T - $rowBottom) pixels below it" (
                $cardRect.T -ge $rowBottom -and $cardRect.T - $rowBottom -le [int](8 * $scale) -and
                $folder -ne '' -and $said -match "\b$folder\b")
        }
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 600
        foreach ($n in 1..10) {
            Send-Hook 'SessionEnd' "{`"session_id`":`"$($sized[$n - 1])`",`"cwd`":`"C:\\work\\sized$n`",`"hook_event_name`":`"SessionEnd`",`"reason`":`"other`"}"
        }
        # Until every row drawn is closed: only then does its x work.
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            Start-Sleep -Milliseconds 250
            $working = @((Get-DismissButtons $process.Id) | Where-Object { $_.Enabled }).Count
        } while ($working -lt 8 -and $clock.Elapsed.TotalSeconds -lt 6)
        Start-Sleep -Milliseconds 500
        $shown = Get-RowAt $widget $thirdY
        [WidgetCheck]::SetCursorPos($r.R - [int](($inset + $cross / 2) * $scale), $thirdY) | Out-Null
        Start-Sleep -Milliseconds 400
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800
        [WidgetCheck]::SetCursorPos($r.L - [int](60 * $scale), $r.B + [int](60 * $scale)) | Out-Null
        Start-Sleep -Milliseconds 400
        $after = Get-RowNames $process.Id
        Test-That "at $percent% a click on the fourth row's x takes that row, '$shown', and no other: $working worked, $($after.Count) left" (
            $shown -ne '' -and $after.Count -eq 9 -and $after -notcontains $shown)
    }

    # Headless runs (ADR-0021): a `codex exec` run, as its transcript's first record says, from a
    # stand-in that is a copy of cmd.exe named as Codex's program, wherever it lies.
    $codexBin = Join-Path $support 'codex-bin'
    New-Item -ItemType Directory -Force $codexBin | Out-Null
    $codexProgram = Join-Path $codexBin 'codex.exe'
    Copy-Item (Join-Path $env:SystemRoot 'System32\cmd.exe') $codexProgram
    $runSessions = Join-Path $support '.codex\sessions'
    New-Item -ItemType Directory -Force $runSessions | Out-Null
    function Start-Run($n) {
        $id = '7a7a7a{0:D2}-7a7a-4a7a-8a7a-7a7a7a7a7a{0:D2}' -f $n
        $transcript = Join-Path $runSessions "run$n.jsonl"
        [IO.File]::WriteAllText($transcript, "{`"type`":`"session_meta`",`"payload`":{`"id`":`"$id`",`"thread_source`":`"user`",`"source`":`"exec`"}}`n", (New-Object System.Text.UTF8Encoding $false))
        $hook = Join-Path $support "run$n-hook.json"
        $json = @{ session_id = $id; cwd = "C:\work\run$n"; hook_event_name = 'UserPromptSubmit'; prompt = 'Run'; transcript_path = $transcript } | ConvertTo-Json -Compress
        [IO.File]::WriteAllText($hook, $json, (New-Object System.Text.UTF8Encoding $false))
        $runStart = New-Object System.Diagnostics.ProcessStartInfo $codexProgram
        $runStart.Arguments = "/d /c `"`"$Sender`" --source codex --event UserPromptSubmit < `"$hook`" & ping -n 121 127.0.0.1 >nul`""
        $runStart.UseShellExecute = $false
        $runStart.CreateNoWindow = $true
        $runStart.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
        $runStart.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
        $runStart.EnvironmentVariables['CODEX_HOME'] = Join-Path $support '.codex'
        [System.Diagnostics.Process]::Start($runStart)
    }
    $process.Kill(); $process.WaitForExit()
    Remove-Item $file
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"7b7b7b7b-7b7b-4b7b-8b7b-7b7b7b7b7b7b`",`"cwd`":`"C:\\work\\person`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task`"}"
    $run1 = Start-Run 1
    Start-Sleep -Milliseconds 2500
    $names = Get-RowNames $process.Id
    Test-That "a headless run has no row until asked for: $($names.Count) row, $($names -join ' | ')" (
        $names.Count -eq 1 -and ($names -join '') -match 'person')
    $process.Kill(); $process.WaitForExit()
    # The first run lives on and would come back with the restart (`sessions-remembered.json`);
    # this case counts the second alone.
    Remove-Item (Join-Path $appFolder 'sessions-remembered.json') -ErrorAction SilentlyContinue
    [IO.File]::WriteAllText($file, '{"showsHeadlessRuns": true}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    $run2 = Start-Run 2
    Start-Sleep -Milliseconds 2500
    $names = Get-RowNames $process.Id
    Test-That "with showsHeadlessRuns on the run has its row: $($names -join ' | ')" (
        $names.Count -eq 1 -and ($names -join '') -match 'run2')

    # The question a click on a run puts, and its answers (ADR-0051), with real clicks.
    function Get-Question($id) {
        $root = [System.Windows.Automation.AutomationElement]::RootElement
        $mine = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $id)
        $question = @{ Texts = @() }
        foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $mine)) {
            foreach ($item in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
                $name = $item.Current.Name
                $type = $item.Current.ControlType
                if ($type -eq [System.Windows.Automation.ControlType]::Button -and ($name -eq 'Cancel' -or $name -eq 'End')) {
                    $box = $item.Current.BoundingRectangle
                    $question[$name] = @([int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2))
                } elseif ($type -eq [System.Windows.Automation.ControlType]::Text -and $name) {
                    $question.Texts += $name
                }
            }
        }
        $question
    }
    function Send-Click($x, $y) {
        Move-Pointer $x $y
        [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
        [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 1000
    }
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
    $rowY = $r.T + [int](19 * $scale)
    Send-Click ($r.L + [int](150 * $scale)) $rowY
    $question = Get-Question $process.Id
    Test-That "a click on a run asks to end it in one line, its height being one row's: $($question.Texts -join ' | ')" (
        $question.Cancel -and $question.End -and $question.Texts -contains 'Headless run. End it?')
    [WidgetCheck]::Shot($widget, $QuestionPicture)
    "picture of the question: $QuestionPicture"
    $before = Get-Frame
    Send-Drag ($r.L + [int](30 * $scale)) $rowY ([int](40 * $scale)) ([int](30 * $scale))
    $after = Get-Frame
    $question = Get-Question $process.Id
    Test-That "a drag beside the question's buttons moves nothing and ends nothing: $($before -join ',') then $($after -join ',')" (
        ($before -join ',') -eq ($after -join ',') -and $question.End -and -not $run2.HasExited)
    Send-Click $question.Cancel[0] $question.Cancel[1]
    $question = Get-Question $process.Id
    Test-That "Cancel closes the question and ends nothing" (-not $question.End -and -not $run2.HasExited -and (Get-RowNames $process.Id).Count -eq 1)
    Send-Click ($r.L + [int](150 * $scale)) $rowY
    $question = Get-Question $process.Id
    Test-That 'a second click asks again' ([bool]$question.End)
    # Hidden with the question open, the widget comes back without it.
    Switch-Widget $process.Id
    $hidden = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget') -eq [IntPtr]::Zero
    Switch-Widget $process.Id
    $question = Get-Question $process.Id
    Test-That "hiding the widget closes the question: hidden $hidden, asks again $([bool]$question.End)" (
        $hidden -and [WidgetCheck]::Titled($process.Id, 'Agent Watch widget') -ne [IntPtr]::Zero -and -not $question.End -and -not $run2.HasExited)
    Send-Click ($r.L + [int](150 * $scale)) $rowY
    $question = Get-Question $process.Id
    $child = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($run2.Id) AND Name='PING.EXE'"
    Send-Click $question.End[0] $question.End[1]
    Start-Sleep -Milliseconds 1500
    $run2.Refresh()
    Test-That "End terminates the run's process: ended $($run2.HasExited), exit code $(if ($run2.HasExited) { $run2.ExitCode })" (
        $run2.HasExited -and $run2.ExitCode -eq 1)
    $names = Get-RowNames $process.Id
    Test-That "its row goes with its end, not after the retention, and leaves the widget empty: $($names.Count) rows" (
        Test-Empty $process.Id)
    $orphan = if ($child) { Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue }
    Test-That "the run's own child is left running: $(if ($orphan) { 'running' } else { 'gone' })" ([bool]$orphan)
    if ($orphan) { $orphan.Kill() }

    # A widget tall enough for the heading and the sentence, and a run that ends by itself while
    # it is asked about.
    $process.Kill(); $process.WaitForExit()
    [IO.File]::WriteAllText($file, '{"showsHeadlessRuns": true, "widgetWidth": 380, "widgetHeight": 200, "widgetSizeFollowsSessions": false}', (New-Object System.Text.UTF8Encoding $false))
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    $run3 = Start-Run 3
    Start-Sleep -Milliseconds 2500
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $scale = [WidgetCheck]::GetDpiForWindow($widget) / 96
    Send-Click ($r.L + [int](150 * $scale)) ($r.T + [int](19 * $scale))
    $question = Get-Question $process.Id
    Test-That "a taller widget asks with the heading and the sentence that names the run: $($question.Texts -join ' | ')" (
        $question.End -and $question.Texts -contains 'Headless run' -and ($question.Texts -join '|') -match "^.*\u201Crun3\u201D: a program started it")
    [WidgetCheck]::Shot($widget, $FullQuestionPicture)
    "picture of the full question: $FullQuestionPicture"
    $grandchild = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($run3.Id) AND Name='PING.EXE'"
    $run3.Kill()
    if ($grandchild) { Stop-Process -Id $grandchild.ProcessId -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 2000
    $question = Get-Question $process.Id
    Test-That 'the question closes when its run ends by itself' (-not $question.End)

    # The accounts' limits under the rows: Claude's from the snapshot in the scratch home, read
    # within a sweep of fifteen seconds while a session works, and Codex's from its transcript.
    # The snapshot is a minute old, so no Claude Code is started to ask.
    function Get-LimitLines($id) {
        $root = [System.Windows.Automation.AutomationElement]::RootElement
        $mine = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $id)
        $lines = @()
        foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $mine)) {
            $texts = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                (New-Object System.Windows.Automation.PropertyCondition(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    [System.Windows.Automation.ControlType]::Text)))
            foreach ($text in $texts) { if ($text.Current.Name -match '^(Claude|Codex) .*upd ') { $lines += $text.Current.Name } }
        }
        , $lines
    }
    function Wait-LimitLines($id, $count) {
        $until = (Get-Date).AddSeconds(20)
        do { Start-Sleep -Milliseconds 500; $lines = Get-LimitLines $id } while ($lines.Count -lt $count -and (Get-Date) -lt $until)
        , $lines
    }
    function Get-Height($window) {
        [WidgetCheck]::GetWindowRect($window, [ref]$r) | Out-Null
        [Math]::Round(($r.B - $r.T) / ([WidgetCheck]::GetDpiForWindow($window) / 96))
    }
    $process.Kill(); $process.WaitForExit()
    Remove-Item $file
    Remove-Item (Join-Path $appFolder 'sessions-remembered.json') -ErrorAction SilentlyContinue
    $utf8 = New-Object System.Text.UTF8Encoding $false
    $now = [DateTime]::UtcNow
    $reset = @{ five = $now.AddHours(2).ToString('yyyy-MM-ddTHH:mm:ssZ'); seven = $now.AddDays(3).ToString('yyyy-MM-ddTHH:mm:ssZ') }
    $fetched = [DateTimeOffset]::UtcNow.AddMinutes(-1).ToUnixTimeMilliseconds()
    [IO.File]::WriteAllText((Join-Path $support '.claude.json'), "{`"cachedUsageUtilization`":{`"fetchedAtMs`":$fetched,`"utilization`":{`"five_hour`":{`"utilization`":21,`"resets_at`":`"$($reset.five)`"},`"seven_day`":{`"utilization`":3,`"resets_at`":`"$($reset.seven)`"}}}}", $utf8)
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 1500
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"7c7c7c7c-7c7c-4c7c-8c7c-7c7c7c7c7c7c`",`"cwd`":`"C:\\work\\limits`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task`"}"
    $lines = Wait-LimitLines $process.Id 1
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    $height = Get-Height $widget
    Test-That "Claude's limits stand under its row, and the widget grew by their line: $($lines -join ' | '), height $height" (
        $lines.Count -eq 1 -and $lines[0] -match '^Claude  .  5h 21% till .+  .  7d 3% till .+  .  upd .+' -and $height -eq 90)
    $codexId = '019a2b3c-7c7c-7c7c-8c7c-7c7c7c7c7c7c'
    $rollout = Join-Path $runSessions "rollout-$codexId.jsonl"
    [IO.File]::WriteAllText($rollout, "{`"type`":`"session_meta`",`"payload`":{`"id`":`"$codexId`",`"thread_source`":`"user`",`"source`":`"cli`"}}`n", $utf8)
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$codexId`",`"transcript_path`":`"$($rollout.Replace('\', '\\'))`",`"cwd`":`"C:\\work\\codex-limits`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Task`"}" 'codex'
    Start-Sleep -Milliseconds 500
    $resetSeconds = [DateTimeOffset]::UtcNow.AddHours(1).ToUnixTimeSeconds()
    $stamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
    [IO.File]::AppendAllText($rollout, "{`"type`":`"event_msg`",`"timestamp`":`"$stamp`",`"payload`":{`"type`":`"token_count`",`"rate_limits`":{`"limit_id`":`"codex`",`"primary`":{`"used_percent`":42,`"window_minutes`":300,`"resets_at`":$resetSeconds}}}}`n", $utf8)
    $lines = Wait-LimitLines $process.Id 2
    Start-Sleep -Milliseconds 300
    $height = Get-Height $widget
    Test-That "Codex's limits from its transcript stand under Claude's: $($lines -join ' | '), height $height" (
        $lines.Count -eq 2 -and $lines[0] -match '^Claude ' -and $lines[1] -match '^Codex  .  5h 42% till .+  .  upd .+' -and $height -eq 133)
    [WidgetCheck]::Shot($widget, $LimitsPicture)
    "picture of the limits: $LimitsPicture"

    # The buttons under the list, with a real click each: a press on one opens its tab and
    # drags nothing.
    foreach ($pair in @('Open Projects', 'Projects & Recent'), @('Open Settings', 'Settings')) {
        $before = Get-Frame
        $button = [System.Windows.Automation.AutomationElement]::FromHandle($widget).FindFirst(
            [System.Windows.Automation.TreeScope]::Descendants,
            (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $pair[0])))
        if (-not $button) { Test-That "the widget has the button $($pair[0])" $false; continue }
        $box = $button.Current.BoundingRectangle
        Send-Click ([int]($box.X + $box.Width / 2)) ([int]($box.Y + $box.Height / 2))
        $opened = [WidgetCheck]::Titled($process.Id, 'Agent Watch')
        Test-That "$($pair[0]) under the list opens $($pair[1]) in the foreground and moves nothing" (
            (Get-Tab $opened) -eq $pair[1] -and [WidgetCheck]::GetForegroundWindow() -eq $opened -and "$(Get-Frame)" -eq "$before")
    }

    # Agents no hook has spoken for (`src/discovery.rs`). The first runs before the app does and
    # has Claude Code's record of it: its row takes its name from the transcript the record's
    # session has, and the session's first hook lands on that row, not beside it. The second starts
    # while the app runs and is found when a person asks for the widget; its row goes with its
    # process at once, with no closed row left for the retention.
    $process.Kill(); $process.WaitForExit()
    [IO.File]::WriteAllText($file, '{}', $utf8)
    $records = Join-Path $support '.claude\sessions'
    New-Item -ItemType Directory -Force $records | Out-Null
    # The last one keeps its files in a folder a person listed beside the default one.
    $listed = Join-Path $support 'claude-work'
    New-Item -ItemType Directory -Force (Join-Path $listed 'sessions'), (Join-Path $listed 'projects\C--work-listed') | Out-Null
    [IO.File]::WriteAllText($file, (@{ claudeFolders = @($listed) } | ConvertTo-Json -Compress), $utf8)
    function Start-QuietAgent($folder, $session, $records = $records) {
        $quietStart = New-Object System.Diagnostics.ProcessStartInfo $agentProgram
        $quietStart.Arguments = '/d /c "ping -n 121 127.0.0.1 >nul"'
        $quietStart.UseShellExecute = $false; $quietStart.CreateNoWindow = $true
        $agent = [System.Diagnostics.Process]::Start($quietStart)
        $record = @{ pid = $agent.Id; startedAt = ([DateTimeOffset]$agent.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds(); entrypoint = 'cli'; cwd = $folder }
        if ($session) { $record.sessionId = $session }
        [IO.File]::WriteAllText((Join-Path $records "$($agent.Id).json"), ($record | ConvertTo-Json -Compress), $utf8)
        $agent
    }
    # The rows that say `$words`, once there are `$count` of them or ten seconds have passed.
    function Wait-RowsNamed($words, $count) {
        foreach ($attempt in 1..40) {
            $rows = @((Get-RowNames $process.Id) -like "*$words*")
            if ($rows.Count -eq $count) { break }
            Start-Sleep -Milliseconds 250
        }
        $rows.Count
    }
    $quietId = 'abababab-7777-4777-8777-abababababab'
    $quietFolder = Join-Path $support '.claude\projects\C--work-quiet'
    New-Item -ItemType Directory -Force $quietFolder | Out-Null
    $quietTranscript = Join-Path $quietFolder "$quietId.jsonl"
    [IO.File]::WriteAllText($quietTranscript, "{`"type`":`"ai-title`",`"aiTitle`":`"Water the quiet ferns`",`"sessionId`":`"$quietId`"}`n", $utf8)
    $quiet = Start-QuietAgent 'C:\work\quiet' $quietId
    $listedId = 'cdcdcdcd-8888-4888-8888-cdcdcdcdcdcd'
    [IO.File]::WriteAllText((Join-Path $listed "projects\C--work-listed\$listedId.jsonl"), "{`"type`":`"ai-title`",`"aiTitle`":`"Sort the listed seeds`",`"sessionId`":`"$listedId`"}`n", $utf8)
    Start-QuietAgent 'C:\work\listed' $listedId (Join-Path $listed 'sessions') | Out-Null
    $process = [System.Diagnostics.Process]::Start($start)
    Test-That 'an agent that ran before the app has a row, named by its transcript' ((Wait-RowsNamed 'Water the quiet ferns' 1) -eq 1)
    Test-That 'so has one in a folder a person listed, named by its transcript there' ((Wait-RowsNamed 'Sort the listed seeds' 1) -eq 1)
    "rows with nothing heard: $((Get-RowNames $process.Id) -join ' | ')"
    Send-Hook 'Stop' "{`"session_id`":`"$quietId`",`"transcript_path`":`"$($quietTranscript.Replace('\', '\\'))`",`"cwd`":`"C:\\work\\quiet`",`"hook_event_name`":`"Stop`"}"
    Start-Sleep -Milliseconds 1500
    $rows = Get-RowNames $process.Id
    Test-That "its first hook lands on that row: $($rows -join ' | ')" (
        $rows.Count -eq 2 -and @($rows -like '*Water the quiet ferns*').Count -eq 1)
    # A person answers its dialog: no hook says so, only Claude Code's record of the process does
    # (`src/records.rs`). While the record still says `waiting` the row waits.
    function Write-QuietStatus($status) {
        $record = @{ pid = $quiet.Id; startedAt = ([DateTimeOffset]$quiet.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds(); entrypoint = 'cli'; cwd = 'C:\work\quiet'; sessionId = $quietId
            status = $status; statusUpdatedAt = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
        [IO.File]::WriteAllText((Join-Path $records "$($quiet.Id).json"), ($record | ConvertTo-Json -Compress), $utf8)
    }
    function Get-DialogsGone { @(Get-Content (Join-Path $support 'AgentWatch\event-debug.log') -Encoding UTF8 | Where-Object { $_ -match 'record . the dialog is gone' }).Count }
    Send-Hook 'PermissionRequest' "{`"session_id`":`"$quietId`",`"transcript_path`":`"$($quietTranscript.Replace('\', '\\'))`",`"cwd`":`"C:\\work\\quiet`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
    Write-QuietStatus 'waiting'
    Start-Sleep -Milliseconds 1500
    $before = Get-DialogsGone
    Write-QuietStatus 'busy'
    foreach ($attempt in 1..12) { Start-Sleep -Milliseconds 250; if ((Get-DialogsGone) -gt $before) { break } }
    Test-That "a dialog answered ends the wait by the process's own record, after $($attempt * 250) ms; $before such ends before it" (
        $before -eq 0 -and (Get-DialogsGone) -eq 1)
    $late = Start-QuietAgent 'C:\work\late' $null
    $second = [System.Diagnostics.Process]::Start($start)
    Test-That 'an agent that started since is found when the widget is asked for' ((Wait-RowsNamed 'late' 1) -eq 1)
    $second.WaitForExit(5000) | Out-Null
    $late.Kill()
    Test-That 'its row goes with its process' ((Wait-RowsNamed 'late' 0) -eq 0)


    # Recordings of real sessions (`Fixtures/Recorded`, `docs/recorded-sessions.md`) through the
    # real sender, channel and files, at the pace they were recorded. The Rust tests play all of
    # them on a clock of their own; these two are here for what lies between the programs.
    $recorded = Join-Path $PSScriptRoot 'Recorded'
    if (-not (Test-Path $recorded)) { $recorded = Join-Path $PSScriptRoot '..\..\Fixtures\Recorded' }
    # What the lamp of the row that holds `$words` says: its built-in colour, whose hue holds
    # while it dims. `src/theme.rs` of the core names them.
    function Get-LampWord($words) {
        $names = Get-RowNames $process.Id
        $row = 0..($names.Count - 1) | Where-Object { $names[$_] -like "*$words*" } | Select-Object -First 1
        if ($null -eq $row) { return 'no row' }
        $colour = [WidgetCheck]::StrongestInLamp([WidgetCheck]::Titled($process.Id, 'Agent Watch widget'), $row)
        $red = $colour -shr 16; $green = ($colour -shr 8) -band 0xFF; $blue = $colour -band 0xFF
        $word = if ($red -ge $green -and $green -gt 2 * $blue) { 'waiting' }
            elseif ($green -gt $red -and $green -gt $blue) { 'working' }
            elseif ($blue -gt $red -and $red -gt $green) { 'limit' }
            else { 'rest' }
        '{0} {1:X6}' -f $word, $colour
    }
    # Plays `$name` for `$seconds` as the session `$id`, moved to now, and answers with what the
    # lamp of the row that holds `$words` said at each of `$looks`, in seconds from its start.
    function Play-Recording($name, $id, $folder, $transcript, $agent, $words, $seconds, $looks) {
        $lines = @(Get-Content (Join-Path $recorded "$name.jsonl") -Encoding UTF8)
        $source = ($lines[0] | ConvertFrom-Json).agent
        $first = ($lines[1] | ConvertFrom-Json).at
        $shift = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() - $first
        $clock = [System.Diagnostics.Stopwatch]::StartNew()
        $next = 1; $said = @(); $looked = 0
        while ($clock.Elapsed.TotalSeconds -lt $seconds) {
            while ($next -lt $lines.Count -and $lines[$next] -match '^\{"at":(\d+),"(\w+)":(.*)\}$' -and
                [long]$Matches[1] - $first -le $clock.ElapsedMilliseconds) {
                $next++
                $kind = $Matches[2]
                $body = $Matches[3].Replace('00000000-0000-4000-8000-000000000001', $id).Replace('/agent/transcript.jsonl', $transcript.Replace('\', '\\')).Replace('/work/project', $folder.Replace('\', '\\'))
                if ($kind -eq 'hook') {
                    Send-Hook ($body | ConvertFrom-Json).hook_event_name $body $source
                }
                elseif ($kind -eq 'line') {
                    if ($body -match '"timestamp":"([^"]+)"') {
                        $written = $Matches[1]
                        $moved = [DateTimeOffset]::Parse($written, [Globalization.CultureInfo]::InvariantCulture).AddMilliseconds($shift)
                        $body = $body.Replace($written, $moved.UtcDateTime.ToString('yyyy-MM-ddTHH:mm:ss.fffZ'))
                    }
                    [IO.File]::AppendAllText($transcript, "$body`n", $utf8)
                }
                elseif ($kind -eq 'record' -and $agent) {
                    $says = $body | ConvertFrom-Json
                    if ($says.status) {
                        $record = @{ pid = $agent.Id; startedAt = ([DateTimeOffset]$agent.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds(); entrypoint = 'cli'; cwd = $folder; sessionId = $id
                            status = $says.status; statusUpdatedAt = $says.statusUpdatedAt + $shift }
                        [IO.File]::WriteAllText((Join-Path $records "$($agent.Id).json"), ($record | ConvertTo-Json -Compress), $utf8)
                    }
                }
            }
            if ($looked -lt $looks.Count -and $clock.Elapsed.TotalSeconds -ge $looks[$looked]) {
                $looked++
                $said += Get-LampWord $words
            }
            Start-Sleep -Milliseconds 25
        }
        $said
    }
    # Two calls in one message, permission asked about the first: the second starts 15 ms after
    # the question, and the row goes on asking until the person closes the question at 11 s.
    $besideId = 'edededed-3434-4343-8343-edededededed'
    $beside = Start-QuietAgent 'C:\work\beside' $besideId
    $second = [System.Diagnostics.Process]::Start($start)
    $second.WaitForExit(5000) | Out-Null
    Wait-RowsNamed 'beside' 1 | Out-Null
    $besideFolder = Join-Path $support '.claude\projects\C--work-beside'
    New-Item -ItemType Directory -Force $besideFolder | Out-Null
    $said = @(Play-Recording 'permission-beside-a-search' $besideId 'C:\work\beside' (Join-Path $besideFolder "$besideId.jsonl") $beside 'beside' 14 @(4, 10, 13.5))
    "a recorded permission beside another call: $($said -join ' || ')"
    Test-That 'a recorded question outlasts the call sent with it' (
        $said[0] -like 'waiting*' -and $said[1] -like 'waiting*')
    Test-That 'and ends when the person closes it' ($said[2] -like 'rest*' -or $said[2] -like 'working*')
    $beside.Kill()
    Wait-RowsNamed 'beside' 0 | Out-Null
    # A Codex turn the provider refuses: no hook tells its end, the transcript does.
    $refusedId = 'fefefefe-5656-4565-8565-fefefefefefe'
    $refusedFolder = Join-Path $support '.codex\sessions\2026\12\22'
    New-Item -ItemType Directory -Force $refusedFolder | Out-Null
    $said = @(Play-Recording 'codex-out-of-credits' $refusedId 'C:\work\refused' (Join-Path $refusedFolder "rollout-2026-12-22T22-14-58-$refusedId.jsonl") $null 'refused' 14 @(1.5, 13.5))
    "a recorded Codex turn out of credits: $($said -join ' || ')"
    Test-That 'a recorded Codex turn the provider refused says so' (
        $said[0] -like 'working*' -and $said[1] -like 'limit*')
    Send-Hook 'SessionEnd' "{`"session_id`":`"$refusedId`",`"cwd`":`"C:\\work\\refused`",`"hook_event_name`":`"SessionEnd`",`"reason`":`"other`"}" 'codex'

    # A widget left at the foot of the screen: two rows fit there, four do not, and the widget
    # moves up to keep them on the screen, no further and not sideways.
    $scale = [WidgetCheck]::GetDpiForWindow([WidgetCheck]::Titled($process.Id, 'Agent Watch widget')) / 96
    $process.Kill(); $process.WaitForExit()
    $work = [WidgetCheck]::PrimaryWork()
    $values = Get-Content -Raw $file | ConvertFrom-Json
    $values | Add-Member -Force -NotePropertyName widgetOriginX -NotePropertyValue ($work.L + 200)
    $values | Add-Member -Force -NotePropertyName widgetOriginY -NotePropertyValue ($work.B - [int](130 * $scale))
    [IO.File]::WriteAllText($file, ($values | ConvertTo-Json -Depth 5), $utf8)
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Milliseconds 2000
    $widget = [WidgetCheck]::Titled($process.Id, 'Agent Watch widget')
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $before = $r.T
    foreach ($last in 'e', 'f') {
        Send-Hook 'UserPromptSubmit' "{`"session_id`":`"efefefef-9999-4999-8999-efefefefefe$last`",`"cwd`":`"C:\\work\\foot`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Go`"}"
    }
    Start-Sleep -Milliseconds 1200
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    Test-That "a widget that outgrows the foot of the screen moves up: top $before to $($r.T), left $($r.L), $($work.B - $r.B) pixels above the end" (
        $before -eq $values.widgetOriginY -and $r.L -eq $values.widgetOriginX -and
        [Math]::Abs($work.B - $r.B - 16 * $scale) -le 1)

    # A screen reader presses a row as a mouse does. This row names no process, so nothing comes
    # forward and the log says so. Last, because such a press puts the widget in front: the client
    # of UI Automation sets the focus before it presses, which no click of a mouse does.
    $tried = @(Get-LogLines 'nothing to bring forward').Count
    $pressed = Invoke-Spoken (Get-Spoken $process.Id ([System.Windows.Automation.ControlType]::ListItem) '*in foot*')
    Start-Sleep -Milliseconds 700
    Test-That "a screen reader's press on a row is a click on it; in front then: $(Get-Front)" (
        $pressed -and @(Get-LogLines 'nothing to bring forward').Count -eq $tried + 1)

    # A background session (`/bg`) no terminal shows: a click opens a console with `claude attach`
    # on its job, and the next click raises that console instead of opening a second one. The
    # stand-in is started as Claude Code's helper is, by its first word, which `cmd.exe` passes
    # over; so it does with `attach`, and stays in the console the app opens for it.
    $jobSession = 'dadadada-1212-4121-8121-dadadadadada'
    $jobHook = Join-Path $support 'job-hook.json'
    [IO.File]::WriteAllText($jobHook, "{`"session_id`":`"$jobSession`",`"cwd`":`"C:\\work\\parked`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Go on alone`"}", $utf8)
    $jobStart = New-Object System.Diagnostics.ProcessStartInfo $agentProgram
    $jobStart.Arguments = "bg-spare /d /c `"ping -n 3 127.0.0.1 >nul & `"$Sender`" --source claude --event UserPromptSubmit < `"$jobHook`" & ping -n 121 127.0.0.1 >nul`""
    $jobStart.UseShellExecute = $false; $jobStart.CreateNoWindow = $true
    $jobStart.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $jobStart.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $jobAgent = [System.Diagnostics.Process]::Start($jobStart)
    $record = @{ pid = $jobAgent.Id; startedAt = ([DateTimeOffset]$jobAgent.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds(); entrypoint = 'cli'; kind = 'bg'; jobId = '1f2e3d'; cwd = 'C:\work\parked'; sessionId = $jobSession }
    [IO.File]::WriteAllText((Join-Path $records "$($jobAgent.Id).json"), ($record | ConvertTo-Json -Compress), $utf8)
    # The processes that say they show the job, once there is one or five seconds have passed.
    function Get-Attached {
        foreach ($attempt in 1..20) {
            $found = @(Get-CimInstance Win32_Process -Filter "Name='9.9.9.exe'" | Where-Object { $_.CommandLine -like '*attach*1f2e3d*' })
            if ($found.Count) { break }
            Start-Sleep -Milliseconds 250
        }
        , $found
    }
    Test-That 'a background session has a row' ((Wait-RowsNamed 'in parked' 1) -eq 1)
    $pressed = Invoke-Spoken (Get-Spoken $process.Id ([System.Windows.Automation.ControlType]::ListItem) '*in parked*')
    $attached = Get-Attached
    Test-That "a click on it opens a console with claude attach on its job: $($attached.Count)" ($pressed -and $attached.Count -eq 1)
    if ($attached.Count -eq 1) {
        # The process is there before its console's window.
        foreach ($attempt in 1..20) {
            $attachedWindow = [WidgetCheck]::ConsoleOf([uint32]$attached[0].ProcessId)
            if ($attachedWindow -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 250
        }
        [WidgetCheck]::ShowWindow($attachedWindow, 6) | Out-Null
        Start-Sleep -Milliseconds 500
        $pressed = Invoke-Spoken (Get-Spoken $process.Id ([System.Windows.Automation.ControlType]::ListItem) '*in parked*')
        Start-Sleep -Milliseconds 1200
        $attached = Get-Attached
        Test-That "the next click raises that console and opens no other: $($attached.Count), in front $(Get-Front)" (
            $pressed -and $attached.Count -eq 1 -and $attachedWindow -ne [IntPtr]::Zero -and
            [WidgetCheck]::GetForegroundWindow() -eq $attachedWindow -and -not [WidgetCheck]::IsIconic($attachedWindow))
        $attached | ForEach-Object { Stop-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
    }
    # The terminal `/bg` was typed in still shows the session, and Claude Code's record of it says
    # so: the session's next event finds it, a click raises it, and once it closes the log says so.
    $parkedStart = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $env:SystemRoot 'System32\conhost.exe')
    $parkedStart.Arguments = "`"$agentProgram`" /d /c `"ping -n 121 127.0.0.1 >nul`""
    $parkedStart.UseShellExecute = $false
    $parkedConsole = [System.Diagnostics.Process]::Start($parkedStart)
    Start-Sleep -Milliseconds 1000
    $parked = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($parkedConsole.Id) AND Name='9.9.9.exe'"
    $parkedAt = (Get-Process -Id $parked.ProcessId).StartTime.ToUniversalTime()
    $record = @{ pid = [int]$parked.ProcessId; startedAt = ([DateTimeOffset]$parkedAt).ToUnixTimeMilliseconds(); entrypoint = 'cli'; kind = 'interactive'; parkedJobId = '1f2e3d'; cwd = 'C:\work\parked' }
    [IO.File]::WriteAllText((Join-Path $records "$($parked.ProcessId).json"), ($record | ConvertTo-Json -Compress), $utf8)
    Send-Hook 'UserPromptSubmit' ([IO.File]::ReadAllText($jobHook))
    foreach ($attempt in 1..20) { Start-Sleep -Milliseconds 250; if (@(Get-LogLines 'on screen in the terminal').Count) { break } }
    Test-That 'the terminal left showing a background session is found by its record' (@(Get-LogLines 'on screen in the terminal').Count -eq 1)
    $parkedWindow = [WidgetCheck]::ConsoleOf([uint32]$parked.ProcessId)
    [WidgetCheck]::ShowWindow($parkedWindow, 6) | Out-Null
    Start-Sleep -Milliseconds 500
    $pressed = Invoke-Spoken (Get-Spoken $process.Id ([System.Windows.Automation.ControlType]::ListItem) '*in parked*')
    Start-Sleep -Milliseconds 1200
    Test-That "a click raises that terminal and opens no console: in front $(Get-Front)" (
        $pressed -and $parkedWindow -ne [IntPtr]::Zero -and [WidgetCheck]::GetForegroundWindow() -eq $parkedWindow -and
        @(Get-CimInstance Win32_Process -Filter "Name='9.9.9.exe'" | Where-Object { $_.CommandLine -like '*attach*1f2e3d*' }).Count -eq 0)
    Stop-Process -Id $parked.ProcessId
    foreach ($attempt in 1..20) { Start-Sleep -Milliseconds 250; if (@(Get-LogLines 'its terminal is gone').Count) { break } }
    Test-That 'once it closes the row forgets it' (@(Get-LogLines 'its terminal is gone').Count -eq 1)

    # A thread in the server all terminals of Codex share (ADR-0069): the client that started the
    # server stands above it in a console of its own, and is one client of many. A click must not
    # raise it, its end must not close the row, and the server's end must. The transcript says a
    # run began the thread, which a person took up in a terminal since: the click asks nothing.
    $sharedId = '5c5c5c5c-5c5c-4c5c-8c5c-5c5c5c5c5c5c'
    $sharedTranscript = Join-Path $runSessions 'shared.jsonl'
    [IO.File]::WriteAllText($sharedTranscript, "{`"type`":`"session_meta`",`"payload`":{`"id`":`"$sharedId`",`"thread_source`":`"user`",`"source`":`"exec`"}}`n", $utf8)
    $sharedHook = Join-Path $support 'shared-hook.json'
    [IO.File]::WriteAllText($sharedHook, (@{ session_id = $sharedId; cwd = 'C:\work\shared'; hook_event_name = 'UserPromptSubmit'; prompt = 'Share'; transcript_path = $sharedTranscript } | ConvertTo-Json -Compress), $utf8)
    $serverScript = Join-Path $support 'server.cmd'
    [IO.File]::WriteAllText($serverScript, "@`"$Sender`" --source codex --event UserPromptSubmit < `"$sharedHook`"`r`n@ping -n 121 127.0.0.1 >nul`r`n", $utf8)
    $clientScript = Join-Path $support 'client.cmd'
    [IO.File]::WriteAllText($clientScript, "@start `"`" /b `"$codexProgram`" app-server --managed-daemon /d /c `"$serverScript`"`r`n@ping -n 121 127.0.0.1 >nul`r`n", $utf8)
    $sharedStart = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $env:SystemRoot 'System32\conhost.exe')
    $sharedStart.Arguments = "`"$codexProgram`" /d /c `"$clientScript`""
    $sharedStart.UseShellExecute = $false
    $sharedStart.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $sharedStart.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $sharedStart.EnvironmentVariables['CODEX_HOME'] = Join-Path $support '.codex'
    $sharedConsole = [System.Diagnostics.Process]::Start($sharedStart)
    $sharedRows = Wait-RowsNamed 'in shared' 1
    # conhost.exe writes its first bytes into this log with no end of line: they take this line,
    # not the next PASS, which is counted by the start of its own.
    "stand-ins of the shared Codex server and its client: started"
    Test-That 'a thread in the shared Codex server has a row' ($sharedRows -eq 1)
    $client = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($sharedConsole.Id) AND Name='codex.exe'"
    $server = Get-CimInstance Win32_Process -Filter "Name='codex.exe'" | Where-Object { $_.CommandLine -like '*app-server --managed-daemon*' -and $_.ExecutablePath -eq $codexProgram }
    Test-That "the server stands under the client that started it: $($server.ParentProcessId) and $($client.ProcessId)" (
        $server -and $client -and $server.ParentProcessId -eq $client.ProcessId)
    if ($server -and $client) {
        $clientWindow = [WidgetCheck]::ConsoleOf([uint32]$client.ProcessId)
        [WidgetCheck]::ShowWindow($clientWindow, 6) | Out-Null
        Start-Sleep -Milliseconds 500
        $tried = @(Get-LogLines 'nothing to bring forward').Count
        $pressed = Invoke-Spoken (Get-Spoken $process.Id ([System.Windows.Automation.ControlType]::ListItem) '*in shared*')
        Start-Sleep -Milliseconds 1200
        Test-That "a click on it raises no client's console and asks to end nothing" (
            $pressed -and $clientWindow -ne [IntPtr]::Zero -and [WidgetCheck]::IsIconic($clientWindow) -and
            @(Get-LogLines 'nothing to bring forward').Count -eq $tried + 1 -and -not (Get-Question $process.Id).End)
        $closed = @(Get-LogLines 'session closed').Count
        Stop-Process -Id $client.ProcessId
        Start-Sleep -Milliseconds 1500
        Test-That 'the row outlives the client that started the server' (
            (Get-Process -Id $server.ProcessId -ErrorAction SilentlyContinue) -and
            @(Get-LogLines 'session closed').Count -eq $closed)
        Stop-Process -Id $server.ProcessId -ErrorAction SilentlyContinue
        foreach ($attempt in 1..20) { Start-Sleep -Milliseconds 250; if (@(Get-LogLines 'session closed').Count -gt $closed) { break } }
        Test-That 'and is closed when the server ends' (@(Get-LogLines 'session closed').Count -eq $closed + 1)
    }
}
finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    # The check's own agents, if a failure left any.
    Get-CimInstance Win32_Process -Filter "Name='9.9.9.exe'" | ForEach-Object { Stop-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
    # The headless runs' stand-ins, by the folder they lie in: never a real Codex; and their
    # waits, by their own count.
    Get-CimInstance Win32_Process -Filter "Name='PING.EXE'" | Where-Object { $_.CommandLine -like '*-n 121 127.0.0.1*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
    Get-CimInstance Win32_Process -Filter "Name='codex.exe'" | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($support) } | ForEach-Object { Stop-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
    if ($console -and -not $console.HasExited) { $console.Kill() }
    if ($fullScreen -and -not $fullScreen.HasExited) { $fullScreen.Kill() }
    Start-Sleep -Milliseconds 500
    Remove-Item -Recurse -Force $support
}
exit $failed
