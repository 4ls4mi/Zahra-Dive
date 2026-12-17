# Sets up Zahra's hearing on this PC: a Python environment with faster-whisper and the Whisper
# large-v3-turbo model (about 1.6 GB). Speech is turned into text on this PC only.
# Safe to run again: it skips what is already there.
#   setup-voice.ps1 -Root "C:\Users\you\AppData\Local\Programs\Zahra"
param([string]$Root = (Split-Path $PSScriptRoot -Parent))
$ErrorActionPreference = 'Stop'
$Host.UI.RawUI.WindowTitle = 'Zahra: setting up voice'
$wf = Join-Path $Root 'tools\whisper-fast'
$venv = Join-Path $wf 'venv'
$py = Join-Path $venv 'Scripts\python.exe'
$model = Join-Path $wf 'models\large-v3-turbo'

function Find-Python {
    foreach ($c in @(@('py', '-3.12'), @('py', '-3.11'), @('py', '-3'), @('python'))) {
        $exe = Get-Command $c[0] -ErrorAction SilentlyContinue
        if (-not $exe) { continue }
        $args2 = @($c | Select-Object -Skip 1) + @('-c', 'import sys; print(sys.version_info >= (3, 10))')
        try { if ((& $c[0] @args2 2>$null) -eq 'True') { return , $c } } catch {}
    }
    return $null
}

if (-not (Test-Path $py)) {
    Write-Host 'Looking for Python 3.10 or newer...'
    $p = Find-Python
    if (-not $p) {
        Write-Host 'Python was not found. Installing Python 3.12 for this user (winget)...'
        winget install --id Python.Python.3.12 -e --scope user --silent --accept-package-agreements --accept-source-agreements
        $env:Path = [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + [Environment]::GetEnvironmentVariable('Path', 'Machine')
        $p = Find-Python
        if (-not $p) { throw 'Python could not be installed. Install Python 3.12 from python.org, then run this again.' }
    }
    Write-Host 'Making the speech environment...'
    New-Item -ItemType Directory -Force $wf | Out-Null
    $rest = @($p | Select-Object -Skip 1) + @('-m', 'venv', $venv)
    & $p[0] @rest
}
Write-Host 'Installing faster-whisper...'
& $py -m pip install --disable-pip-version-check -q --upgrade pip
& $py -m pip install --disable-pip-version-check -q 'faster-whisper>=1.1' numpy
if (Get-Command nvidia-smi -ErrorAction SilentlyContinue) {
    Write-Host 'NVIDIA graphics card found: adding its speech libraries (faster)...'
    & $py -m pip install --disable-pip-version-check -q nvidia-cublas-cu12 'nvidia-cudnn-cu12==9.*'
}
if (-not (Test-Path (Join-Path $model 'model.bin'))) {
    Write-Host 'Downloading the speech model (about 1.6 GB, once)...'
    New-Item -ItemType Directory -Force $model | Out-Null
    & $py -c "from faster_whisper.utils import download_model; download_model('large-v3-turbo', output_dir=r'$model')"
    if (-not (Test-Path (Join-Path $model 'model.bin'))) { throw 'The speech model did not download. Check the internet connection and run this again.' }
}
Write-Host 'Voice is ready. Zahra can hear you now.' -ForegroundColor Green
Start-Sleep 2
