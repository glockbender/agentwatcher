# Checks the Projects & Recent tab of a debug build's window, in Windows Sandbox only: it gives the
# account a program of its own for claude:// and codex:// links, so that a click on a chat is seen
# to open the chat's link and nothing else. sandbox-check.ps1 runs it; on any other account it refuses.
#
# What it makes up: two Git repositories, a stand-in for Claude Desktop's agent (a copy of cmd.exe
# with Claude Code's record of its process), one for Codex Desktop (two copies of cmd.exe, the upper
# in a folder named as the app's package), a session in no terminal that waits for a person, and a
# Codex transcript with a quota; and windows that stand in for the two clients. Everything lies in a folder of its own in TEMP.
# Exit code: the number of failed cases, 98 when the account is not the sandbox's.
param(
    [Parameter(Mandatory)] [string]$App,
    [Parameter(Mandatory)] [string]$Sender,
    [Parameter(Mandatory)] [string]$Pictures
)
$ErrorActionPreference = 'Stop'
if ($env:USERNAME -ne 'WDAGUtilityAccount') {
    'this check registers a program for claude:// and codex:// links and runs in Windows Sandbox only'
    exit 98
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @"
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text;
public static class ProjectsCheck {
    public struct RECT { public int L, T, R, B; }
    delegate bool Each(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder text, int most);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
    // A left click there, put in by a program: Windows takes it for a person's.
    public static void Click(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(300);
        mouse_event(0x2, 0, 0, 0, UIntPtr.Zero); mouse_event(0x4, 0, 0, 0, UIntPtr.Zero);
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder name, int most);
    // A left click on the app's icon, as the taskbar tells its hidden window of one.
    public static bool ClickIcon(int process) {
        IntPtr icon = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner != process) return true;
            var name = new StringBuilder(100); GetClassNameW(h, name, 100);
            if (name.ToString() != "SlintSystemTrayWindow") return true;
            icon = h; return false;
        }, IntPtr.Zero);
        if (icon == IntPtr.Zero) return false;
        PostMessageW(icon, 0x8001, (IntPtr)1, (IntPtr)0x202);
        return true;
    }
    // The visible window of this process with this title: only the app's own are asked.
    public static IntPtr Titled(int process, string title) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner != process || !IsWindowVisible(h)) return true;
            var text = new StringBuilder(200); GetWindowTextW(h, text, 200);
            if (text.ToString() != title) return true;
            found = h; return false;
        }, IntPtr.Zero);
        return found;
    }
    public static void Shot(IntPtr h, string file) {
        RECT r; GetWindowRect(h, out r);
        using (var picture = new Bitmap(r.R - r.L, r.B - r.T)) {
            using (var graphics = Graphics.FromImage(picture)) {
                IntPtr dc = graphics.GetHdc(); PrintWindow(h, dc, 2); graphics.ReleaseHdc(dc);
            }
            picture.Save(file);
        }
    }
}
"@
$failed = 0
function Test-That($name, $passed) {
    if ($passed) { "PASS $name" } else { "FAIL $name"; $script:failed++ }
}
$utf8 = New-Object System.Text.UTF8Encoding $false
$support = Join-Path $env:TEMP ("aw-projects-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $support | Out-Null
$support = (Get-Item $support).FullName
$ellipsis = [string][char]0x2026; $dot = " $([char]0xB7) "

# The program for claude:// and codex:// links: it writes down what it was given.
$openedFile = Join-Path $support 'opened.txt'
foreach ($name in 'claude', 'codex') {
    $scheme = "HKCU:\Software\Classes\$name"
    New-Item -Force "$scheme\shell\open\command" | Out-Null
    Set-ItemProperty $scheme -Name 'URL Protocol' -Value ''
    Set-ItemProperty "$scheme\shell\open\command" -Name '(default)' -Value "cmd.exe /d /c echo %1>>`"$openedFile`""
}

# Two repositories, one with a branch of its own name.
$git = 'C:\aw\git\cmd\git.exe'
$repositories = @{}
foreach ($name in 'orchard', 'harbour') {
    $folder = Join-Path $support "work\$name"
    New-Item -ItemType Directory -Force $folder | Out-Null
    & $git -c init.defaultBranch=main init --quiet $folder
    & $git -C $folder -c user.name=check -c user.email=check@example.invalid commit --quiet --allow-empty -m start
    $repositories[$name] = $folder
}
$env:PATH = "C:\aw\git\cmd;$env:PATH"

function Start-App($argument) {
    $start = New-Object System.Diagnostics.ProcessStartInfo $App
    $start.UseShellExecute = $false
    $start.Arguments = $argument
    $start.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $start.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    [System.Diagnostics.Process]::Start($start)
}
function Wait-Until($seconds, $holds) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $seconds) {
        if (& $holds) { return $true }
        Start-Sleep -Milliseconds 200
    }
    $false
}
$tree = [System.Windows.Automation.TreeScope]::Descendants
$every = [System.Windows.Automation.Condition]::TrueCondition
# The window's parts of one kind that are on the screen, as a screen reader finds them.
function Get-Parts($kind) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:window)
    @($root.FindAll($tree, $every) | Where-Object { $_.Current.ControlType -eq $kind })
}
$button = [System.Windows.Automation.ControlType]::Button
$item = [System.Windows.Automation.ControlType]::ListItem
$text = [System.Windows.Automation.ControlType]::Text
$field = [System.Windows.Automation.ControlType]::Edit
$tabItem = [System.Windows.Automation.ControlType]::TabItem
function Get-Names($kind) { @(Get-Parts $kind | ForEach-Object { $_.Current.Name }) }
function Test-Text($words) { (Get-Names $text) -contains $words }
function Get-Part($kind, $name) { Get-Parts $kind | Where-Object { $_.Current.Name -eq $name } | Select-Object -First 1 }
function Invoke-Part($part) {
    $pattern = $null
    foreach ($kind in [System.Windows.Automation.InvokePattern]::Pattern, [System.Windows.Automation.SelectionItemPattern]::Pattern) {
        if ($part -and $part.TryGetCurrentPattern($kind, [ref]$pattern)) {
            if ($pattern.Invoke) { $pattern.Invoke() } else { $pattern.Select() }
            Start-Sleep -Milliseconds 400
            return
        }
    }
    throw 'no such part to press'
}
function Set-Search($words) {
    $pattern = (Get-Parts $field | Select-Object -First 1).GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $pattern.SetValue($words)
    Start-Sleep -Milliseconds 400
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
# Where the row's parts stand in the window: they have to stay under the pointer on both tabs.
function Get-Row-Places {
    $left = [System.Windows.Automation.AutomationElement]::FromHandle($script:window).Current.BoundingRectangle.X
    @('Hide Sidebar', 'Projects & Recent', 'Settings' | ForEach-Object {
        $name = $_
        Get-Parts $(if ($name -eq 'Hide Sidebar') { $button } else { $tabItem }) | Where-Object { $_.Current.Name -eq $name } |
            ForEach-Object { "$($_.Current.BoundingRectangle.X - $left)" } }) -join ','
}
function Test-Chat($name) { (Get-Names $button) -contains $name }

# A stand-in for the agent of a Claude Desktop chat: a copy of cmd.exe where Claude Code installs
# its versions. It waits until its record is written, sends its hook and lives on.
$versions = Join-Path $support 'claude\versions'
$records = Join-Path $support '.claude\sessions'
New-Item -ItemType Directory -Force $versions, $records | Out-Null
$program = Join-Path $versions '9.9.9.exe'
Copy-Item (Join-Path $env:SystemRoot 'System32\cmd.exe') $program
function Start-Chat($id, $name, $folder, $hosted) {
    $transcript = Join-Path $support "$id.jsonl"
    [IO.File]::WriteAllText($transcript, "{`"type`":`"ai-title`",`"aiTitle`":`"$name`",`"sessionId`":`"$id`"}`n", $utf8)
    $hook = Join-Path $support "$id.json"
    $body = @{ session_id = $id; transcript_path = $transcript; cwd = $folder; hook_event_name = 'UserPromptSubmit'; prompt = 'Go' }
    [IO.File]::WriteAllText($hook, ($body | ConvertTo-Json -Compress), $utf8)
    $go = Join-Path $support "$id.go"
    $script = Join-Path $support "$id.cmd"
    [IO.File]::WriteAllText($script, "@echo off`r`n:wait`r`nif not exist `"$go`" (ping -n 2 127.0.0.1 >nul & goto wait)`r`n`"$Sender`" --source claude --event UserPromptSubmit < `"$hook`"`r`nping -n 600 127.0.0.1 >nul`r`n", $utf8)
    $start = New-Object System.Diagnostics.ProcessStartInfo $program
    $start.Arguments = "/d /c `"$script`""
    $start.UseShellExecute = $false; $start.CreateNoWindow = $true
    $start.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $start.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $agent = [System.Diagnostics.Process]::Start($start)
    $started = ([DateTimeOffset]$agent.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds()
    $record = @{ pid = $agent.Id; startedAt = $started; entrypoint = 'claude-desktop'; sessionId = $id; hostSessionId = $hosted; cwd = $folder }
    [IO.File]::WriteAllText((Join-Path $records "$($agent.Id).json"), ($record | ConvertTo-Json -Compress), $utf8)
    [IO.File]::WriteAllText($go, '', $utf8)
    $agent
}

# Codex Desktop, as Windows shows it: the program of the package stands above the `codex` that holds
# the threads, which lies in a folder of its own. The hook is the lower one's child.
function Start-CodexDesktop($id, $name, $folder) {
    $app = Join-Path $support 'WindowsApps\OpenAI.Codex_9.9.9.0_x64__2p2nqsd0c76g0\app'
    $bin = Join-Path $support 'codex\bin'
    $sessions = Join-Path $support '.codex\sessions\2026\12\21'
    New-Item -ItemType Directory -Force $app, $bin, $sessions | Out-Null
    Copy-Item (Join-Path $env:SystemRoot 'System32\cmd.exe') "$app\ChatGPT.exe"
    Copy-Item (Join-Path $env:SystemRoot 'System32\cmd.exe') "$bin\codex.exe"
    $rollout = Join-Path $sessions "rollout-2026-12-21T10-00-00-$id.jsonl"
    $meta = @{ type = 'session_meta'; payload = @{ id = $id; thread_source = 'user'; source = 'vscode'; cwd = $folder } }
    [IO.File]::WriteAllText($rollout, ($meta | ConvertTo-Json -Compress) + "`n", $utf8)
    [IO.File]::WriteAllText((Join-Path $support '.codex\session_index.jsonl'), "{`"id`":`"$id`",`"thread_name`":`"$name`"}`n", $utf8)
    $hook = Join-Path $support "$id.json"
    $body = @{ session_id = $id; transcript_path = $rollout; cwd = $folder; hook_event_name = 'UserPromptSubmit'; prompt = 'Go' }
    [IO.File]::WriteAllText($hook, ($body | ConvertTo-Json -Compress), $utf8)
    $lower = Join-Path $support 'codex-host.cmd'
    [IO.File]::WriteAllText($lower, "@`"$Sender`" --source codex --event UserPromptSubmit < `"$hook`"`r`n@ping -n 600 127.0.0.1 >nul`r`n", $utf8)
    $upper = Join-Path $support 'codex-app.cmd'
    [IO.File]::WriteAllText($upper, "@`"$bin\codex.exe`" /d /c `"$lower`"`r`n", $utf8)
    $start = New-Object System.Diagnostics.ProcessStartInfo "$app\ChatGPT.exe"
    $start.Arguments = "/d /c `"$upper`""
    $start.UseShellExecute = $false; $start.CreateNoWindow = $true
    $start.EnvironmentVariables['AGENT_WATCH_SUPPORT_DIR'] = $support
    $start.EnvironmentVariables['AGENT_WATCH_HOME_DIR'] = $support
    $start.EnvironmentVariables['CODEX_HOME'] = Join-Path $support '.codex'
    [System.Diagnostics.Process]::Start($start)
}

# A window of another program. With links to watch for it is a desktop client's: the link reaches the
# copy that already runs, which takes the foreground only if the click's program gave it that right.
$windowScript = Join-Path $support 'window.ps1'
[IO.File]::WriteAllText($windowScript, @'
param([string]$Out, [string]$Opened, [string]$Scheme)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type "using System; using System.Runtime.InteropServices; public static class Fg { [DllImport(`"user32.dll`")] public static extern IntPtr GetForegroundWindow(); [DllImport(`"user32.dll`")] public static extern bool SetForegroundWindow(IntPtr h); }"
$form = New-Object System.Windows.Forms.Form
$form.StartPosition = "Manual"; $form.Bounds = New-Object System.Drawing.Rectangle 0, 0, 500, 400
$links = { if ($Scheme) { @((Get-Content $Opened) -like "*$($Scheme)://*").Count } else { 0 } }
$script:seen = & $links; $script:tries = 0
$timer = New-Object System.Windows.Forms.Timer; $timer.Interval = 100
$timer.Add_Tick({
    $now = & $links
    if ($now -gt $script:seen) { $script:seen = $now; $script:tries = 20 }
    if ($script:tries -gt 0) {
        $script:tries--
        if ([Fg]::GetForegroundWindow() -eq $form.Handle) { $script:tries = 0 } else { [Fg]::SetForegroundWindow($form.Handle) | Out-Null }
    }
})
$form.Add_Shown({ [Fg]::SetForegroundWindow($form.Handle) | Out-Null; $form.Activate(); "$([Int64]$form.Handle)" | Set-Content -Encoding ascii $Out; $timer.Start() })
[System.Windows.Forms.Application]::Run($form)
'@, $utf8)
function Start-Window($name, $scheme) {
    $out = Join-Path $support "$name.txt"
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $windowScript, '-Out', $out)
    if ($scheme) { $arguments += '-Opened', $openedFile, '-Scheme', $scheme }
    $script:agents += Start-Process powershell -ArgumentList $arguments -WindowStyle Hidden -PassThru
    if (-not (Wait-Until 10 { (Test-Path $out) -and (Get-Item $out).Length -gt 0 })) { return [IntPtr]::Zero }
    [IntPtr][Int64](Get-Content $out)
}
function Get-Row($name) {
    [System.Windows.Automation.AutomationElement]::FromHandle([ProjectsCheck]::Titled($process.Id, 'Agent Watch widget')).FindAll($tree, $every) |
        Where-Object { $_.Current.ControlType -eq $item -and $_.Current.Name -like "*$name*" } | Select-Object -First 1
}
function Get-Opened($link) { @((Get-Content $openedFile) | Where-Object { $_.Contains($link) }).Count }
# A mouse click on a chat's row while another program's window lies over the client's.
function Test-RowClick($client, $scheme, $name, $link) {
    $reader = Start-Window $scheme $scheme
    $cover = Start-Window "over-$scheme"
    Test-That "another window lies over $client's" (
        $reader -ne [IntPtr]::Zero -and $cover -ne [IntPtr]::Zero -and (Wait-Until 5 { [ProjectsCheck]::GetForegroundWindow() -eq $cover }))
    $before = Get-Opened $link
    $box = (Get-Row $name).Current.BoundingRectangle
    [ProjectsCheck]::Click([int]($box.X + $box.Width / 3), [int]($box.Y + $box.Height / 2))
    Test-That "a mouse click on the row opens the chat in $client" (Wait-Until 10 { (Get-Opened $link) -eq $before + 1 })
    Test-That "and the running $client can come to the foreground" (Wait-Until 5 { [ProjectsCheck]::GetForegroundWindow() -eq $reader })
    $agents[-1], $agents[-2] | ForEach-Object { Stop-Process -Id $_.Id -Force }
}

$agents = @()
$process = Start-App 'agentwatch-dev://projects/'
try {
    $title = 'Agent Watch'
    Test-That 'a copy started with agentwatch-dev://projects/ opens the window on this tab' (
        Wait-Until 10 { (Get-Tab ([ProjectsCheck]::Titled($process.Id, $title))) -eq 'Projects & Recent' })
    $window = [ProjectsCheck]::Titled($process.Id, $title)
    if ($window -eq [IntPtr]::Zero) { exit 1 }
    # WM_GETICON, the small one and the large one: Windows answers with nothing for its stand-in.
    Test-That 'its title bar and its taskbar button have an icon of the app''s own' (
        @(0, 1 | Where-Object { [ProjectsCheck]::SendMessageW($window, 0x7F, [IntPtr]$_, [IntPtr]::Zero) -ne [IntPtr]::Zero }).Count -eq 2)
    Test-That 'with no chats it says so, in Recent, with no project beside it' (
        (Wait-Until 5 { Test-Text 'No matching chats' }) -and ((Get-Names $item) -join ',') -eq 'Recent,Usage profiles,All,Working,Waiting for you,No recent activity')

    $agents += Start-Chat 'aaaaaaaa-0001-4001-8001-aaaaaaaaaaaa' 'Prune the pear trees' $repositories.orchard 'local_orchard'
    $agents += Start-Chat 'aaaaaaaa-0002-4002-8002-aaaaaaaaaaaa' 'Repaint the lighthouse' $repositories.harbour 'local_harbour'
    Test-That 'both desktop chats are listed' (Wait-Until 20 { (Test-Chat 'Prune the pear trees') -and (Test-Chat 'Repaint the lighthouse') })
    Test-That 'both projects stand in the sidebar, by path' (
        Wait-Until 10 { ((Get-Names $item)[0..3] -join ',') -eq 'Recent,Usage profiles,harbour,orchard' })
    "sidebar: $((Get-Names $item) -join ' | ')"
    $detail = @((Get-Names $text) -like '*orchard*' -like 'Claude*')[0]
    "the chat's line: $detail"
    [ProjectsCheck]::Shot($window, (Join-Path $Pictures 'projects.png'))
    Test-That 'a chat says its agent, its state and its working copy' ($detail -like "Claude${dot}*orchard")

    Invoke-Part (Get-Part $item 'harbour')
    Test-That 'a project lists its own chats alone' ((Test-Chat 'Repaint the lighthouse') -and -not (Test-Chat 'Prune the pear trees'))
    Invoke-Part (Get-Part $item 'Recent')
    Set-Search 'pear'
    Test-That 'a search leaves the chat it names' ((Test-Chat 'Prune the pear trees') -and -not (Test-Chat 'Repaint the lighthouse'))
    Set-Search 'no such words'
    Test-That 'a search that finds nothing says so' (Test-Text 'No matching chats')
    Set-Search ''
    Test-That 'an empty search brings them back' ((Test-Chat 'Prune the pear trees') -and (Test-Chat 'Repaint the lighthouse'))

    Invoke-Part (Get-Part $button 'Prune the pear trees')
    Test-That 'a click opens the chat by its link' (
        Wait-Until 10 { (Test-Path $openedFile) -and (Get-Content -Raw $openedFile) -match 'claude://code/continue\?session=local_orchard' })
    "opened: $(if (Test-Path $openedFile) { (Get-Content $openedFile) -join ' | ' })"
    Remove-Item (Join-Path $records "$($agents[1].Id).json")
    Invoke-Part (Get-Part $button 'Repaint the lighthouse')
    Test-That 'a chat that is gone leaves the list and says so, and opens nothing' (
        (Wait-Until 10 { Test-Text 'This chat is no longer available in its desktop app.' }) -and
        -not (Test-Chat 'Repaint the lighthouse') -and (Get-Content -Raw $openedFile) -notmatch 'local_harbour')

    # Codex Desktop: a thread names no process of its own, so it is opened by its transcript's name
    # and lives as long as the app does.
    $thread = 'dddddddd-0005-4005-8005-dddddddddddd'
    $desktop = Start-CodexDesktop $thread 'Graft the quince' $repositories.orchard
    $agents += $desktop
    Test-That 'a thread of Codex Desktop is listed' (Wait-Until 10 { Test-Chat 'Graft the quince' })
    $detail = @((Get-Names $text) -like 'Codex*orchard*')[0]
    "the thread's line: $detail"
    Test-That 'with its agent and the working copy its transcript names' ($detail -like "Codex${dot}*orchard")
    Invoke-Part (Get-Part $button 'Graft the quince')
    Test-That 'a click opens the thread by its link' (
        Wait-Until 10 { (Get-Content -Raw $openedFile) -match "codex://threads/$thread" })
    Invoke-Part (Get-Row 'Graft the quince')
    Test-That 'a click on its row in the widget opens it too' (
        Wait-Until 10 { @((Get-Content $openedFile) -like "*codex://threads/$thread*").Count -eq 2 })
    Test-RowClick 'Codex Desktop' 'codex' 'Graft the quince' "codex://threads/$thread"
    Test-RowClick 'Claude Desktop' 'claude' 'Prune the pear trees' 'claude://code/continue?session=local_orchard'
    # The app alone, as when a person quits it: what it started may outlive it.
    Stop-Process -Id $desktop.Id -Force
    Test-That 'the app quit, and its thread is over' (Wait-Until 10 { -not (Test-Chat 'Graft the quince') })
    Test-That 'while the chats of others stay' (Test-Chat 'Prune the pear trees')

    # A session of no console that waits for a person: it is in the waiting chats' list, a click
    # reaches nothing, and the line says so until the chat is answered.
    $waiter = 'bbbbbbbb-0003-4003-8003-bbbbbbbbbbbb'
    function Send-Hook($event, $body) {
        $file = Join-Path $support 'hook.json'
        [IO.File]::WriteAllText($file, ($body | ConvertTo-Json -Compress -Depth 5), $utf8)
        cmd /d /c "set AGENT_WATCH_SUPPORT_DIR=$support&& set AGENT_WATCH_HOME_DIR=$support&& `"$Sender`" --source claude --event $event < `"$file`""
    }
    Send-Hook 'PermissionRequest' @{ session_id = $waiter; cwd = 'C:\work\beacon'; hook_event_name = 'PermissionRequest'; tool_name = 'Bash'; tool_input = @{ command = 'npm test' } }
    Invoke-Part (Get-Part $item 'Waiting for you')
    Test-That 'the waiting filter lists the waiting session alone, a terminal''s too' (
        Wait-Until 5 { (Test-Chat 'beacon') -and -not (Test-Chat 'Prune the pear trees') })
    Invoke-Part (Get-Part $button 'beacon')
    $unavailable = @((Get-Names $text) -like '*Open it in its app or try again.')[0]
    "the waiting line after the click: $unavailable"
    Test-That 'a waiting chat that could not be opened says so' ([bool]$unavailable)
    [ProjectsCheck]::Shot($window, (Join-Path $Pictures 'projects-waiting.png'))
    Send-Hook 'UserPromptSubmit' @{ session_id = $waiter; cwd = 'C:\work\beacon'; hook_event_name = 'UserPromptSubmit'; prompt = 'Go on' }
    Test-That 'once it is answered nobody waits' (Wait-Until 5 { Test-Text 'All caught up. No chats are waiting for a reply.' })

    # The usage page: a Codex session of the default folder whose transcript holds a quota.
    $thread = 'cccccccc-0004-4004-8004-cccccccccccc'
    $sessions = Join-Path $support '.codex\sessions\2026\12\22'
    New-Item -ItemType Directory -Force $sessions | Out-Null
    $stamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
    $reset = [DateTimeOffset]::UtcNow.AddHours(3).ToUnixTimeSeconds()
    $rollout = Join-Path $sessions "rollout-2026-12-22T10-00-00-$thread.jsonl"
    [IO.File]::WriteAllText($rollout, "{`"type`":`"session_meta`",`"payload`":{`"id`":`"$thread`",`"thread_source`":`"user`",`"source`":`"cli`"}}`n{`"timestamp`":`"$stamp`",`"type`":`"event_msg`",`"payload`":{`"type`":`"token_count`",`"info`":{`"total_token_usage`":{`"total_tokens`":1234567}},`"rate_limits`":{`"limit_id`":`"codex`",`"primary`":{`"used_percent`":42.5,`"window_minutes`":300,`"resets_at`":$reset}}}}`n", $utf8)
    $file = Join-Path $support 'hook.json'
    [IO.File]::WriteAllText($file, (@{ session_id = $thread; transcript_path = $rollout; cwd = 'C:\work\codex'; hook_event_name = 'UserPromptSubmit'; prompt = 'Go' } | ConvertTo-Json -Compress), $utf8)
    cmd /d /c "set AGENT_WATCH_SUPPORT_DIR=$support&& set AGENT_WATCH_HOME_DIR=$support&& set CODEX_HOME=$support\.codex&& `"$Sender`" --source codex --event UserPromptSubmit < `"$file`""
    Invoke-Part (Get-Part $item 'Usage profiles')
    Test-That 'the usage page names both agents'' folders' (
        Wait-Until 5 { (Test-Text 'Usage by profile') -and (Test-Text "$support\.claude") -and (Test-Text "$support\.codex") })
    Test-That 'Claude''s folder says no quota is recorded' (Test-Text 'No quota recorded for the default profile.')
    Test-That 'Codex''s folder says what is left and the chat''s tokens' (
        Wait-Until 8 { ((Get-Names $text) -join "`n") -match '5 hours .* 57\.5% remaining at reading' -and ((Get-Names $text) -join "`n") -match 'at this reading: 1,234,567' })
    "usage page: $((Get-Names $text) -join ' | ')"
    [ProjectsCheck]::Shot($window, (Join-Path $Pictures 'projects-usage.png'))

    # A second copy started with a link hands its page to this one and leaves.
    $second = Start-App 'agentwatch-dev://settings/'
    Test-That 'a second copy with a link leaves by itself' ($second.WaitForExit(10000))
    Test-That 'and the running copy opens the tab the link names, in the foreground' (Wait-Until 10 {
        (Get-Tab $window) -eq 'Settings' -and [ProjectsCheck]::GetForegroundWindow() -eq $window
    })

    # The tabs: each keeps its own page, and the row above them does not move.
    $places = Get-Row-Places
    Test-That 'the other tab leaves nothing of itself behind' (
        (Get-Part $item 'Tooling') -and -not (Get-Part $item 'Recent') -and (Get-Part $button 'Back') -and (Test-Text 'General'))
    Invoke-Part (Get-Part $item 'Diagnostics')
    Invoke-Part (Get-Part $tabItem 'Projects & Recent')
    Test-That 'the tab comes back on the page it was left on' (
        (Get-Tab $window) -eq 'Projects & Recent' -and (Test-Text 'Usage by profile') -and -not (Get-Part $button 'Back'))
    Test-That "the row's buttons stand where they stood: $places" ($places.Split(',').Count -eq 3 -and (Get-Row-Places) -eq $places)
    Invoke-Part (Get-Part $item 'Recent')
    # The filter was left on the waiting chats.
    Invoke-Part (Get-Part $item 'All')
    Set-Search 'pear'
    Invoke-Part (Get-Part $button 'Hide Sidebar')
    $hidden = -not (Get-Part $item 'Recent')
    Invoke-Part (Get-Part $tabItem 'Settings')
    Test-That 'a sidebar hidden on one tab is hidden on the other, and the settings kept their page' (
        $hidden -and -not (Get-Part $item 'Tooling') -and (Test-Text 'Diagnostics'))
    [ProjectsCheck]::Shot($window, (Join-Path $Pictures 'window-sidebar-hidden.png'))
    Invoke-Part (Get-Part $button 'Show Sidebar')
    Invoke-Part (Get-Part $tabItem 'Settings')
    Test-That 'a press on the open tab changes nothing' ((Get-Tab $window) -eq 'Settings' -and (Get-Part $item 'Tooling') -and (Test-Text 'Diagnostics'))
    Invoke-Part (Get-Part $tabItem 'Projects & Recent')
    Test-That 'the chats are there at once, with the search as it was' (
        (Test-Chat 'Prune the pear trees') -and
        (Get-Parts $field | Select-Object -First 1).GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -eq 'pear')

    $second = Start-App 'agentwatch-dev://waiting/'
    Test-That 'a link to the waiting chats opens this tab with their list' (
        $second.WaitForExit(10000) -and (Wait-Until 10 { (Get-Tab $window) -eq 'Projects & Recent' -and [ProjectsCheck]::GetForegroundWindow() -eq $window }) -and
        (Wait-Until 5 { Test-Text 'All caught up. No chats are waiting for a reply.' }))

    # Closed, the window is put away; the app stays.
    [ProjectsCheck]::PostMessageW($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Test-That 'the close button puts the window away and the app stays' (
        (Wait-Until 5 { [ProjectsCheck]::Titled($process.Id, $title) -eq [IntPtr]::Zero }) -and -not $process.HasExited)
    Test-That 'a left click on the icon opens the window again, on every recent chat' (
        [ProjectsCheck]::ClickIcon($process.Id) -and
        (Wait-Until 5 { [ProjectsCheck]::Titled($process.Id, $title) -ne [IntPtr]::Zero }) -and
        (Wait-Until 5 { Test-Chat 'Prune the pear trees' }))
} finally {
    # With what they started: a `ping` left running holds this script's output open, and the
    # script that waits for it would wait ten minutes. The stand-in `codex` outlives its app.
    Get-Process codex -ErrorAction SilentlyContinue | ForEach-Object { taskkill /T /F /PID $_.Id | Out-Null }
    foreach ($started in @($process) + $agents) {
        if ($started -and -not $started.HasExited) { taskkill /T /F /PID $started.Id | Out-Null }
    }
}
"$failed failed"
exit $failed