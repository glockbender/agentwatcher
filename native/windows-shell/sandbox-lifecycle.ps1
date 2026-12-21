# The life of one Windows Sandbox run, shared by sandbox-check.ps1 and update-sandbox.ps1, which
# dot-source it: start a sandbox from a .wsb file, wait for the marker its logon command writes,
# and end it again. Only the processes this run started are touched, so another program's sandbox
# is left alone; Windows runs one sandbox at a time, so the scripts refuse to start beside one.
#
# WindowsSandbox.exe is the launcher: it starts the sandbox's window, WindowsSandboxClient.exe, and
# starts the window again when it dies. Ended after its window, it leaves a new window on the
# screen alone, saying the sandbox closed and waiting for OK; so the launcher is ended first, and
# whatever it started in between after it. Measured on Windows 10.0.22621.

$script:SandboxExe = Join-Path $env:windir 'System32\WindowsSandbox.exe'

# Whether a sandbox, this run's or another program's, is running now.
function Test-AnySandbox {
    [bool](Get-Process WindowsSandbox, WindowsSandboxClient -ErrorAction SilentlyContinue)
}

# Starts the sandbox `$Wsb` describes and keeps its launcher's id for the functions below.
function Start-OwnSandbox([string]$Wsb) {
    $script:SandboxLauncher = (Start-Process $script:SandboxExe -ArgumentList "`"$Wsb`"" -PassThru).Id
}

# The processes of this run's sandbox: its launcher and what the launcher started.
function Get-OwnSandbox {
    $launcher = $script:SandboxLauncher
    if (-not $launcher) { return }
    Get-CimInstance Win32_Process -Filter "Name='WindowsSandbox.exe' OR Name='WindowsSandboxClient.exe'" |
        Where-Object { $_.ProcessId -eq $launcher -or $_.ParentProcessId -eq $launcher } |
        ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue }
}

# Waits for `$Done` to appear, at most `$Minutes`; a sandbox closed before then, from inside or
# by a hand, is not waited for. Says whether the marker came.
function Wait-SandboxDone([string]$Done, [int]$Minutes) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $gone = 0
    while (-not (Test-Path $Done) -and $clock.Elapsed.TotalMinutes -lt $Minutes -and $gone -lt 3) {
        Start-Sleep -Seconds 5
        if (Get-OwnSandbox) { $gone = 0 } else { $gone += 1 }
    }
    if (Test-Path $Done) { return $true }
    if ($gone -ge 3) { 'the sandbox closed before the checks were done' | Write-Host }
    else { "no result after $Minutes minutes" | Write-Host }
    $false
}

# Ends this run's sandbox from here, which closes it without the message a shutdown inside it
# leaves: the launcher first, then whatever it started.
function Stop-OwnSandbox {
    $launcher = $script:SandboxLauncher
    if (-not $launcher) { return }
    Get-Process -Id $launcher -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ((Get-OwnSandbox) -and $clock.Elapsed.TotalSeconds -lt 30) {
        Get-OwnSandbox | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 1
    }
    if (Get-OwnSandbox) { 'a process of the sandbox is still running' | Write-Host }
}
