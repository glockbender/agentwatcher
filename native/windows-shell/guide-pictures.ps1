# Takes the pictures of docs/guide/windows.md, in Windows Sandbox only: the widget beside the
# icon's open menu, Projects & Recent and the Git Protection page. sandbox-check.ps1 -PicturesOnly
# runs it; on any other account it refuses, because it paints the desktop and presses the taskbar.
#
# What it makes up is the cast of ReadmeShowcase.swift, so that both systems' pictures show the same
# seven sessions: stand-ins for Claude Desktop's and Codex Desktop's agents (copies of cmd.exe, as in
# projects-check.ps1), two sessions of no process, and repositories under C:\Users\someone.
# The sandbox has neither agent's app, so a row shows the agent's coloured square, not its logo.
# Exit code: the number of failed cases, 98 when the account is not the sandbox's.
param(
    [Parameter(Mandatory)] [string]$App,
    [Parameter(Mandatory)] [string]$Sender,
    [Parameter(Mandatory)] [string]$Pictures
)
$ErrorActionPreference = 'Stop'
if ($env:USERNAME -ne 'WDAGUtilityAccount') {
    'this script paints the desktop and presses the taskbar and runs in Windows Sandbox only'
    exit 98
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @"
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text;
public static class Pictures {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    delegate bool Each(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder text, int most);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder name, int most);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfoW(uint action, uint value, string text, uint flags);
    [DllImport("user32.dll")] public static extern bool SetSysColors(int count, int[] elements, int[] colours);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int attribute, out RECT r, int size);
    public static void Press(int x, int y, bool right) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(300);
        mouse_event(right ? 0x8u : 0x2u, 0, 0, 0, UIntPtr.Zero); mouse_event(right ? 0x10u : 0x4u, 0, 0, 0, UIntPtr.Zero);
    }
    public static IntPtr Titled(int process, string title) { return Find(process, (h, s) => { GetWindowTextW(h, s, 200); return s.ToString() == title; }); }
    public static IntPtr Menu(int process) { return Find(process, (h, s) => { GetClassNameW(h, s, 200); return s.ToString() == "#32768"; }); }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string name, string title);
    public static bool HasTaskbar() { return FindWindowW("Shell_TrayWnd", null) != IntPtr.Zero; }
    static IntPtr Find(int process, Func<IntPtr, StringBuilder, bool> fits) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner != process || !IsWindowVisible(h) || !fits(h, new StringBuilder(200))) return true;
            found = h; return false;
        }, IntPtr.Zero);
        return found;
    }
    // A window without the invisible border Windows keeps around it for the mouse, and without the
    // line of its frame, which PrintWindow draws black.
    public static void Shot(IntPtr h, string file) {
        RECT r, seen; GetWindowRect(h, out r); DwmGetWindowAttribute(h, 9, out seen, 16);
        using (var whole = new Bitmap(r.R - r.L, r.B - r.T)) {
            using (var graphics = Graphics.FromImage(whole)) { IntPtr dc = graphics.GetHdc(); PrintWindow(h, dc, 2); graphics.ReleaseHdc(dc); }
            using (var part = whole.Clone(new Rectangle(seen.L - r.L + 1, seen.T - r.T + 1, seen.R - seen.L - 2, seen.B - seen.T - 2), System.Drawing.Imaging.PixelFormat.Format24bppRgb)) part.Save(file);
        }
    }
    public static void Screen(int l, int t, int r, int b, string file) {
        using (var picture = new Bitmap(r - l, b - t, System.Drawing.Imaging.PixelFormat.Format24bppRgb)) {
            using (var graphics = Graphics.FromImage(picture)) graphics.CopyFromScreen(l, t, 0, 0, picture.Size);
            picture.Save(file);
        }
    }
}
"@
$failed = 0
function Test-That($name, $passed) {
    if ($passed) { "PASS $name" } else { "FAIL $name"; $script:failed++ }
}
function Wait-Until($seconds, $holds) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $seconds) {
        if (& $holds) { return $true }
        Start-Sleep -Milliseconds 200
    }
    $false
}

# Dark mode, for the apps and for the taskbar, as the README's other pictures are. Explorer is
# started again: it reads the setting for the taskbar at its start.
$look = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
Set-ItemProperty $look -Name AppsUseLightTheme -Value 0 -Type DWord
Set-ItemProperty $look -Name SystemUsesLightTheme -Value 0 -Type DWord
Stop-Process -Name explorer -Force
Test-That 'the taskbar is back in dark mode' (Wait-Until 20 { [Pictures]::HasTaskbar() })
Start-Sleep -Seconds 3

# A plain colour in place of the wallpaper. The desktop stays at 100%: the sandbox offers its
# session no other scale (Measured on Windows 10.0.22621), and the menu is drawn by Windows.
[Pictures]::SetThreadDpiAwarenessContext([IntPtr](-4)) | Out-Null
[Pictures]::SystemParametersInfoW(20, 0, '', 3) | Out-Null
[Pictures]::SetSysColors(1, @(1), @(0x45382E)) | Out-Null

$utf8 = New-Object System.Text.UTF8Encoding $false
$someone = 'C:\Users\someone'
$support = "$someone\AppData\Roaming"
$sessions = "$someone\.codex\sessions\2026\12\21"
$desktop = "$someone\AppData\Local\WindowsApps\OpenAI.Codex_9.9.9.0_x64__2p2nqsd0c76g0\app"
$tools = "$someone\AppData\Local\tools"
New-Item -ItemType Directory -Force "$support\AgentWatch", "$tools\claude\versions", "$tools\hooks", "$tools\codex\bin", $desktop, $sessions, "$someone\.claude\sessions", "$someone\.claude\projects\p" | Out-Null
function Write-Json($file, $value) { [IO.File]::WriteAllText($file, ($value | ConvertTo-Json -Compress -Depth 9) + "`n", $utf8) }
$now = [DateTimeOffset]::UtcNow
Write-Json "$support\AgentWatch\agents-heard.json" @{ heard = @{ claude = $now.ToUnixTimeSeconds(); codex = $now.ToUnixTimeSeconds() }; installed = @('claude', 'codex') }
Write-Json "$support\AgentWatch\settings.json" @{ showsUsageLimitsInMenu = $true }
Write-Json "$someone\.claude.json" @{ cachedUsageUtilization = @{ fetchedAtMs = $now.AddMinutes(-1).ToUnixTimeMilliseconds(); utilization = @{
    five_hour = @{ utilization = 23; resets_at = $now.AddHours(2).ToString('yyyy-MM-ddTHH:mm:ssZ') }
    seven_day = @{ utilization = 41; resets_at = $now.AddDays(4).ToString('yyyy-MM-ddTHH:mm:ssZ') } } } }
# A Codex on the search path, so that the Git Protection page offers its trust button.
[IO.File]::WriteAllText("$tools\codex.cmd", "@powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$(Join-Path $PSScriptRoot 'codex-app-server.ps1')`"`r`n")
$env:PATH = "$tools;C:\aw\git\cmd;$env:PATH"
$env:AGENT_WATCH_SUPPORT_DIR = $support; $env:AGENT_WATCH_HOME_DIR = $someone; $env:CODEX_HOME = "$someone\.codex"

foreach ($copy in @('checkout-api', 'main'), @('web-app', 'main'), @('search', 'search-index'), @('infra', 'ingress-v2'), @('billing', 'billing-v2')) {
    $folder = "$someone\Projects\$($copy[0])"
    New-Item -ItemType Directory -Force $folder | Out-Null
    git -c init.defaultBranch=main init --quiet $folder
    git -C $folder -c user.name=someone -c user.email=someone@example.invalid commit --quiet --allow-empty -m start
    if ($copy[1] -ne 'main') { git -C $folder switch --quiet -c $copy[1] }
}
$worktree = "$someone\Projects\.worktrees\checkout-api\login-test"
$ErrorActionPreference = 'Continue'
git -C "$someone\Projects\checkout-api" worktree add --quiet -b fix/login-test $worktree 2>&1 | Out-Null
$ErrorActionPreference = 'Stop'

# One hook as a file for `cmd <`; returns the command that sends it.
$script:hooks = 0
function New-Send($source, $event, $body) {
    $file = "$tools\hooks\$($script:hooks++; $script:hooks).json"
    $body.hook_event_name = $event
    Write-Json $file $body
    "@`"$Sender`" --source $source --event $event < `"$file`""
}
function New-Claude($id, $name, $folder, $branch, $tokens) {
    $transcript = "$someone\.claude\projects\p\$id.jsonl"
    $lines = @(@{ isSidechain = $false; type = 'user'; sessionId = $id; cwd = $folder; gitBranch = $branch; message = @{ role = 'user'; content = 'Go' } }, @{ type = 'ai-title'; aiTitle = $name; sessionId = $id })
    if ($tokens) {
        $lines += @{ isSidechain = $false; type = 'assistant'; sessionId = $id; cwd = $folder; gitBranch = $branch; timestamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
            message = @{ model = 'claude-opus-5-5'; id = 'msg_1'; type = 'message'; role = 'assistant'; stop_reason = 'tool_use'
                content = @(@{ type = 'tool_use'; id = 'toolu_1'; name = 'Bash' }); usage = @{ input_tokens = $tokens; output_tokens = 1 } } }
    }
    [IO.File]::WriteAllText($transcript, (($lines | ForEach-Object { $_ | ConvertTo-Json -Compress -Depth 9 }) -join "`n") + "`n", $utf8)
    @{ session_id = $id; transcript_path = $transcript; cwd = $folder }
}
function New-Codex($id, $name, $folder, $branch) {
    $rollout = "$sessions\rollout-2026-12-21T10-00-00-$id.jsonl"
    Write-Json $rollout @{ type = 'session_meta'; payload = @{ id = $id; thread_source = 'user'; source = 'vscode'; cwd = $folder; git = @{ branch = $branch } } }
    [IO.File]::AppendAllText("$someone\.codex\session_index.jsonl", "{`"id`":`"$id`",`"thread_name`":`"$name`"}`n", $utf8)
    @{ session_id = $id; transcript_path = $rollout; cwd = $folder }
}
# The token count Codex writes: the share of its context, and the plan's limits.
function Add-Tokens($body) {
    $line = @{ type = 'event_msg'; timestamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ'); payload = @{ type = 'token_count'
        info = @{ total_token_usage = @{ total_tokens = 170000 }; last_token_usage = @{ input_tokens = 160000; total_tokens = 162800 }; model_context_window = 258400 }
        rate_limits = @{ limit_id = 'codex'
            primary = @{ used_percent = 31; window_minutes = 300; resets_at = $now.AddMinutes(40).ToUnixTimeSeconds() }
            secondary = @{ used_percent = 12; window_minutes = 10080; resets_at = $now.AddDays(5).ToUnixTimeSeconds() } } } }
    [IO.File]::AppendAllText($body.transcript_path, ($line | ConvertTo-Json -Compress -Depth 9) + "`n", $utf8)
}
function Add-To($body, $more) { $all = $body.Clone(); foreach ($key in $more.Keys) { $all[$key] = $more[$key] }; $all }
$agents = @()
function Start-Hidden($program, $script) {
    $start = New-Object System.Diagnostics.ProcessStartInfo $program
    $start.Arguments = "/d /c `"$script`""; $start.UseShellExecute = $false; $start.CreateNoWindow = $true
    $agent = [System.Diagnostics.Process]::Start($start)
    $script:agents += $agent
    $agent
}
$claude = "$tools\claude\versions\9.9.9.exe"
Copy-Item "$env:SystemRoot\System32\cmd.exe" $claude
Copy-Item "$env:SystemRoot\System32\cmd.exe" "$desktop\ChatGPT.exe"
Copy-Item "$env:SystemRoot\System32\cmd.exe" "$tools\codex\bin\codex.exe"
# A chat of Claude Desktop: the agent waits until Claude Code's record of it is written.
function Start-Chat($body, $sends) {
    $script = "$tools\$($body.session_id).cmd"; $go = "$tools\$($body.session_id).go"
    [IO.File]::WriteAllText($script, (@('@echo off', ':wait', "if not exist `"$go`" (ping -n 2 127.0.0.1 >nul & goto wait)") + $sends + 'ping -n 900 127.0.0.1 >nul' -join "`r`n") + "`r`n", $utf8)
    $agent = Start-Hidden $claude $script
    Write-Json "$someone\.claude\sessions\$($agent.Id).json" @{ pid = $agent.Id; startedAt = ([DateTimeOffset]$agent.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds()
        entrypoint = 'claude-desktop'; sessionId = $body.session_id; hostSessionId = "local_$($body.session_id)"; cwd = $body.cwd }
    [IO.File]::WriteAllText($go, '')
}
function Send-Now($sends) {
    [IO.File]::WriteAllText("$tools\now.cmd", ($sends -join "`r`n") + "`r`n", $utf8)
    cmd /d /c "`"$tools\now.cmd`""
}

$link = Start-Process $App -ArgumentList '--connect claude' -PassThru -Wait
$link = Start-Process $App -ArgumentList '--connect codex' -PassThru -Wait
$process = Start-Process $App -PassThru
try {
    Test-That 'the app runs' (Wait-Until 15 { -not $process.HasExited -and (Get-Process -Id $process.Id).Threads.Count -gt 3 })
    # Oldest first, some seconds apart, so that the rows' clocks differ as in an ordinary afternoon.
    $projects = "$someone\Projects"
    $update = New-Codex 'dddddddd-0001-4001-8001-dddddddddddd' 'Update dependencies' "$projects\web-app" 'deps/october'
    $review = New-Codex 'dddddddd-0002-4002-8002-dddddddddddd' 'Review the release notes' "$projects\web-app" 'main'
    Add-Tokens $update
    $threads = @((New-Send 'codex' 'UserPromptSubmit' (Add-To $update @{ prompt = 'Go' })), (New-Send 'codex' 'Stop' $update.Clone()), '@ping -n 50 127.0.0.1 >nul',
        (New-Send 'codex' 'UserPromptSubmit' (Add-To $review @{ prompt = 'Go' })),
        (New-Send 'codex' 'PermissionRequest' (Add-To $review @{ tool_name = 'Bash'; tool_input = @{ command = 'npm test' } })), '@ping -n 900 127.0.0.1 >nul')
    [IO.File]::WriteAllText("$tools\codex-host.cmd", ($threads -join "`r`n") + "`r`n", $utf8)
    [IO.File]::WriteAllText("$tools\codex-app.cmd", "@`"$tools\codex\bin\codex.exe`" /d /c `"$tools\codex-host.cmd`"`r`n", $utf8)
    Start-Hidden "$desktop\ChatGPT.exe" "$tools\codex-app.cmd" | Out-Null
    Start-Sleep -Seconds 3

    $cart = New-Claude 'aaaaaaaa-0001-4001-8001-aaaaaaaaaaaa' 'Move the cart to the new API' "$projects\checkout-api" 'main'
    Start-Chat $cart @((New-Send 'claude' 'UserPromptSubmit' (Add-To $cart @{ prompt = 'Go' })), (New-Send 'claude' 'Stop' $cart.Clone()))
    Start-Sleep -Seconds 20
    $ingress = New-Claude 'aaaaaaaa-0002-4002-8002-aaaaaaaaaaaa' 'Refactor the ingress' "$projects\infra" 'ingress-v2'
    Send-Now @((New-Send 'claude' 'UserPromptSubmit' (Add-To $ingress @{ prompt = 'Go' })), (New-Send 'claude' 'StopFailure' (Add-To $ingress @{ error = 'server_error' })))
    Start-Sleep -Seconds 18
    $billing = New-Claude 'aaaaaaaa-0003-4003-8003-aaaaaaaaaaaa' 'Migrate billing to v2' "$projects\billing" 'billing-v2'
    Send-Now @((New-Send 'claude' 'UserPromptSubmit' (Add-To $billing @{ prompt = 'Go' })), (New-Send 'claude' 'SubagentStart' (Add-To $billing @{ agent_id = 'agent-1'; agent_type = 'general-purpose' })),
        (New-Send 'claude' 'Stop' (Add-To $billing @{ background_tasks = @(@{ id = 'agent-1'; type = 'subagent'; status = 'running' }) })))
    Start-Sleep -Seconds 16
    $search = New-Claude 'aaaaaaaa-0004-4004-8004-aaaaaaaaaaaa' 'Plan the search index' "$projects\search" 'search-index'
    Start-Chat $search @(New-Send 'claude' 'UserPromptSubmit' (Add-To $search @{ prompt = 'Go'; permission_mode = 'plan' }))
    Start-Sleep -Seconds 12
    $login = New-Claude 'aaaaaaaa-0005-4005-8005-aaaaaaaaaaaa' 'Fix the flaky login test' $worktree 'fix/login-test' 82000
    Start-Chat $login @((New-Send 'claude' 'UserPromptSubmit' (Add-To $login @{ prompt = 'Go' })), (New-Send 'claude' 'SubagentStart' (Add-To $login @{ agent_id = 'agent-2'; agent_type = 'general-purpose' })),
        (New-Send 'claude' 'PreToolUse' (Add-To $login @{ tool_name = 'Bash'; tool_use_id = 'toolu_1'; tool_input = @{ command = 'npm test' } })))
    Start-Sleep -Seconds 14

    $AE = [System.Windows.Automation.AutomationElement]; $kinds = [System.Windows.Automation.ControlType]
    $every = [System.Windows.Automation.Condition]::TrueCondition
    function Get-Parts($window, $kind) { @($AE::FromHandle($window).FindAll('Descendants', $every) | Where-Object { $_.Current.ControlType -eq $kind }) }
    $widget = [Pictures]::Titled($process.Id, 'Agent Watch widget')
    $rows = @(Get-Parts $widget $kinds::ListItem | ForEach-Object { $_.Current.Name })
    "rows: $($rows -join ' | ')"
    Test-That "the widget shows the seven sessions: $($rows.Count)" ($rows.Count -eq 7)

    # The icon out from behind the taskbar's arrow, as a person drags it.
    Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction SilentlyContinue |
        Where-Object { (Get-ItemProperty $_.PSPath).ExecutablePath -like '*agent-watch*' } |
        ForEach-Object { Set-ItemProperty $_.PSPath -Name IsPromoted -Value 1 -Type DWord }
    Start-Sleep -Seconds 2
    function Open-Menu {
        $only = New-Object System.Windows.Automation.PropertyCondition($AE::ClassNameProperty, 'Shell_TrayWnd')
        $icon = $AE::RootElement.FindFirst('Children', $only).FindAll('Descendants', $every) |
            Where-Object { $_.Current.ClassName -like 'SystemTray.*' -and $_.Current.Name -like '*Agent Watch*' -and $_.Current.BoundingRectangle.Width -gt 0 } | Select-Object -First 1
        if (-not $icon) { return [IntPtr]::Zero }
        $box = $icon.Current.BoundingRectangle
        # At its upper edge: Windows opens the menu above the pointer, and so beside the icon, not over it.
        [Pictures]::Press([int]($box.X + $box.Width / 2), [int]($box.Y + 2), $true)
        Wait-Until 3 { [Pictures]::Menu($process.Id) -ne [IntPtr]::Zero } | Out-Null
        [Pictures]::Menu($process.Id)
    }
    $menu = Open-Menu
    Test-That 'the icon stands on the taskbar and opens its menu' ($menu -ne [IntPtr]::Zero)
    if ($menu -ne [IntPtr]::Zero) {
        $m = New-Object Pictures+RECT; $w = New-Object Pictures+RECT
        [Pictures]::GetWindowRect($menu, [ref]$m) | Out-Null
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        [Pictures]::GetWindowRect($widget, [ref]$w) | Out-Null
        $gap = [int]([Pictures]::GetDpiForWindow($widget) / 4)
        $top = $m.B - $gap - ($w.B - $w.T)
        [Pictures]::SetWindowPos($widget, [IntPtr]::Zero, $m.L - $gap - ($w.R - $w.L), $top, 0, 0, 0x15) | Out-Null
        Start-Sleep -Seconds 1
        Open-Menu | Out-Null
        Start-Sleep -Milliseconds 700
        [Pictures]::GetWindowRect($widget, [ref]$w) | Out-Null
        $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $taskbar = $AE::RootElement.FindFirst('Children', (New-Object System.Windows.Automation.PropertyCondition($AE::ClassNameProperty, 'Shell_TrayWnd'))).Current.BoundingRectangle
        "widget $($w.L),$($w.T) to $($w.R),$($w.B); menu $($m.L),$($m.T) to $($m.R),$($m.B); taskbar $taskbar; screen $screen"
        [Pictures]::Screen($w.L - $gap, [Math]::Min($m.T, $w.T) - $gap, [int]$taskbar.Right, [int]$taskbar.Bottom, "$Pictures\windows-widget.png")
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    }

    $second = Start-Process $App -ArgumentList 'agentwatch-dev://projects/' -PassThru
    $title = 'Projects & Recent'
    Test-That "$title opens" (Wait-Until 10 { [Pictures]::Titled($process.Id, $title) -ne [IntPtr]::Zero })
    $window = [Pictures]::Titled($process.Id, $title)
    Wait-Until 10 { @(Get-Parts $window $kinds::ListItem | Where-Object { $_.Current.Name -in 'checkout-api', 'search', 'web-app' }).Count -eq 3 } | Out-Null
    Start-Sleep -Seconds 1
    $texts = @(Get-Parts $window $kinds::Text | ForEach-Object { $_.Current.Name })
    "projects: $($texts -join ' | ')"
    Test-That 'it lists the five desktop chats' (@($texts -like 'Claude *someone*').Count + @($texts -like 'Codex *someone*').Count -eq 5)
    [Pictures]::Shot($window, "$Pictures\windows-projects.png")

    $third = Start-Process $App -ArgumentList 'agentwatch-dev://settings/' -PassThru
    Test-That 'the settings open' (Wait-Until 10 { [Pictures]::Titled($process.Id, 'Agent Watch Settings') -ne [IntPtr]::Zero })
    $window = [Pictures]::Titled($process.Id, 'Agent Watch Settings')
    $page = $null
    Wait-Until 5 { $script:page = Get-Parts $window $kinds::ListItem | Where-Object { $_.Current.Name -eq 'Git Protection' } | Select-Object -First 1; $script:page } | Out-Null
    $page.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select()
    Start-Sleep -Seconds 1
    foreach ($profile in 1..2) {
        $install = Get-Parts $window $kinds::Button | Where-Object { $_.Current.Name -eq "Install$([char]0x2026)" } | Select-Object -First 1
        if ($install) { $install.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); Start-Sleep -Seconds 1 }
    }
    $buttons = @(Get-Parts $window $kinds::Button | ForEach-Object { $_.Current.Name })
    "buttons: $($buttons -join ' | ')"
    Test-That 'both profiles are protected' (@($buttons -eq "Remove$([char]0x2026)").Count -eq 2)
    [Pictures]::Shot($window, "$Pictures\windows-git-protection.png")
} catch {
    "FAIL the pictures were not finished: $_ at $($_.InvocationInfo.ScriptLineNumber)"; $failed++
} finally {
    if (-not $process.HasExited) { $process.Kill() }
    $agents | Where-Object { -not $_.HasExited } | ForEach-Object { cmd /c "taskkill /t /f /pid $($_.Id) >nul 2>&1" }
}
exit $failed
