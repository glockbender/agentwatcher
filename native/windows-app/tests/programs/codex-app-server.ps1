# A stand-in for Codex's app-server, for tests/codex_trust.rs and settings-check.ps1: it lists the
# hooks of the folder's hooks.json, keeps the trust it is told to write in the file trusted, and
# notes every method it was asked in the file asked. The hash of a hook is its command's length
# after h, so a changed command has another one. The file mode picks how it misbehaves.
# PowerShell's own modules only: the first cmdlet otherwise makes it read every installed module,
# and a machine of GitHub's holds enough of them to outlast the time limit.
$env:PSModulePath = "$PSHOME\Modules"
$here = $env:CODEX_HOME
# Codex speaks UTF-8 whatever the console's code page is, and a hook's command holds the account's
# folder, which may be named in any letters.
$utf8 = New-Object Text.UTF8Encoding $false
$in = New-Object IO.StreamReader([Console]::OpenStandardInput(), $utf8)
$out = New-Object IO.StreamWriter([Console]::OpenStandardOutput(), $utf8)
$out.AutoFlush = $true
$mode = if (Test-Path "$here\mode") { (Get-Content -Raw "$here\mode").Trim() } else { '' }
function Reply($id, $result) {
    $out.WriteLine((@{ id = $id; result = $result } | ConvertTo-Json -Depth 12 -Compress))
}
while ($null -ne ($line = $in.ReadLine())) {
    $message = $line | ConvertFrom-Json
    [IO.File]::AppendAllText("$here\asked", "$($message.method)`n")
    if ($mode -eq 'silent') { continue }
    $out.WriteLine('{"method":"notice","params":{}}')
    if ($message.method -eq 'initialize') { Reply $message.id @{} }
    if ($message.method -eq 'hooks/list') {
        $trusted = if (Test-Path "$here\trusted") { @(Get-Content "$here\trusted") } else { @() }
        $hooks = @()
        $file = Get-Content -Raw -Encoding UTF8 "$here\hooks.json" | ConvertFrom-Json
        foreach ($event in $file.hooks.PSObject.Properties) {
            $group = 0
            foreach ($entry in $event.Value) {
                $key = "$here\hooks.json:$($event.Name):${group}:0"; $group++
                $command = $entry.hooks[0].command
                $hash = "h$($command.Length)"
                $status = if ($trusted -contains "$key=$hash") { 'trusted' } else { 'untrusted' }
                $name = $event.Name.Substring(0, 1).ToLower() + $event.Name.Substring(1)
                $hooks += @{ key = $key; currentHash = $hash; command = $command; eventName = $name
                    source = 'user'; sourcePath = "$here\hooks.json"; trustStatus = $status; enabled = $true }
            }
        }
        Reply $message.id @{ data = @(@{ cwd = $here; hooks = $hooks; errors = @() }) }
    }
    if ($message.method -eq 'config/batchWrite') {
        if ($mode -eq 'refusing') {
            $out.WriteLine("{`"id`":$($message.id),`"error`":{`"code`":-1,`"message`":`"read-only configuration`"}}")
            continue
        }
        if ($mode -ne 'forgetful') {
            foreach ($hook in $message.params.edits[0].value.PSObject.Properties) {
                [IO.File]::AppendAllText("$here\trusted", "$($hook.Name)=$($hook.Value.trusted_hash)`n")
            }
        }
        Reply $message.id @{ status = 'ok' }
    }
}
