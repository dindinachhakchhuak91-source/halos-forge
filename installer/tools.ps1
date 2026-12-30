# Gets what the build needs on GitHub's machine: the Rust version in $RUST, and the FFmpeg
# build in $FFMPEG_URL, put on the PATH after checking its fingerprint.
$ErrorActionPreference = 'Stop'
rustup toolchain install $env:RUST --profile minimal --no-self-update
if ($LASTEXITCODE) { exit 1 }
rustup default $env:RUST
if ($LASTEXITCODE) { exit 1 }

$file = Join-Path $env:RUNNER_TEMP 'ffmpeg.7z'
Invoke-WebRequest $env:FFMPEG_URL -OutFile $file
$got = (Get-FileHash $file -Algorithm SHA256).Hash
if ($got -ne $env:FFMPEG_SHA256) { throw "FFmpeg isn't the expected file: $got" }
7z x $file "-o$env:RUNNER_TEMP\ffmpeg" -y | Out-Null
if ($LASTEXITCODE) { exit 1 }
$bin = (Get-ChildItem "$env:RUNNER_TEMP\ffmpeg" -Recurse -Filter ffmpeg.exe).DirectoryName
$bin >> $env:GITHUB_PATH
& "$bin\ffmpeg.exe" -hide_banner -version | Select-Object -First 1
