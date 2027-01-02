# The compiled libraries GitHub keeps between test runs (.github/workflows/build.yml).
#
#   libs.ps1 name   their name: the same until a library, a setting or the Rust version changes
#   libs.ps1 trim   leaves only the libraries in target: our own code is compiled every time
param([Parameter(Mandatory)][ValidateSet('name', 'trim')][string]$Do)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot

if ($Do -eq 'name') {
    # Without our own version number, which every release raises.
    $text = (Get-Content "$root/Cargo.lock" -Raw) -replace '(name = "halos-[a-z]+"\r?\nversion = )"[^"]+"', '$1""'
    $text += (Get-Content "$root/Cargo.toml" -Raw) -replace '(?m)^version = "[^"]+"', ''
    foreach ($f in Get-ChildItem "$root/crates/*/Cargo.toml" | Sort-Object FullName) { $text += Get-Content $f -Raw }
    $sha = [Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes(($text -replace "`r", '')))
    $key = "libs-$env:RUST-" + (-join ($sha[0..7] | ForEach-Object { $_.ToString('x2') }))
    $key
    if ($env:GITHUB_OUTPUT) { "key=$key" >> $env:GITHUB_OUTPUT }
}
else {
    # Only on GitHub's machine: on yours it would throw away your build.
    if (-not $env:GITHUB_ACTIONS) { throw 'This is for GitHub only.' }
    $debug = "$root/target/debug"
    Get-ChildItem $debug -File | Remove-Item -Force
    foreach ($d in 'incremental', 'examples') { if (Test-Path "$debug/$d") { Remove-Item "$debug/$d" -Recurse -Force } }
    foreach ($d in 'deps', 'build', '.fingerprint') {
        Get-ChildItem "$debug/$d" -Force | Where-Object Name -Match '^(lib)?halos([-_.]|$)' | Remove-Item -Recurse -Force
    }
    '{0:N0} MB to keep' -f ((Get-ChildItem "$root/target" -Recurse -File -Force | Measure-Object Length -Sum).Sum / 1MB)
}
