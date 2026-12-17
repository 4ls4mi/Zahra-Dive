# Point Zahra at voice (Whisper) and model-provider (FCC) files already on this PC, so nothing is
# downloaded. Zahra links to the folders you choose (a junction): nothing is copied, no admin rights.
#   use-existing.ps1 -Root "C:\Users\you\AppData\Local\Programs\Zahra"
param([string]$Root = (Split-Path $PSScriptRoot -Parent))
Add-Type -AssemblyName System.Windows.Forms
[Windows.Forms.Application]::EnableVisualStyles()
$parts = @(
    @{ Name = 'Whisper (hearing)'; Link = 'tools\whisper-fast'; Need = @('venv\Scripts\python.exe', 'models\large-v3-turbo\model.bin');
       Hint = "Choose the Whisper folder: it holds a ""venv"" folder and ""models\large-v3-turbo"".`nIn ALSAMI AI Code Studio it is ""tools\whisper-fast""." },
    @{ Name = 'FCC (model providers)'; Link = 'tools\fcc'; Need = @('.venv\Scripts\fcc-server.exe');
       Hint = "Choose the FCC folder: it holds "".venv\Scripts\fcc-server.exe"".`nIn ALSAMI AI Code Studio it is ""free-claude-code""." }
)
function Test-Part($p, $dir) { foreach ($n in $p.Need) { if (-not (Test-Path (Join-Path $dir $n))) { return $false } }; $true }
$done = @()
foreach ($p in $parts) {
    $link = Join-Path $Root $p.Link
    if (Test-Part $p $link) {
        $ask = [Windows.Forms.MessageBox]::Show("$($p.Name) is already set up for Zahra.`n`nChoose a different folder?", 'Zahra', 'YesNo', 'Information')
        if ($ask -ne 'Yes') { continue }
    }
    while ($true) {
        $dlg = New-Object Windows.Forms.FolderBrowserDialog
        $dlg.Description = "$($p.Name)`n$($p.Hint)`nCancel to skip it."
        $dlg.ShowNewFolderButton = $false
        if ($dlg.ShowDialog() -ne 'OK') { break }
        $dir = $dlg.SelectedPath
        if (-not (Test-Part $p $dir)) {
            [void][Windows.Forms.MessageBox]::Show("That folder doesn't have what Zahra needs:`n  " + ($p.Need -join "`n  ") + "`n`n$($p.Hint)", 'Zahra', 'OK', 'Warning')
            continue
        }
        if (Test-Path $link) {
            # unlink a junction (never empties its target), or remove a half-finished download
            cmd /c rmdir "$link" 2>$null
            if (Test-Path $link) { cmd /c rmdir /s /q "$link" 2>$null }
        }
        New-Item -ItemType Directory -Force (Split-Path $link -Parent) | Out-Null
        New-Item -ItemType Junction -Path $link -Target $dir | Out-Null
        $done += "$($p.Name): $dir"
        break
    }
}
if ($done.Count) {
    [void][Windows.Forms.MessageBox]::Show("Zahra now uses:`n" + ($done -join "`n") + "`n`nClose and open Zahra to use them.", 'Zahra', 'OK', 'Information')
}
