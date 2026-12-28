# Checks the app's icon in the notification area under a real pointer, in Windows Sandbox only: it
# finds the icon on the taskbar or behind its arrow, presses it with both buttons and chooses the
# menu's lines. check.ps1 and projects-check.ps1 tell the icon's hidden window of a press instead,
# so that they can run where the taskbar is a person's. sandbox-check.ps1 runs it; on any other
# account it refuses.
#
# What it makes up: a stand-in agent (a copy of cmd.exe) in a classic console, waiting for a
# permission in a folder with `&` in its name, which a menu of Windows draws only when doubled.
# Exit code: the number of failed cases, 98 when the account is not the sandbox's.
param(
    [Parameter(Mandatory)] [string]$App,
    [Parameter(Mandatory)] [string]$Sender,
    [Parameter(Mandatory)] [string]$Pictures
)
$ErrorActionPreference = 'Stop'
if ($env:USERNAME -ne 'WDAGUtilityAccount') {
    'this check presses the taskbar with a real pointer and runs in Windows Sandbox only'
    exit 98
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class TrayCheck {
    public struct RECT { public int L, T, R, B; }
    public class Line { public string Name; public bool Ticked; public int X, Y; }
    delegate bool Each(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder text, int most);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder name, int most);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int show);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuStringW(IntPtr menu, uint item, StringBuilder text, int most, uint flags);
    [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr h, IntPtr menu, uint item, out RECT r);
    [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint item, uint flags);
    public static void Press(int x, int y, bool right) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(300);
        mouse_event(right ? 0x8u : 0x2u, 0, 0, 0, UIntPtr.Zero); mouse_event(right ? 0x10u : 0x4u, 0, 0, 0, UIntPtr.Zero);
    }
    // The visible window of `process` with this title, or the console window Windows says is its.
    public static IntPtr Titled(int process, string title) { return Find(process, (h, s) => { GetWindowTextW(h, s, 200); return s.ToString() == title && IsWindowVisible(h); }); }
    public static IntPtr ConsoleOf(int process) { return Find(process, (h, s) => { GetClassNameW(h, s, 200); return s.ToString() == "ConsoleWindowClass"; }); }
    static IntPtr Find(int process, Func<IntPtr, StringBuilder, bool> fits) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner != process || !fits(h, new StringBuilder(200))) return true;
            found = h; return false;
        }, IntPtr.Zero);
        return found;
    }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int attribute, out RECT r, int size);
    // The cross of a window's title bar; false when there is no window. The bounds are the drawn
    // frame's (DWMWA_EXTENDED_FRAME_BOUNDS), without the band around it that takes a resize.
    public static bool PressCross(IntPtr h) {
        RECT r;
        if (h == IntPtr.Zero || DwmGetWindowAttribute(h, 9, out r, 16) != 0) return false;
        int point = (int)GetDpiForWindow(h);
        Press(r.R - 23 * point / 96, r.T + 16 * point / 96, false);
        return true;
    }
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);
    // How light this process's open menu is, 0 to 255, by its background left of the lines; -1
    // when no menu is open.
    public static int MenuShade(int process) {
        IntPtr window = Find(process, (h, s) => { GetClassNameW(h, s, 200); return s.ToString() == "#32768" && IsWindowVisible(h); });
        if (window == IntPtr.Zero) return -1;
        RECT r; GetWindowRect(window, out r);
        IntPtr dc = GetDC(IntPtr.Zero); uint c = GetPixel(dc, r.L + 7, r.T + 12); ReleaseDC(IntPtr.Zero, dc);
        return (int)((c & 255) + (c >> 8 & 255) + (c >> 16 & 255)) / 3;
    }
    // The lines of this process's open menu, asked of its window (MN_GETHMENU); none when none is.
    public static Line[] MenuLines(int process) {
        var lines = new List<Line>();
        IntPtr window = Find(process, (h, s) => { GetClassNameW(h, s, 200); return s.ToString() == "#32768" && IsWindowVisible(h); });
        if (window == IntPtr.Zero) return lines.ToArray();
        IntPtr menu = SendMessageW(window, 0x1E1, IntPtr.Zero, IntPtr.Zero);
        for (uint i = 0; i < GetMenuItemCount(menu); i++) {
            var text = new StringBuilder(300); GetMenuStringW(menu, i, text, 300, 0x400);
            RECT r; GetMenuItemRect(IntPtr.Zero, menu, i, out r);
            lines.Add(new Line { Name = text.ToString(), Ticked = (GetMenuState(menu, i, 0x400) & 8) != 0, X = (r.L + r.R) / 2, Y = (r.T + r.B) / 2 });
        }
        return lines.ToArray();
    }
}
"@
$failed = 0
function Test-That($name, $passed) {
    if ($passed) { "PASS $name" } else { "FAIL $name"; $script:failed++; Save-Screen "tray-failed-$($script:failed)" }
}
function Save-Screen($name) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
    $graphics = [System.Drawing.Graphics]::FromImage($picture)
    $graphics.CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save((Join-Path $Pictures "$name.png"))
    $graphics.Dispose(); $picture.Dispose()
}
function Wait-Until($seconds, $holds) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $seconds) {
        if (& $holds) { return $true }
        Start-Sleep -Milliseconds 200
    }
    $false
}
$AE = [System.Windows.Automation.AutomationElement]
$every = [System.Windows.Automation.Condition]::TrueCondition
# The icons a visible part of the taskbar shows; the buttons of open windows are not among them.
function Get-Icons($class) {
    $only = New-Object System.Windows.Automation.PropertyCondition($AE::ClassNameProperty, $class)
    $bar = $AE::RootElement.FindFirst('Children', $only)
    if (-not $bar -or -not [TrayCheck]::IsWindowVisible([IntPtr]$bar.Current.NativeWindowHandle)) { return }
    $bar.FindAll('Descendants', $every) | Where-Object { $_.Current.ClassName -like 'SystemTray.*' -and $_.Current.BoundingRectangle.Width -gt 0 }
}
function Push-Element($element, [bool]$right) {
    $box = $element.Current.BoundingRectangle
    [TrayCheck]::Press([int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2), $right)
}
function Find-Icon {
    foreach ($try in 1..5) {
        $icon = 'Shell_TrayWnd', 'TopLevelWindowForOverflowXamlIsland' | ForEach-Object { Get-Icons $_ } |
            Where-Object { $_.Current.Name -like '*Agent Watch*' } | Select-Object -First 1
        if ($icon) { return $icon }
        $arrow = Get-Icons 'Shell_TrayWnd' | Where-Object { $_.Current.Name -like '*Hidden Icons*' } | Select-Object -First 1
        if ($arrow) { Push-Element $arrow $false }
        Start-Sleep -Milliseconds 800
    }
}
function Push-Icon([bool]$right) {
    # The panel behind the arrow closes after a press; caught while it does, the icon still says a
    # place and the press lands on the desktop.
    Start-Sleep -Milliseconds 1200
    $icon = Find-Icon
    if ($icon) { Push-Element $icon $right }
    [bool]$icon
}
function Open-Menu {
    if (-not (Push-Icon $true)) { return }
    Wait-Until 3 { [TrayCheck]::MenuLines($process.Id).Count } | Out-Null
    [TrayCheck]::MenuLines($process.Id)
}
# Chooses the menu's line of this name with the pointer; says whether there was one.
function Select-Line($name) {
    $line = Open-Menu | Where-Object { $_.Name -like $name } | Select-Object -First 1
    if ($line) { [TrayCheck]::Press($line.X, $line.Y, $false) }
    [bool]$line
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
function Get-Window { [TrayCheck]::Titled($process.Id, 'Agent Watch') }
# `Start at Login` on the General page, as something to turn; nothing when it is not in view.
function Get-LoginSwitch {
    $window = Get-Window
    if ($window -eq [IntPtr]::Zero) { return $null }
    $switch = $AE::FromHandle($window).FindFirst('Descendants', (New-Object System.Windows.Automation.PropertyCondition($AE::NameProperty, 'Start at Login')))
    if ($switch) { $switch.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern) }
}
# The window's own cross, pressed by the pointer. Slint's window tells UI Automation of no title bar,
# so the cross is found by its place: Windows draws it 46 points wide in the corner.
function Push-Cross { [TrayCheck]::PressCross((Get-Window)) }
# `Close window` in the menu of the window's button on the taskbar, pressed by the pointer. UI
# Automation sees nothing of that menu, neither under the desktop nor under the pointer, so the line
# is found by its place: the last one, 31 points above the taskbar, which is 48 points high. The
# picture says what was pressed.
function Push-CloseWindow {
    $bar = $AE::RootElement.FindFirst('Children', (New-Object System.Windows.Automation.PropertyCondition($AE::ClassNameProperty, 'Shell_TrayWnd')))
    # The taskbar draws the button some time after the window is on the screen.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $button = $bar.FindAll('Descendants', $every) | Where-Object { $_.Current.ClassName -like 'Taskbar.TaskListButton*' }
        # A debug build has no name of its own: the taskbar calls it by its file's.
        $ours = $button | Where-Object { $_.Current.Name -like '*agent?watch*' } | Select-Object -First 1
        if (-not $ours) { Start-Sleep -Milliseconds 200 }
    } while (-not $ours -and $clock.Elapsed.TotalSeconds -lt 5)
    if (-not $ours) { $script:menu = "among: $(@($button | ForEach-Object { $_.Current.Name }) -join ', ')"; return $false }
    $box = $ours.Current.BoundingRectangle
    Push-Element $ours $true
    Start-Sleep -Milliseconds 1500
    Save-Screen 'taskbar-menu'
    $top = $bar.Current.BoundingRectangle.Y
    $point = $bar.Current.BoundingRectangle.Height / 48
    [TrayCheck]::Press([int]($box.X + $box.Width / 2), [int]($top - 31 * $point), $false)
    $true
}
# The window is away, the app runs on and its icon is still in the notification area.
function Test-InTray { (Wait-Until 5 { (Get-Window) -eq [IntPtr]::Zero }) -and -not $process.HasExited -and [bool](Find-Icon) }
function Test-Open($title) { [TrayCheck]::Titled($process.Id, $title) -ne [IntPtr]::Zero }

$utf8 = New-Object System.Text.UTF8Encoding $false
$support = Join-Path $env:TEMP ("aw-tray-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force "$support\AgentWatch", "$support\claude\versions" | Out-Null
$support = (Get-Item $support).FullName
$env:AGENT_WATCH_SUPPORT_DIR = $support; $env:AGENT_WATCH_HOME_DIR = $support
$now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
[IO.File]::WriteAllText("$support\AgentWatch\agents-heard.json", "{`"heard`":{`"claude`":$now},`"installed`":[`"claude`"]}", $utf8)
[IO.File]::WriteAllText("$support\hook.json", '{"session_id":"31313131-3131-4131-8131-313131313131","cwd":"C:\\work\\pears & plums","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"npm test"}}', $utf8)
[IO.File]::WriteAllText("$support\agent.cmd", "@`"$Sender`" --source claude --event PermissionRequest < `"$support\hook.json`"`r`n@ping -n 300 127.0.0.1 >nul`r`n", $utf8)
$agent = "$support\claude\versions\9.9.9.exe"
Copy-Item "$env:SystemRoot\System32\cmd.exe" $agent
# A debug build writes its start at login here, where Windows starts nothing from.
$loginKey = 'HKCU:\Software\AgentWatch\Debug\Run'

$process = Start-Process $App -PassThru
$console = $null
try {
    Wait-Until 10 { Test-Open 'Agent Watch widget' } | Out-Null
    $console = Start-Process conhost.exe -ArgumentList "`"$agent`" /d /c `"$support\agent.cmd`"" -PassThru
    Test-That 'the icon is in the notification area and says a chat waits' (
        Wait-Until 15 { $icon = Find-Icon; $icon -and $icon.Current.Name -like '*1 needs you*' })
    $lines = @(Open-Menu)
    Save-Screen 'tray-menu'
    Test-That 'the right button opens the menu with the waiting chat, its ampersand kept' (@($lines.Name) -like '*pears && plums').Count
    Test-That 'the menu names Projects & Recent with its ampersand' (@($lines.Name) -like 'Projects && Recent*').Count
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Start-Sleep -Milliseconds 500

    # The colours of Windows' menus follow the account's apps, also when that changes under a
    # running program.
    $personalize = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    foreach ($light in 0, 1) {
        Set-ItemProperty $personalize AppsUseLightTheme $light
        Start-Sleep -Milliseconds 800
        Open-Menu | Out-Null
        Start-Sleep -Milliseconds 400
        $shade = [TrayCheck]::MenuShade($process.Id)
        if (-not $light) { Save-Screen 'tray-menu-dark' }
        $name = if ($light) { 'light' } else { 'dark' }
        Test-That "with $name apps the icon's menu is $name`: $shade of 255" (
            $shade -ge 0 -and $(if ($light) { $shade -gt 200 } else { $shade -lt 80 }))
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        Start-Sleep -Milliseconds 500
    }

    Test-That 'Hide Widget hides it' ((Select-Line 'Hide Widget*') -and (Wait-Until 5 { -not (Test-Open 'Agent Watch widget') }))
    Test-That 'Show Widget shows it' ((Select-Line 'Show Widget*') -and (Wait-Until 5 { Test-Open 'Agent Watch widget' }))

    $stand = Get-CimInstance Win32_Process -Filter "Name='9.9.9.exe'"
    $window = [TrayCheck]::ConsoleOf($stand.ProcessId)
    [TrayCheck]::ShowWindow($window, 6) | Out-Null
    Test-That 'the chat''s line brings its minimized console to the front' ((Select-Line '*pears && plums') -and
        (Wait-Until 5 { [TrayCheck]::GetForegroundWindow() -eq $window -and -not [TrayCheck]::IsIconic($window) }))

    Test-That 'Settings opens the settings' ((Select-Line 'Settings*') -and (Wait-Until 5 { (Get-Tab (Get-Window)) -eq 'Settings' }))
    Test-That 'the menu''s Projects & Recent opens that tab of the same window' ((Select-Line 'Projects*') -and
        (Wait-Until 5 { (Get-Tab (Get-Window)) -eq 'Projects & Recent' }))
    [TrayCheck]::ShowWindow((Get-Window), 6) | Out-Null
    Test-That 'the left button brings Projects & Recent back to the front' ((Push-Icon $false) -and
        (Wait-Until 5 { $projects = Get-Window; [TrayCheck]::GetForegroundWindow() -eq $projects -and -not [TrayCheck]::IsIconic($projects) }))

    # Closing the window quits nothing, whichever way it is closed.
    Test-That 'the window''s cross puts it away and leaves the app at its icon' ((Push-Cross) -and (Test-InTray))
    Test-That 'the icon opens it again' ((Push-Icon $false) -and (Wait-Until 5 { (Get-Tab (Get-Window)) -eq 'Projects & Recent' }))
    $closed = Push-CloseWindow
    Test-That "Close window on the taskbar puts it away and leaves the app at its icon $menu" ($closed -and (Test-InTray))
    Test-That 'the widget stays through both' (Test-Open 'Agent Watch widget')
    Test-That 'the menu opens the settings after them' ((Select-Line 'Settings*') -and (Wait-Until 5 { (Get-Tab (Get-Window)) -eq 'Settings' }))

    Test-That 'Start at Login writes this program, in quotes' ((Select-Line 'Start at Login') -and
        (Wait-Until 5 { (Get-ItemProperty $loginKey -ErrorAction SilentlyContinue).'Agent Watch' -eq "`"$App`"" }))
    # The settings, opened above, stand on the General page, whose switch is the same setting.
    Test-That 'the switch in the settings turns on with it' (Wait-Until 5 { (Get-LoginSwitch).Current.ToggleState -eq 'On' })
    $line = Open-Menu | Where-Object { $_.Name -eq 'Start at Login' }
    Test-That 'the line is ticked then' ($line -and $line.Ticked)
    if ($line) { [TrayCheck]::Press($line.X, $line.Y, $false) }
    Test-That 'chosen again, it takes the program out' (
        Wait-Until 5 { -not (Get-ItemProperty $loginKey -ErrorAction SilentlyContinue).'Agent Watch' })
    $switch = Get-LoginSwitch
    if ($switch) { $switch.Toggle() }
    Start-Sleep -Milliseconds 600
    $line = Open-Menu | Where-Object { $_.Name -eq 'Start at Login' }
    Test-That 'turned on in the settings, the line is ticked too' ($line -and $line.Ticked)
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    Start-Sleep -Milliseconds 500

    $null = $process.Handle
    Test-That 'Quit Agent Watch Completely ends the app' ((Select-Line 'Quit Agent Watch Completely') -and $process.WaitForExit(5000) -and $process.ExitCode -eq 0)
} finally {
    foreach ($started in $process, $console) {
        if ($started -and -not $started.HasExited) { Stop-Process -Id $started.Id -Force -ErrorAction SilentlyContinue }
    }
    Get-Process 9.9.9, PING -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
"$failed failed"
exit $failed
