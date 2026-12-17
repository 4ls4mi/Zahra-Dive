# Sets up model providers for Zahra: Free Claude Code (FCC, in fcc\src) in its own Python 3.14 environment.
# Downloads uv (a Python installer), Python 3.14.10 and FCC's packages (about 200 MB, once).
# Safe to run again: it skips what is already there.
#   setup-models.ps1 -Root "C:\Users\you\AppData\Local\Programs\Zahra"
param([string]$Root = (Split-Path $PSScriptRoot -Parent))
$ErrorActionPreference = 'Stop'
$Host.UI.RawUI.WindowTitle = 'Zahra: setting up model providers'
$home_ = Join-Path $Root 'tools\fcc'
$runtime = Join-Path $home_ 'runtime'
$venv = Join-Path $home_ '.venv'
$src = Join-Path $Root 'fcc\src'
New-Item -ItemType Directory -Force $runtime | Out-Null
# a log for when something goes wrong: tools\fcc\setup.log
try { Start-Transcript -Path (Join-Path $home_ 'setup.log') -Append | Out-Null } catch {}
$env:UV_CACHE_DIR = Join-Path $runtime 'cache'
$env:UV_PYTHON_INSTALL_DIR = Join-Path $runtime 'python'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

$uv = Join-Path $runtime 'uv.exe'
if (-not (Test-Path $uv)) {
    Write-Host 'Downloading uv 0.13.14...'
    $zip = Join-Path $runtime 'uv.zip'
    Invoke-WebRequest 'https://github.com/astral-sh/uv/releases/download/0.13.14/uv-x86_64-pc-windows-msvc.zip' -OutFile $zip -UseBasicParsing
    $tmp = Join-Path $runtime 'uv-unpacked'
    if (Test-Path $tmp) { Remove-Item $tmp -Recurse -Force }
    [IO.Compression.ZipFile]::ExtractToDirectory($zip, $tmp)
    Copy-Item (Get-ChildItem $tmp -Filter uv.exe -Recurse | Select-Object -First 1).FullName $uv
    Remove-Item $zip, $tmp -Recurse -Force
}
if (-not (Test-Path (Join-Path $venv 'Scripts\python.exe'))) {
    Write-Host 'Installing Python 3.14.10 for FCC...'
    & $uv python install 3.14.10
    if ($LASTEXITCODE) { throw 'Python 3.14.10 could not be installed.' }
    & $uv venv $venv --python 3.14.10
    if ($LASTEXITCODE) { throw 'The FCC environment could not be made.' }
}
if (-not (Test-Path (Join-Path $venv 'Scripts\fcc-server.exe'))) {
    Write-Host 'Installing Free Claude Code 6.19.73...'
    # pack the unchanged release files back into its wheel
    $whl = Join-Path $runtime 'free_claude_code-6.19.73-py3-none-any.whl'
    if (Test-Path $whl) { Remove-Item $whl -Force }
    $z = [IO.Compression.ZipFile]::Open($whl, 'Create')
    try {
        Get-ChildItem $src -Recurse -File | ForEach-Object {
            $name = $_.FullName.Substring($src.Length + 1).Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, $_.FullName, $name)
        }
    } finally { $z.Dispose() }
    & $uv pip install --python (Join-Path $venv 'Scripts\python.exe') -c (Join-Path $Root 'fcc\constraints.txt') $whl
    if ($LASTEXITCODE) { throw 'Free Claude Code could not be installed.' }
}
Write-Host 'Model providers are ready. In Zahra: right-click the bubble, Brain, Add a model provider.'
