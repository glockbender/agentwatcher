# Builds the Windows release of Agent Watch and packs it with Velopack (ADR-0046): the installer,
# the package the app updates from, and the feed signed with the owner's key (ADR-0057).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File native\windows-shell\release.ps1 `
#       -Version 0.8.0 -KeyFile <the owner's private key file>
#
# It leaves dist\windows\<version>\ with the files a release carries:
#   AgentWatch-<version>-windows-x64-Setup.exe   the installer
#   AgentWatch-<version>-full.nupkg              the package Velopack updates from
#   releases.win.json, releases.win.json.sig     the feed and its signature
# and Velopack's other files beside them, which a release does not carry.
#
# A test build for Windows Sandbox names its own feed and key: -Feed is an address or a folder,
# -FeedKey the public key its feed is signed with. The release is built with neither, and then
# the key built into the app (feed-key.pub, read by src/update.rs) must not be empty and must be
# the public half of -KeyFile.
#
# Needs: Rust 1.98.1 through rustup, Visual Studio's C++ build tools, and vpk on the .NET 8 SDK
# (dotnet tool install -g vpk --version 1.2.161). Prints nothing of the private key.

param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$KeyFile,
    [string]$Output,
    [string]$Feed,
    [string]$FeedKey,
    # The changes the feed carries; a test build gives a file with its own made-up versions.
    [string]$Notes
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
if (-not $Output) { $Output = Join-Path $repo "dist\windows\$Version" }
if (-not $Notes) { $Notes = Join-Path $repo 'CHANGELOG.md' }
if (-not ($Version -match '^\d+\.\d+\.\d+$')) { throw "a version is three numbers: $Version" }
if (-not (Test-Path $KeyFile)) { throw "no key file at $KeyFile" }
if (($Feed -and -not $FeedKey) -or ($FeedKey -and -not $Feed)) { throw '-Feed and -FeedKey go together' }
if (-not $Feed) {
    $builtKey = (Get-Content -Raw (Join-Path $repo 'native\windows-shell\feed-key.pub') -ErrorAction SilentlyContinue)
    if (-not $builtKey -or -not $builtKey.Trim()) { throw 'native\windows-shell\feed-key.pub holds no key: write the public key there' }
}
if (Test-Path $Output) { throw "$Output exists: a release is packed into a folder of its own" }

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$studio = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $studio) { throw "Visual Studio's C++ build tools are not installed" }
$vcvars = Join-Path $studio 'VC\Auxiliary\Build\vcvars64.bat'
$vpk = Join-Path $env:USERPROFILE '.dotnet\tools\vpk.exe'
if (-not (Test-Path $vpk)) { $vpk = 'vpk' }

# The C runtime is linked into each program: a clean Windows 11 has no vcruntime140.dll, and
# the installer brings no redistributable.
$env:RUSTFLAGS = '-C target-feature=+crt-static'

# One package at a time, through Visual Studio's environment. Git Bash's `link` must not stand
# first on PATH, which a plain cmd started from here guarantees.
#
# The target folder is named, not left to Cargo: with CARGO_TARGET_DIR set in this shell the
# build would land elsewhere, and the copies below would take whatever older build lies in the
# package's own folder - for agent-watch-git, one without AGENT_WATCH_BUNDLE.
function Invoke-Cargo($package, $arguments) {
    $manifest = Join-Path $repo "native\$package\Cargo.toml"
    $target = Join-Path $repo "native\$package\target"
    cmd /d /c "call `"$vcvars`" >nul && rustup run 1.98.1 cargo build --release --locked --manifest-path `"$manifest`" --target-dir `"$target`" $arguments"
    if ($LASTEXITCODE -ne 0) { throw "cargo build of $package failed" }
}

# A test build names its feed and key; the release clears both, so a value left in this shell
# cannot reach it. Cargo rebuilds the shell when either changes.
if ($Feed) { $env:AGENT_WATCH_UPDATE_FEED = $Feed; $env:AGENT_WATCH_FEED_KEY = $FeedKey }
else { Remove-Item Env:AGENT_WATCH_UPDATE_FEED, Env:AGENT_WATCH_FEED_KEY -ErrorAction SilentlyContinue }
try {
    Invoke-Cargo 'windows-shell' ''
} finally {
    Remove-Item Env:AGENT_WATCH_UPDATE_FEED, Env:AGENT_WATCH_FEED_KEY -ErrorAction SilentlyContinue
}
# The two programs the hooks run learn the app's folder from the build, as `devtool` builds them
# for macOS: without it the executor on Windows finds no rules file and checks by the original
# settings, whatever Git Protection's page wrote.
$env:AGENT_WATCH_BUNDLE = 'AgentWatch/release'
try {
    Invoke-Cargo 'sender' '--bin agent-watch-send'
    Invoke-Cargo 'git-protection' '--bin agent-watch-git'
} finally {
    Remove-Item Env:AGENT_WATCH_BUNDLE -ErrorAction SilentlyContinue
}
Invoke-Cargo 'windows-app' '--bin agent-watch-feed-key'
$feedKeyTool = Join-Path $repo 'native\windows-app\target\release\agent-watch-feed-key.exe'
# A feed signed with a key whose public half is not the one built in would refuse every update.
if (-not $Feed) {
    $public = (& $feedKeyTool public $KeyFile | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or $public -ne $builtKey.Trim()) { throw 'feed-key.pub is not the public half of -KeyFile' }
}

# What Velopack installs: the app under the name its shortcut and stub carry, and the two
# programs the agents' hooks name, beside it in `current\` (ADR-0056).
$stage = Join-Path ([System.IO.Path]::GetTempPath()) "agentwatch-stage-$Version-$PID"
New-Item -ItemType Directory -Force $stage | Out-Null
try {
    Copy-Item (Join-Path $repo 'native\windows-shell\target\release\agent-watch-windows-shell.exe') (Join-Path $stage 'AgentWatch.exe')
    Copy-Item (Join-Path $repo 'native\sender\target\release\agent-watch-send.exe') $stage
    Copy-Item (Join-Path $repo 'native\git-protection\target\release\agent-watch-git.exe') $stage

    # The whole CHANGELOG.md travels in the feed; the app shows the part the person has not seen.
    & $vpk pack --packId AgentWatch --packVersion $Version --packDir $stage --mainExe AgentWatch.exe `
        --packTitle 'Agent Watch' --channel win --delta None --shortcuts StartMenuRoot `
        --icon (Join-Path $PSScriptRoot 'app.ico') `
        --releaseNotes $Notes --outputDir $Output
    if ($LASTEXITCODE -ne 0) { throw 'vpk pack failed' }
} finally {
    Remove-Item -Recurse -Force $stage
}

$feedFile = Join-Path $Output 'releases.win.json'
& $feedKeyTool sign $KeyFile $feedFile
if ($LASTEXITCODE -ne 0) { throw 'signing the feed failed' }

$setup = Join-Path $Output 'AgentWatch-win-Setup.exe'
$named = "AgentWatch-$Version-windows-x64-Setup.exe"
Rename-Item $setup $named

"The release's Windows files, in $Output"
foreach ($name in $named, "AgentWatch-$Version-full.nupkg", 'releases.win.json', 'releases.win.json.sig') {
    $file = Join-Path $Output $name
    if (-not (Test-Path $file)) { throw "vpk left no $name" }
    '  {0}  {1:N0} bytes' -f $name, (Get-Item $file).Length
}
