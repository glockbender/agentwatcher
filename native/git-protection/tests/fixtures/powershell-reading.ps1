# Writes powershell-reading.json again from what Windows PowerShell's own parser makes of each
# input in it. Run it with Windows PowerShell 5.1 from this folder:
#   powershell -NoProfile -ExecutionPolicy Bypass -File powershell-reading.ps1
# To add a case, add a row holding only its input, ["git push"], and run it.
# A row is [input, whether PowerShell reports a parse error, commands]; a command is
# [invocation operator, elements]; an element is ["text", value], ["parameter", as written]
# or ["dynamic"]. Commands are listed in the order they start in the input.
$ErrorActionPreference = 'Stop'
$path = Join-Path $PSScriptRoot 'powershell-reading.json'
$rows = [System.IO.File]::ReadAllText($path, [System.Text.Encoding]::UTF8) | ConvertFrom-Json

function Quote([string]$text) {
    $builder = New-Object System.Text.StringBuilder
    [void]$builder.Append('"')
    foreach ($c in $text.ToCharArray()) {
        $code = [int]$c
        if ($c -eq '"') { [void]$builder.Append('\"') }
        elseif ($c -eq '\') { [void]$builder.Append('\\') }
        elseif ($code -lt 0x20 -or ($code -ge 0x7f -and $code -le 0xa0) -or $code -eq 0x2028 -or $code -eq 0x2029) {
            [void]$builder.Append(('\u{0:x4}' -f $code))
        }
        else { [void]$builder.Append($c) }
    }
    [void]$builder.Append('"')
    $builder.ToString()
}

function Element($e) {
    if ($e -is [System.Management.Automation.Language.StringConstantExpressionAst]) {
        return '["text", ' + (Quote $e.Value) + ']'
    }
    if ($e -is [System.Management.Automation.Language.ExpandableStringExpressionAst] -and $e.NestedExpressions.Count -eq 0) {
        return '["text", ' + (Quote $e.Value) + ']'
    }
    if ($e -is [System.Management.Automation.Language.CommandParameterAst]) {
        return '["parameter", ' + (Quote $e.Extent.Text) + ']'
    }
    return '["dynamic"]'
}

$lines = New-Object System.Collections.Generic.List[string]
foreach ($row in $rows) {
    $text = [string]@($row)[0]
    $tokens = $null
    $errors = $null
    $parsed = [System.Management.Automation.Language.Parser]::ParseInput($text, [ref]$tokens, [ref]$errors)
    $found = @($parsed.FindAll({ param($a) $a -is [System.Management.Automation.Language.CommandAst] }, $true))
    $commands = @($found | Sort-Object { $_.Extent.StartOffset } | ForEach-Object {
        $elements = @($_.CommandElements | ForEach-Object { Element $_ })
        '["' + $_.InvocationOperator + '", [' + ($elements -join ', ') + ']]'
    })
    $hasErrors = if (@($errors).Count -gt 0) { 'true' } else { 'false' }
    $lines.Add('  [' + (Quote $text) + ', ' + $hasErrors + ', [' + ($commands -join ', ') + ']]')
}
$json = "[`n" + ($lines -join ",`n") + "`n]`n"
[System.IO.File]::WriteAllText($path, $json, (New-Object System.Text.UTF8Encoding($false)))
