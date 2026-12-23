# Whether a program Cargo built here is older than what it was built from. Loaded by the checks that
# start one: `cargo clippy` and `cargo test` do not rebuild the executable, and a check of an older
# build would pass for code it never ran.

# The first source newer than the program, or nothing. The sources are the ones Cargo itself names
# in the `.d` file beside the program: a folder also holds files of other systems, and an edit there
# leaves the program as it was for good.
function Get-NewerSource([string]$program) {
    $list = [IO.Path]::ChangeExtension($program, '.d')
    if (-not (Test-Path $list)) { return "$(Split-Path $list -Leaf) is missing" }
    $built = (Get-Item $program).LastWriteTimeUtc
    $line = [IO.File]::ReadAllLines($list)[0]
    # `program: source source`, with a space inside a path written `\ `.
    foreach ($source in $line.Substring($line.IndexOf(': ') + 2) -split '(?<!\\) ') {
        $path = $source.Replace('\ ', ' ')
        if (-not (Test-Path -LiteralPath $path)) { return "$path is gone" }
        if ((Get-Item -LiteralPath $path).LastWriteTimeUtc -gt $built) { return Split-Path $path -Leaf }
    }
}
