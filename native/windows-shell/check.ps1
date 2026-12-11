# Checks the widget end to end, by hand: the real hook sender sends four hooks into a scratch
# support folder, the debug shell shows a row for each, and the script asks Windows whether the
# widget took focus — when it appeared and after a real mouse click on its first row. Then it
# saves a picture of the widget's own window (PrintWindow on its handle), never of the screen.
#
# Build both first:
#   rustup run 1.98.1 cargo build --manifest-path native/windows-shell/Cargo.toml
#   rustup run 1.98.1 cargo build --locked --manifest-path native/sender/Cargo.toml
# Then, from the repository: powershell -ExecutionPolicy Bypass -File native/windows-shell/check.ps1
# The pointer moves to the widget for the click. Exit code 0 when every check passed.
param(
    [string]$Picture = (Join-Path $env:TEMP 'agent-watch-widget.png'),
    [string]$Sender = (Join-Path $PSScriptRoot '..\sender\target\debug\agent-watch-send.exe'),
    [string]$App = (Join-Path $PSScriptRoot 'target\debug\agent-watch-windows-shell.exe')
)
$ErrorActionPreference = 'Stop'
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
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  // The process's visible window at least `width` pixels wide: the widget, not the hidden
  // windows winit and the notification icon keep.
  public static IntPtr Widest(uint pid, int width) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p); RECT r; GetWindowRect(h, out r);
      if (p == pid && IsWindowVisible(h) && r.R - r.L >= width) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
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
function Test-That($name, $passed) {
    if ($passed) { "PASS $name" } else { "FAIL $name"; $script:failed++ }
}

# .NET Framework writes a byte order mark into a redirected standard input, and the sender
# rightly refuses that as no JSON object; so the hook's input goes through a file and `cmd <`.
function Send-Hook($event, $json) {
    $file = Join-Path $support "hook.json"
    [IO.File]::WriteAllText($file, $json, (New-Object System.Text.UTF8Encoding $false))
    cmd /d /c "set AGENT_WATCH_SUPPORT_DIR=$support&& `"$Sender`" --source claude --event $event < `"$file`""
    Remove-Item $file
}

$foregroundBefore = [WidgetCheck]::GetForegroundWindow()
$start = New-Object System.Diagnostics.ProcessStartInfo $App
$start.UseShellExecute = $false
$start.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
$process = [System.Diagnostics.Process]::Start($start)
try {
    Start-Sleep -Milliseconds 1500
    Test-That 'no widget while there are no sessions' ([WidgetCheck]::Widest($process.Id, 300) -eq [IntPtr]::Zero)

    $a = '11111111-1111-4111-8111-111111111111'
    $b = '22222222-2222-4222-8222-222222222222'
    $c = '33333333-3333-4333-8333-333333333333'
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$a`",`"cwd`":`"C:\\work\\agentwatcher`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Fix the flaky login test`"}"
    Send-Hook 'UserPromptSubmit' "{`"session_id`":`"$b`",`"cwd`":`"C:\\work\\billing`",`"hook_event_name`":`"UserPromptSubmit`",`"prompt`":`"Migrate billing`"}"
    Send-Hook 'PermissionRequest' "{`"session_id`":`"$b`",`"cwd`":`"C:\\work\\billing`",`"hook_event_name`":`"PermissionRequest`",`"tool_name`":`"Bash`",`"tool_input`":{`"command`":`"npm test`"}}"
    Send-Hook 'Stop' "{`"session_id`":`"$c`",`"cwd`":`"C:\\work\\docs`",`"hook_event_name`":`"Stop`"}"
    Start-Sleep -Milliseconds 2500

    $widget = [WidgetCheck]::Widest($process.Id, 300)
    Test-That 'the widget appears with the first session' ($widget -ne [IntPtr]::Zero)
    if ($widget -eq [IntPtr]::Zero) { exit 1 }
    $r = New-Object WidgetCheck+RECT
    [WidgetCheck]::GetWindowRect($widget, [ref]$r) | Out-Null
    $high = [int][Math]::Round(98 * [WidgetCheck]::GetDpiForWindow($widget) / 96)
    Test-That "three rows: the widget is $high pixels high, 98 logical" ($r.B - $r.T -eq $high)
    Test-That 'showing the widget left the foreground where it was' ([WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)
    $style = [WidgetCheck]::GetWindowLong($widget, -20)
    Test-That 'WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW and WS_EX_TOPMOST are set, WS_EX_APPWINDOW is not' (
        ($style -band 0x08000000) -and ($style -band 0x80) -and ($style -band 0x8) -and -not ($style -band 0x40000))

    $x = [int](($r.L + $r.R) / 2); $y = $r.T + [int](($r.B - $r.T) / 5)
    Test-That 'the click point is on the widget' ([WidgetCheck]::At($x, $y) -eq $widget)
    [WidgetCheck]::SetCursorPos($x, $y) | Out-Null
    [WidgetCheck]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
    [WidgetCheck]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 500
    Test-That 'a click on the widget left the foreground where it was' ([WidgetCheck]::GetForegroundWindow() -eq $foregroundBefore)

    [WidgetCheck]::Shot($widget, $Picture)
    "picture: $Picture"
}
finally {
    $process.Kill(); $process.WaitForExit()
    Remove-Item -Recurse -Force $support
}
exit $failed
