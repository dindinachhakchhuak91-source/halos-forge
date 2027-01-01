# Installs setup.exe for real, tries it, and uninstalls it: once as built and once signed with
# a throwaway certificate, because a signature moves the end of the file.
#
#     powershell -File installer/check.ps1 <setup.exe>
#
# For GitHub's build machine. On your own computer it would replace your shortcuts and the
# program that opens .hls files, so it refuses to run there.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Only for GitHub Actions: it changes shortcuts and file types.' }

function Assert($ok, $what) { if (-not $ok) { throw "FAILED: $what" }; Write-Host "ok: $what" }

function Test-Setup($exe, $dir) {
    $p = Start-Process $exe -ArgumentList '/S', "/D=$dir" -Wait -PassThru
    Assert ($p.ExitCode -eq 0) "$(Split-Path $exe -Leaf) installs"
    foreach ($f in 'halos.exe', 'halos-mcp.exe', 'ffmpeg.exe', 'ffprobe.exe', 'FFmpeg license.txt', 'Third-party licenses.txt', 'uninstall.exe') {
        Assert (Test-Path "$dir\$f") "$f is there"
    }
    $link = "$([Environment]::GetFolderPath('Programs'))\Halos Forge.lnk"
    Assert (Test-Path $link) 'Start menu shortcut'
    & "$dir\ffmpeg.exe" -hide_banner -version | Out-Null
    Assert ($LASTEXITCODE -eq 0) 'ffmpeg runs'
    # The AI connector answers and lists its tools.
    $ask = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"check","version":"1"}}}',
           '{"jsonrpc":"2.0","method":"notifications/initialized"}',
           '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
    $said = $ask | & "$dir\halos-mcp.exe"
    $tools = ($said | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object id -eq 2).result.tools.Count
    Assert ($tools -gt 100) "halos-mcp lists its tools ($tools)"
    $p = Start-Process "$dir\uninstall.exe" -ArgumentList '/S' -Wait -PassThru
    Assert ($p.ExitCode -eq 0) 'uninstalls'
    # The uninstaller removes itself and the folder a moment later.
    for ($i = 0; $i -lt 30 -and (Test-Path $dir); $i++) { Start-Sleep 1 }
    Assert (-not (Test-Path $dir)) 'nothing is left in the folder'
    Assert (-not (Test-Path $link)) 'the shortcut is gone'
}

$tmp = Join-Path $env:RUNNER_TEMP 'halos-check'
New-Item -ItemType Directory -Force $tmp | Out-Null
Test-Setup (Resolve-Path $Setup).Path "$tmp\plain"

$signed = "$tmp\signed.exe"
Copy-Item $Setup $signed
$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=Halos check' -CertStoreLocation Cert:\CurrentUser\My
try {
    $s = Set-AuthenticodeSignature $signed -Certificate $cert -HashAlgorithm SHA256
    # Nobody trusts this certificate, but the signature itself has to be there and fit the file.
    Assert ($s.SignerCertificate.Thumbprint -eq $cert.Thumbprint -and $s.Status -ne 'HashMismatch') 'test signature is on'
} finally { Remove-Item "Cert:\CurrentUser\My\$($cert.Thumbprint)" }
Test-Setup $signed "$tmp\signed"
