<#
.SYNOPSIS
  Measures one shell probe and checks that its widget never takes focus.

.DESCRIPTION
  -Exe is a built probe (release). The probe's windows are found by their titles, so both
  variants are handled alike:
    "Agent Watch widget"             the widget
    "Agent Watch Settings — Rows"    the settings page
  The menu of the notification-area icon is the system menu window, class "#32768".

  Measure  - startup (median of -Runs runs of --exit-after-paint after one warm-up), memory
             after -IdleSeconds at rest, CPU time over the next 30 s, file size.
  Focus    - a window of this script in front, then the probe starts, its row is clicked, the
             widget is dragged with real input (SendInput) and hidden and shown from the icon;
             the foreground window must stay the script's. Moves the mouse for a few seconds.
  Settings - the settings page changes the widget: a click on "Show the usage limits line" and
             "3" typed into the row limit must leave a widget of three rows and no footer.
             Points are in the frame of the page at 100 % scale, where both variants put
             those controls.
  Capture  - PNG files of the widget over a fixed backdrop, of the settings page and of the
             open icon menu. Only the probe's own windows are captured.
#>
param(
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $Out,
    [ValidateSet('Measure', 'Focus', 'Settings', 'Capture')] [string[]] $Do = @('Measure', 'Focus', 'Settings', 'Capture'),
    [int] $Runs = 15,
    [int] $IdleSeconds = 10
)

$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class Probe {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public MOUSEINPUT mi; }
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int n);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, IntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] i, int size);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);

    public static IntPtr Find(string title, string cls) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            if (!IsWindowVisible(h)) return true;
            var t = new StringBuilder(256); GetWindowTextW(h, t, 256);
            var c = new StringBuilder(256); GetClassNameW(h, c, 256);
            if ((string.IsNullOrEmpty(title) || t.ToString() == title) && (string.IsNullOrEmpty(cls) || c.ToString() == cls)) { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    /// The visible frame, without the invisible resize borders of Windows 10 and 11.
    public static RECT Frame(IntPtr h) {
        RECT r;
        if (DwmGetWindowAttribute(h, 9, out r, Marshal.SizeOf(typeof(RECT))) != 0) GetWindowRect(h, out r);
        return r;
    }

    /// SetForegroundWindow is refused unless the caller just had input; a tap of Alt gives it.
    public static bool Front(IntPtr h) {
        keybd_event(0x12, 0, 0, IntPtr.Zero);
        keybd_event(0x12, 0, 2, IntPtr.Zero);
        return SetForegroundWindow(h);
    }

    static void Send(uint flag) {
        var i = new INPUT[1];
        i[0].type = 0; i[0].mi.dwFlags = flag;
        if (SendInput(1, i, Marshal.SizeOf(typeof(INPUT))) != 1) throw new Exception("SendInput refused the event");
    }
    static void Button(uint flag) { Send(flag); }
    /// Real pointer motion: SetCursorPos alone sends no move to a window that holds the capture,
    /// and absolute SendInput coordinates are unreliable across monitors of different scale.
    /// So the cursor is placed, then a zero relative move makes the system send the event.
    public static void MoveTo(int x, int y) {
        SetCursorPos(x, y);
        Send(0x0001);
    }
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);

    /// A window of the class in the process, hidden or not: the icon's message window is hidden.
    public static IntPtr OfProcess(string cls, int pid) {
        IntPtr h = IntPtr.Zero;
        while ((h = FindWindowExW(IntPtr.Zero, h, cls, null)) != IntPtr.Zero) {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == (uint)pid) return h;
        }
        return IntPtr.Zero;
    }
    [DllImport("user32.dll")] static extern uint MapVirtualKeyW(uint code, uint type);
    /// With its scan code, as a keyboard sends it: winit reads keys by scan code.
    public static void Key(byte vk, bool up) { keybd_event(vk, (byte)MapVirtualKeyW(vk, 0), up ? 2u : 0u, IntPtr.Zero); }
    public static void Down() { Button(0x0002); }
    public static void Up() { Button(0x0004); }
}
'@
# Physical pixels everywhere: the probes are per-monitor aware.
[Probe]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null

$exePath = (Resolve-Path $Exe).Path
$widgetTitle = 'Agent Watch widget'
$settingsTitle = "Agent Watch Settings $([char]0x2014) Rows"
$result = [ordered]@{ exe = $exePath }

function Wait-Window([string] $title, [string] $class = $null, [int] $ms = 10000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $ms) {
        $h = [Probe]::Find($title, $class)
        if ($h -ne [IntPtr]::Zero) { return $h }
        Start-Sleep -Milliseconds 50
    }
    throw "window '$title' did not appear"
}

function Save-Region($rect, [string] $file, [int] $margin = 0) {
    $x = $rect.Left - $margin; $y = $rect.Top - $margin
    $w = $rect.Right - $rect.Left + 2 * $margin; $h = $rect.Bottom - $rect.Top + 2 * $margin
    $bmp = New-Object Drawing.Bitmap $w, $h
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, (New-Object Drawing.Size $w, $h))
    $g.Dispose(); $bmp.Save($file, [Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}

# The probe's notification-icon window and the message a click on the icon sends to it.
# Win32 variant: NOTIFYICON_VERSION_4, the event in the low word of lParam (NIN_SELECT = 0x400).
# Slint: the default version, the icon id in wParam and the mouse message in lParam.
function Send-IconEvent($p, [ValidateSet('Left', 'Right')] [string] $button) {
    $h = [Probe]::OfProcess('AgentWatchProbeTray', $p.Id)
    if ($h -ne [IntPtr]::Zero) {
        $event = if ($button -eq 'Left') { 0x400 } else { 0x7B }
        $at = [Windows.Forms.Cursor]::Position
        $anchor = [IntPtr](($at.X -band 0xFFFF) -bor (($at.Y -band 0xFFFF) -shl 16))
        [Probe]::PostMessageW($h, 0x8001, $anchor, [IntPtr]$event) | Out-Null
        return
    }
    $h = [Probe]::OfProcess('SlintSystemTrayWindow', $p.Id)
    if ($h -eq [IntPtr]::Zero) { throw 'no notification-icon window' }
    $event = if ($button -eq 'Left') { 0x202 } else { 0x205 }
    [Probe]::PostMessageW($h, 0x8001, [IntPtr]1, [IntPtr]$event) | Out-Null
}

function Stop-Probe($p) {
    if ($p -and -not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
}

if ($Do -contains 'Measure') {
    $result.size_bytes = (Get-Item $exePath).Length
    $file = Join-Path $Out 'startup.txt'
    Remove-Item $file -ErrorAction SilentlyContinue
    for ($i = 0; $i -le $Runs; $i++) {
        $p = Start-Process $exePath -ArgumentList '--exit-after-paint', $file -PassThru
        if (-not $p.WaitForExit(15000)) { Stop-Probe $p; throw 'startup run did not exit' }
    }
    # The first run warms the file cache and is left out.
    $times = Get-Content $file | Select-Object -Skip 1 | ForEach-Object { [double]$_ } | Sort-Object
    $result.startup_ms_median = $times[[int][math]::Floor($times.Count / 2)]
    $result.startup_ms_min = $times[0]
    $result.startup_ms_max = $times[-1]

    $p = Start-Process $exePath -PassThru
    Wait-Window $widgetTitle | Out-Null
    Start-Sleep -Seconds $IdleSeconds
    $p.Refresh()
    $result.idle_working_set_kb = [int]($p.WorkingSet64 / 1KB)
    $result.idle_private_kb = [int]($p.PrivateMemorySize64 / 1KB)
    $cpu = $p.TotalProcessorTime
    Start-Sleep -Seconds 30
    $p.Refresh()
    $result.idle_cpu_ms_per_30s = [int]($p.TotalProcessorTime - $cpu).TotalMilliseconds
    Stop-Probe $p

    $p = Start-Process $exePath -ArgumentList '--settings' -PassThru
    Wait-Window $settingsTitle | Out-Null
    Start-Sleep -Seconds $IdleSeconds
    $p.Refresh()
    $result.settings_working_set_kb = [int]($p.WorkingSet64 / 1KB)
    $result.settings_private_kb = [int]($p.PrivateMemorySize64 / 1KB)
    Stop-Probe $p
}

if ($Do -contains 'Focus') {
    # A window of this script with a text field stands for whatever the person is typing into.
    $typing = New-Object Windows.Forms.Form
    $typing.Text = 'Probe typing window'; $typing.StartPosition = 'Manual'
    $typing.Bounds = New-Object Drawing.Rectangle 200, 200, 420, 160
    $field = New-Object Windows.Forms.TextBox; $field.Dock = 'Fill'; $field.Multiline = $true
    $typing.Controls.Add($field); $typing.Show()
    $editor = $typing.Handle
    function Pause([int] $ms) {
        $sw = [Diagnostics.Stopwatch]::StartNew()
        while ($sw.ElapsedMilliseconds -lt $ms) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 10 }
    }
    for ($i = 0; $i -lt 10 -and [Probe]::GetForegroundWindow() -ne $editor; $i++) { [Probe]::Front($editor) | Out-Null; Pause 200 }
    $before = [Probe]::GetForegroundWindow()
    $p = Start-Process $exePath -PassThru
    $widget = Wait-Window $widgetTitle
    Pause 700
    $afterShow = [Probe]::GetForegroundWindow()

    $r = [Probe]::Frame($widget)
    $x = $r.Left + 120; $y = $r.Top + 40
    [Probe]::MoveTo($x, $y); Pause 300
    # The row band at its left edge, where neither text nor lamp is drawn.
    $px = { param($x, $y) $b = New-Object Drawing.Bitmap 1, 1; $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($x, $y, 0, 0, (New-Object Drawing.Size 1, 1)); $g.Dispose(); $c = $b.GetPixel(0, 0); $b.Dispose(); $c }
    $bandX = $r.Left + [int](($r.Right - $r.Left) * 0.02) + 2
    $plain = & $px $bandX $y
    [Probe]::Down(); Pause 80; [Probe]::Up()
    Pause 400
    $afterClick = [Probe]::GetForegroundWindow()
    $marked = & $px $bandX $y

    [Probe]::Down()
    for ($i = 1; $i -le 20; $i++) {
        [Probe]::MoveTo($x - 6 * $i, $y + 4 * $i)
        Pause 15
    }
    [Probe]::Up()
    Pause 400
    $moved = [Probe]::Frame($widget)
    $afterDrag = [Probe]::GetForegroundWindow()

    Send-IconEvent $p Left; Pause 600
    $hidden = ([Probe]::Find($widgetTitle, $null) -eq [IntPtr]::Zero)
    Send-IconEvent $p Left; Pause 600
    $shownAgain = ([Probe]::Find($widgetTitle, $null) -ne [IntPtr]::Zero)
    $afterReshow = [Probe]::GetForegroundWindow()

    $result.focus = [ordered]@{
        typing_window_in_front = ($before -eq $editor)
        kept_after_show        = ($afterShow -eq $editor)
        kept_after_click       = ($afterClick -eq $editor)
        click_marked_row       = ($plain.ToArgb() -ne $marked.ToArgb())
        kept_after_drag        = ($afterDrag -eq $editor)
        dragged_by             = "$($moved.Left - $r.Left),$($moved.Top - $r.Top) (expected -120,80)"
        icon_hid_and_showed    = ($hidden -and $shownAgain)
        kept_after_reshow      = ($afterReshow -eq $editor)
    }
    Stop-Probe $p
    $typing.Close()
}

if ($Do -contains 'Settings') {
    $p = Start-Process $exePath -ArgumentList '--settings' -PassThru
    $widget = Wait-Window $widgetTitle
    $settings = Wait-Window $settingsTitle
    [Probe]::Front($settings) | Out-Null
    Start-Sleep -Milliseconds 600
    $before = [Probe]::Frame($widget)
    $f = [Probe]::Frame($settings)
    $click = { param($x, $y) [Probe]::MoveTo($f.Left + $x, $f.Top + $y); Start-Sleep -Milliseconds 100; [Probe]::Down(); Start-Sleep -Milliseconds 60; [Probe]::Up(); Start-Sleep -Milliseconds 300 }
    & $click 120 189          # the label of "Show the usage limits line"
    & $click 195 262          # the row limit field
    # End and two Backspaces rather than Ctrl+A: Slint's field did not select all on an injected
    # Ctrl+A (seen with Slint 1.19.1 on Windows 10.0.22621).
    foreach ($vk in 0x23, 0x08, 0x08, 0x33) { [Probe]::Key($vk, $false); [Probe]::Key($vk, $true); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 600
    $after = [Probe]::Frame($widget)
    $result.settings_page = [ordered]@{
        widget_height_before = $before.Bottom - $before.Top
        widget_height_after  = $after.Bottom - $after.Top
        expected_after       = '98 (three rows, no footer, 100 % scale)'
    }
    Stop-Probe $p
}

if ($Do -contains 'Capture') {
    # Widget over a fixed backdrop, so its translucency shows and nothing of this desktop does.
    $p = Start-Process $exePath -PassThru
    $widget = Wait-Window $widgetTitle
    $r = [Probe]::Frame($widget)
    $pad = 40
    # The cursor off the widget, so no row is drawn hovered.
    [Probe]::MoveTo($r.Left - 200, $r.Bottom + 200)
    $backdrop = New-Object Windows.Forms.Form
    $backdrop.FormBorderStyle = 'None'; $backdrop.ShowInTaskbar = $false; $backdrop.TopMost = $true
    $backdrop.StartPosition = 'Manual'
    $backdrop.Bounds = New-Object Drawing.Rectangle ($r.Left - $pad), ($r.Top - $pad), ($r.Right - $r.Left + 2 * $pad), ($r.Bottom - $r.Top + 2 * $pad)
    $backdrop.add_Paint({
        param($s, $e)
        $rect = $s.ClientRectangle
        $brush = New-Object Drawing.Drawing2D.LinearGradientBrush $rect, ([Drawing.Color]::FromArgb(236, 239, 244)), ([Drawing.Color]::FromArgb(88, 120, 170)), 35.0
        $e.Graphics.FillRectangle($brush, $rect)
        $pen = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(70, 255, 255, 255)), 6
        for ($i = -$rect.Height; $i -lt $rect.Width; $i += 28) { $e.Graphics.DrawLine($pen, $i, $rect.Height, $i + $rect.Height, 0) }
    })
    $backdrop.Show(); [Windows.Forms.Application]::DoEvents()
    [Probe]::SetWindowPos($widget, [IntPtr]-1, 0, 0, 0, 0, 0x13) | Out-Null  # topmost, no move/size/activate
    Start-Sleep -Milliseconds 600; [Windows.Forms.Application]::DoEvents()
    Save-Region $r (Join-Path $Out 'widget.png') $pad
    $backdrop.Close()
    Stop-Probe $p

    # The rounded corners of Windows 11 frames let a few pixels of what is behind through: a
    # plain white sheet goes under the settings page and the menu.
    function Show-Sheet([Drawing.Rectangle] $bounds) {
        $sheet = New-Object Windows.Forms.Form
        $sheet.FormBorderStyle = 'None'; $sheet.ShowInTaskbar = $false; $sheet.BackColor = 'White'
        $sheet.StartPosition = 'Manual'; $sheet.Bounds = $bounds
        $sheet.Show(); [Windows.Forms.Application]::DoEvents()
        $sheet
    }

    $p = Start-Process $exePath -ArgumentList '--settings' -PassThru
    $settings = Wait-Window $settingsTitle
    Start-Sleep -Milliseconds 300
    $f = [Probe]::Frame($settings)
    $sheet = Show-Sheet (New-Object Drawing.Rectangle ($f.Left - 20), ($f.Top - 20), ($f.Right - $f.Left + 40), ($f.Bottom - $f.Top + 40))
    [Probe]::Front($settings) | Out-Null
    Start-Sleep -Milliseconds 800
    Save-Region ([Probe]::Frame($settings)) (Join-Path $Out 'settings.png')
    $sheet.Close()
    Stop-Probe $p

    $p = Start-Process $exePath -PassThru
    Wait-Window $widgetTitle | Out-Null
    Start-Sleep -Milliseconds 500
    # Both variants open the menu at the cursor. The middle of the screen keeps notification
    # toasts, which live in the corner by the icon, out of the picture. The sheet goes up first:
    # a window shown after the menu would close it.
    $work = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $cx = $work.Left + [int]($work.Width / 2); $cy = $work.Top + [int]($work.Height / 2)
    $sheet = Show-Sheet (New-Object Drawing.Rectangle ($cx - 420), ($cy - 420), 840, 840)
    Start-Sleep -Milliseconds 300
    [Probe]::SetCursorPos($cx, $cy) | Out-Null
    Send-IconEvent $p Right
    $menu = Wait-Window $null '#32768'
    Start-Sleep -Milliseconds 500
    Save-Region ([Probe]::Frame($menu)) (Join-Path $Out 'menu.png')
    $sheet.Close()
    Stop-Probe $p
}

$result | ConvertTo-Json -Depth 4 | Tee-Object (Join-Path $Out 'result.json')
