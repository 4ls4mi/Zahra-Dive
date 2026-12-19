# vinput: control apps, browsers and games in the BACKGROUND, with a virtual cursor: the user's real mouse pointer and
# the window they are using are never touched. Layers, in order: UI Automation patterns -> messages posted to the
# target window (client coordinates) -> browsers through the Studio's private Chromium (browse.js: Playwright/CDP).
# Every result is one JSON line with the real cursor and the foreground window before/after, so it is provable.
$ErrorActionPreference = 'Stop'
$A = @($args | ForEach-Object { if ($_ -eq '@@DASHDASH@@') { '--' } else { [string]$_ } })

$Help = @'
vinput - background input with a virtual cursor (never moves your mouse, never takes focus)

  vinput windows [text]                         list windows (hwnd, pid, process, title, rect)
  vinput find   -w <win> [text] [--name N] [--id A] [--type Button]
                                                UI Automation elements: name, id, type, rect (client px), patterns, value
  vinput click  -w <win> (<x> <y> | --name N | --id A) [--message|--uia]   UIA Invoke/Toggle/Select/Expand, else posted click
                                                (classic Win32/WinForms controls: posted click, their UIA proxy takes focus)
  vinput rclick | dblclick  -w <win> (<x> <y> | --name N)            right / double click (posted messages)
  vinput move   -w <win> <x> <y>                hover only
  vinput drag   -w <win> <x1> <y1> <x2> <y2> [--steps 12]
  vinput scroll -w <win> [<x> <y> | --name N] up|down|left|right [notches]   UIA ScrollPattern, else posted wheel
  vinput type   -w <win> "text" [--name field]  characters to the field (or the window's own focused control)
  vinput key    -w <win> ENTER|TAB|ESC|SPACE|UP|DOWN|LEFT|RIGHT|F5|a|... [more keys] [--hold ms]
  vinput keys   -w <win> "text{ENTER}"         text and {KEY} tokens in one go (appctl keys syntax)
  vinput set-value -w <win> --name N "value"    UIA ValuePattern
  vinput invoke -w <win> --name N               UIA Invoke/Toggle/SelectionItem/ExpandCollapse only
  vinput screenshot [-w <win>] [file.png] [--screen x y w h]   PrintWindow capture, works behind other windows
  vinput start  [--wait 20] [--private] [--behind] <exe|browser> [args...]  launch on screen, on top, WITHOUT taking focus
                                                (browsers: a separate process with the AI's own profile in app-data\ai-browser)
  vinput close  -w <win>                        polite close (WM_CLOSE)
  vinput stop | resume | log [n]                kill switch (also: create app-data\vinput.stop) / clear it / last actions
  vinput browser <browse args>                  Studio private Chromium (headless): open URL, fill F V, click T,
                                                scroll DY [DX], press KEY, eval JS, text, shot ...
Window <win>: title text | process name | pid:N | proc:name | hwnd:N | N (hwnd or pid)
Coordinates are client-area pixels of the window, the same pixels as "vinput screenshot -w <win>" (--frame: count from
the window frame's top-left, like appctl screenshots). browse, appctl click/clickxy/keys/type/set/scroll and pcctl input
all run through vinput; the old real-cursor paths need an explicit --real-input and are logged.
Options: --overlay (show the AI cursor marker where the action lands; click-through, never takes focus)
         --expect-change (exit 3 if the window shows no visible change)  --no-verify  --settle ms  --button right
Exit codes: 0 ok, 1 usage, 2 window not found/ambiguous, 3 input blocked or ignored, 4 element/pattern not found,
            5 stopped by the kill switch, 6 refused: password/sensitive field (secrets are never typed or logged).
Safety: every action is logged to app-data\vinput-actions.log without typed text or field values.
Limits: apps running as administrator block background input (UIPI) -> exit 3. Raw-input / DirectInput games and some
winit/egui apps ignore posted mouse messages -> "pixel_change" stays 0 with a warning. Key combos (ctrl+s) are not seen
by apps that read the real modifier state; use UIA (invoke the menu item) instead. Never falls back to the real cursor.
'@
if ($A.Count -eq 0 -or $A[0] -in 'help', '--help', '-h', '/?') { $Help; exit 0 }
$Cmd = $A[0].ToLower(); $R = @($A | Select-Object -Skip 1)

# ---- native core (compiled once per version, cached in TEMP) ----
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, UIAutomationClientsideProviders, System.Drawing
# Without the client-side providers, classic Win32/WinForms controls show up as bare panes with no patterns.
try { $null = [System.Windows.Automation.AutomationElement]::RootElement   # UIA must be up before registering
    [System.Windows.Automation.ClientSettings]::RegisterClientSideProviderAssembly([System.Reflection.Assembly]::Load('UIAutomationClientsideProviders, Version=4.0.0.0, Culture=neutral, PublicKeyToken=31bf3856ad364e35').GetName()) } catch { }
$src = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'vinput.cs')
$hash = [BitConverter]::ToString([Security.Cryptography.SHA1]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes($src))).Replace('-', '').Substring(0, 12)
$dll = Join-Path $env:TEMP "vinput-$hash.dll"
if (!(Test-Path $dll)) { Add-Type -TypeDefinition $src -ReferencedAssemblies System.Drawing -OutputAssembly $dll -OutputType Library }
Add-Type -Path $dll
[void][VIn]::SetProcessDpiAwarenessContext([IntPtr]-4)   # real pixels everywhere, matching captures

$S0c = [VIn]::Cursor(); $S0f = [VIn]::GetForegroundWindow().ToInt64()
# Kill switch and action log live in the Studio's local app-data (never committed). VINPUT_HOME overrides (tests).
$Home_ = if ($env:VINPUT_HOME) { $env:VINPUT_HOME } else { Join-Path (Split-Path (Split-Path $PSScriptRoot)) 'app-data' }
if (!(Test-Path $Home_)) { New-Item -ItemType Directory -Force $Home_ | Out-Null }
$StopFile = Join-Path $Home_ 'vinput.stop'; $LogFile = Join-Path $Home_ 'vinput-actions.log'
[VIn]::StopFile = $StopFile
# Minimized targets: "ghost restore" (off every monitor, no activation, no animation) for the actions that need a drawn
# window; always put back minimized with the original placement, also on errors. A run that was killed mid-action
# leaves a state file: the next run repairs that window first.
$GhostDir = Join-Path $Home_ 'ghost'; if (!(Test-Path $GhostDir)) { New-Item -ItemType Directory -Force $GhostDir | Out-Null }
foreach ($g in @(Get-ChildItem -LiteralPath $GhostDir -Filter '*.txt' -ErrorAction SilentlyContinue)) {
    $own = [VIn]::GhostOwner($g.FullName); if (!$own -or !(Get-Process -Id $own -ErrorAction SilentlyContinue)) { try { [void][VIn]::GhostEnd($g.FullName) } catch { } }
}
$Script:GhostFile = $null; $Script:GhostHwnd = [IntPtr]::Zero; $Script:GhostBefore = $null
function Ghost-End { if ($Script:GhostFile) { try { [void][VIn]::GhostEnd($Script:GhostFile) } catch { }; $Script:GhostFile = $null } }
# Never log what was typed or read: only the shape of each action.
function Write-Log($res) {
    $w = $res['window']
    $rec = [ordered]@{ time = (Get-Date).ToString('o'); action = $res['action']; ok = $res['ok']; layer = $res['layer'] }
    if ($w) { $rec.window = [ordered]@{ hwnd = $w.hwnd; process = $w.process; title = $w.title } }
    foreach ($k in 'point', 'from', 'to', 'direction', 'notches', 'chars', 'keys', 'pid', 'pixel_change', 'error', 'exit', 'browser_args') { if ($res.Contains($k)) { $rec[$k] = $res[$k] } }
    $rec.cursor_unchanged = $res.cursor.unchanged; $rec.foreground_unchanged = $res.foreground.unchanged
    try { Add-Content -LiteralPath $LogFile -Value ($rec | ConvertTo-Json -Depth 4 -Compress) -Encoding UTF8 } catch { }
}
function Finish($res, [int]$code = 0) {
    Ghost-End
    if ($Script:GhostBefore) {
        $res.minimized = [ordered]@{ ghost_restore = $true; still_minimized = [VIn]::IsIconic($Script:GhostHwnd)
            placement_restored = ([VIn]::PlacementText($Script:GhostHwnd) -eq $Script:GhostBefore)
            note = 'the window was minimized: restored invisibly (alpha 0, click-through) without activation for this action, then minimized again' }
    }
    $c1 = [VIn]::Cursor(); $f1 = [VIn]::GetForegroundWindow().ToInt64()
    $res.cursor = [ordered]@{ before = $S0c; after = $c1; unchanged = ($S0c[0] -eq $c1[0] -and $S0c[1] -eq $c1[1]) }
    $res.foreground = [ordered]@{ before = $S0f; after = $f1; unchanged = ($S0f -eq $f1) }
    if ($Cmd -notin 'windows', 'find', 'help') { Write-Log $res }
    $res | ConvertTo-Json -Depth 6 -Compress
    exit $code
}
$Inputs = 'click', 'rclick', 'dblclick', 'move', 'invoke', 'drag', 'scroll', 'type', 'key', 'keys', 'set-value', 'start', 'browser'
if ($Cmd -in $Inputs -and (Test-Path $StopFile) -and !($Cmd -eq 'browser' -and $R[0] -eq 'close')) {   # closing the AI's own browser stays allowed
    $r = [ordered]@{ ok = $false; action = $Cmd; error = [VIn]::StopMsg + '; vinput resume clears it'; exit = 5 }; Finish $r 5
}
# Secrets are never typed by the agent: password fields always refuse; other sensitive-looking fields need --user-approved
# (only when the user said so in chat, e.g. a test card number on a local page).
$Sensitive = '(?i)pass(word|code|phrase)?|pwd|\bpin\b|otp|one.?time|2fa|token|secret|api.?key|credit|card|cvv|cvc|iban|account.?number|routing|ssn|social.?security'
function Fail([string]$msg, [int]$code, $extra) {
    $r = [ordered]@{ ok = $false; action = $Cmd; error = $msg; exit = $code }
    if ($extra) { foreach ($k in $extra.Keys) { $r[$k] = $extra[$k] } }
    Finish $r $code
}
trap { Fail ('internal error: ' + $_.Exception.Message) 1 }   # Finish always puts a ghost-restored window back first

# ---- options ----
$O = @{ window = ''; name = ''; id = ''; type = ''; button = 'left'; overlay = $false; expect = $false; verify = $true
        message = $false; uia = $false; frame = $false; approved = $false; steps = 12; hold = 50; settle = 400; screen = $null; gap = 0
        noghost = $false; ghostsettle = 350 }
$Pos = New-Object System.Collections.ArrayList
if ($Cmd -notin 'start', 'browser') {
    for ($i = 0; $i -lt $R.Count; $i++) {
        $a = $R[$i]
        if ($a -in '-w', '--window') { $O.window = $R[++$i] }
        elseif ($a -eq '--name') { $O.name = $R[++$i] }
        elseif ($a -eq '--id') { $O.id = $R[++$i] }
        elseif ($a -eq '--type') { $O.type = $R[++$i] }
        elseif ($a -eq '--button') { $O.button = $R[++$i].ToLower() }
        elseif ($a -eq '--overlay') { $O.overlay = $true }
        elseif ($a -eq '--expect-change') { $O.expect = $true }
        elseif ($a -eq '--no-verify') { $O.verify = $false }
        elseif ($a -eq '--message') { $O.message = $true }
        elseif ($a -eq '--uia') { $O.uia = $true }
        elseif ($a -eq '--frame') { $O.frame = $true }       # x,y count from the window frame's top-left (appctl screenshots)
        elseif ($a -eq '--user-approved') { $O.approved = $true }
        elseif ($a -eq '--no-ghost') { $O.noghost = $true }     # minimized target: refuse point/key/capture actions instead of a ghost restore
        elseif ($a -eq '--ghost-settle') { $O.ghostsettle = [int]$R[++$i] }
        elseif ($a -eq '--steps') { $O.steps = [int]$R[++$i] }
        elseif ($a -eq '--hold') { $O.hold = [int]$R[++$i] }
        elseif ($a -eq '--settle') { $O.settle = [int]$R[++$i] }
        elseif ($a -eq '--gap') { $O.gap = [int]$R[++$i] }
        elseif ($a -eq '--screen') { $O.screen = @([int]$R[$i + 1], [int]$R[$i + 2], [int]$R[$i + 3], [int]$R[$i + 4]); $i += 4 }
        else { [void]$Pos.Add($a) }
    }
}

$ProcNames = @{}
function Proc-Name([int]$p) {
    if (!$ProcNames.ContainsKey($p)) { $ProcNames[$p] = try { (Get-Process -Id $p -ErrorAction Stop).ProcessName } catch { '?' } }
    $ProcNames[$p]
}
function Win-Info([IntPtr]$h) {
    $p = [uint32]0; [void][VIn]::GetWindowThreadProcessId($h, [ref]$p)
    $w = @([VIn]::Windows() | Where-Object Hwnd -eq $h.ToInt64())
    [ordered]@{ hwnd = $h.ToInt64(); pid = [int]$p; process = (Proc-Name ([int]$p)); title = $(if ($w) { $w[0].Title } else { '' }) }
}
function Resolve-Window([string]$w) {
    if (!$w) { Fail '--window (-w) is required; vinput windows lists them' 1 }
    $all = @([VIn]::Windows()); $hit = @()
    if ($w -match '^hwnd:(0x[0-9a-fA-F]+|\d+)$' -or ($w -match '^(0x[0-9a-fA-F]+|\d+)$')) {
        $s = $Matches[1]; $n = if ($s -like '0x*') { [Convert]::ToInt64($s.Substring(2), 16) } else { [long]$s }
        if ([VIn]::IsWindow([IntPtr]$n) -and ($w -like 'hwnd:*' -or ($all | Where-Object Hwnd -eq $n))) { return [IntPtr]$n }
        if ($w -notlike 'hwnd:*') { $hit = @($all | Where-Object Pid -eq $n) }
    }
    elseif ($w -match '^pid:(\d+)$') { $hit = @($all | Where-Object Pid -eq ([int]$Matches[1])) }
    elseif ($w -match '^proc:(.+)$') { $n = $Matches[1] -replace '\.exe$', ''; $hit = @($all | Where-Object { (Proc-Name $_.Pid) -eq $n }) }
    else {
        $t = $w -replace '^title:', ''
        $hit = @($all | Where-Object { $_.Title.IndexOf($t, [StringComparison]::OrdinalIgnoreCase) -ge 0 })
        if (!$hit) { $hit = @($all | Where-Object { (Proc-Name $_.Pid) -eq ($t -replace '\.exe$', '') }) }
    }
    if ($hit.Count -eq 0) { Fail "no window matches '$w' (vinput windows lists them)" 2 }
    if ($hit.Count -gt 1) {
        $exact = @($hit | Where-Object { $_.Title -eq ($w -replace '^title:', '') })
        if ($exact.Count -eq 1) { $hit = $exact }
        elseif (@($hit | Select-Object -ExpandProperty Pid -Unique).Count -eq 1) { $hit = @($hit | Sort-Object { $_.W * $_.H } -Descending) }
        else { Fail "several windows match '$w'; use hwnd:N or pid:N" 2 @{ candidates = @($hit | ForEach-Object { [ordered]@{ hwnd = $_.Hwnd; pid = $_.Pid; title = $_.Title } }) } }
    }
    [IntPtr]$hit[0].Hwnd
}
function Check-Target([IntPtr]$h) {
    $p = [uint32]0; [void][VIn]::GetWindowThreadProcessId($h, [ref]$p)
    if ([VIn]::Elevated([int]$p) -eq 1 -and [VIn]::Elevated($PID) -ne 1) {
        Fail 'the target runs as administrator; Windows (UIPI) blocks background input from a normal process. Not using the real cursor instead; ask the user.' 3 @{ window = (Win-Info $h) }
    }
}

# ---- UI Automation ----
$UIA = [System.Windows.Automation.AutomationElement]
$PatMap = [ordered]@{ Invoke = [System.Windows.Automation.InvokePattern]::Pattern; Toggle = [System.Windows.Automation.TogglePattern]::Pattern
    SelectionItem = [System.Windows.Automation.SelectionItemPattern]::Pattern; ExpandCollapse = [System.Windows.Automation.ExpandCollapsePattern]::Pattern }
function Get-Pat($e, $pat) { $o = $null; if ($e.TryGetCurrentPattern($pat, [ref]$o)) { $o } else { $null } }
function Find-Els([IntPtr]$h, [string]$text) {
    $root = $UIA::FromHandle($h)
    $cond = if ($O.id) { New-Object System.Windows.Automation.PropertyCondition($UIA::AutomationIdProperty, $O.id) } else { [System.Windows.Automation.Condition]::TrueCondition }
    $els = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond))
    $q = if ($O.name) { $O.name } else { $text }
    if ($O.type) { $els = @($els | Where-Object { ($_.Current.ControlType.ProgrammaticName -replace '^ControlType\.', '') -eq $O.type }) }
    if ($q) {
        $byId = @($els | Where-Object { $_.Current.AutomationId -eq $q })
        $exact = @($els | Where-Object { $_.Current.Name -eq $q }); if (!$exact -and $byId) { $exact = $byId }
        $pre = @($els | Where-Object { $_.Current.Name -and $_.Current.Name.StartsWith($q, [StringComparison]::OrdinalIgnoreCase) })
        $els = if ($exact) { $exact } elseif ($pre) { $pre } else { @($els | Where-Object { $_.Current.Name -and $_.Current.Name.Length -lt 60 -and $_.Current.Name.IndexOf($q, [StringComparison]::OrdinalIgnoreCase) -ge 0 }) }
    }
    $els
}
function El-Info($e, $org) {
    $c = $e.Current; $r = $c.BoundingRectangle
    $pats = @($e.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName -replace 'PatternIdentifiers\.Pattern$', '' })
    $o = [ordered]@{ name = $c.Name; id = $c.AutomationId; type = ($c.ControlType.ProgrammaticName -replace '^ControlType\.', ''); hwnd = $c.NativeWindowHandle
        enabled = $c.IsEnabled; offscreen = $c.IsOffscreen; patterns = $pats }
    if (-not $r.IsEmpty -and -not [double]::IsInfinity($r.X)) {
        $o.rect = @([int]($r.X - $org[0]), [int]($r.Y - $org[1]), [int]$r.Width, [int]$r.Height)
        $o.center = @([int]($r.X - $org[0] + $r.Width / 2), [int]($r.Y - $org[1] + $r.Height / 2))
    }
    $v = Get-Pat $e ([System.Windows.Automation.ValuePattern]::Pattern); if ($v) { $o.value = $v.Current.Value }
    else { $tp = Get-Pat $e ([System.Windows.Automation.TextPattern]::Pattern); if ($tp) { $o.value = $tp.DocumentRange.GetText(2000) } }
    $t = Get-Pat $e ([System.Windows.Automation.TogglePattern]::Pattern); if ($t) { $o.toggle = [string]$t.Current.ToggleState }
    $s = Get-Pat $e ([System.Windows.Automation.ScrollPattern]::Pattern); if ($s) { $o.scroll_v = [math]::Round($s.Current.VerticalScrollPercent, 1) }
    $o
}
# Classic Win32/WinForms controls get their UIA from client-side proxies, and those proxies activate the window
# when they act (measured: Invoke, Toggle, Scroll moved focus). For them vinput uses the control's own messages.
function Is-Classic($e) {
    $fw = try { $e.Current.FrameworkId } catch { '' }
    return [bool]($e.Current.NativeWindowHandle -and $fw -in 'Win32', 'WinForm', '')
}
function One-El([IntPtr]$h) {
    $els = @(Find-Els $h '')
    if (!$els) { Fail "no UI Automation element matches name='$($O.name)' id='$($O.id)' type='$($O.type)' (vinput find -w ... lists them)" 4 @{ window = (Win-Info $h) } }
    $vis = @($els | Where-Object { -not $_.Current.IsOffscreen }); if ($vis) { $vis[0] } else { $els[0] }
}

# ---- verification and overlay ----
function Snap([IntPtr]$h) { if (!$O.verify) { return $null }; try { [VIn]::Capture($h) } catch { $null } }
function Add-Change($res, [IntPtr]$h, $before) {
    if (!$O.verify) { return }
    if ($null -eq $before -or [VIn]::Blank($before)) {
        $res.pixel_change = $null; $res.note = 'window capture is blank (the app draws in a way PrintWindow cannot see), so the effect could not be checked'
        if ($O.expect) { $res.ok = $false; $res.error = 'cannot verify: blank capture'; Finish $res 3 }
        return
    }
    Start-Sleep -Milliseconds $O.settle
    $after = Snap $h; $d = [VIn]::Diff($before, $after); $res.pixel_change = [math]::Round($d, 4)
    if ($d -lt 0.001) {
        $res.warning = 'no visible change after the input: the app may ignore background (posted) input (administrator apps, raw-input games, some winit/egui apps), or the action had no visual effect. Try the UIA layer (vinput find / invoke) or the app''s own automation; do not switch to the real cursor without asking the user.'
        if ($O.expect) { $res.ok = $false; $res.error = 'input ignored: no visible change'; Finish $res 3 }
    }
}
# The AI's marker lives INSIDE the target window only: aicursor.exe keeps one click-through, non-topmost, never-activating
# marker per window, directly above it in the z-order (windows covering the target cover it), clipped to its client
# area, following it, and hidden while it is minimized/hidden; after a restore it shows at the last action point.
function Overlay([IntPtr]$h, [int]$x, [int]$y, [string]$label, [int]$fromX = -1, [int]$fromY = -1) {
    if (!$O.overlay) { return }
    if ([VIn]::IsIconic($h) -and !$Script:GhostFile) { return }   # element action on a minimized window: no reliable point
    $exe = Join-Path $PSScriptRoot 'aicursor.exe'
    if (!(Test-Path $exe)) { $csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
        if (Test-Path $csc) { & $csc -nologo -target:winexe "-out:$exe" (Join-Path $PSScriptRoot 'aicursor.cs') | Out-Null } }
    if (!(Test-Path $exe)) { return }
    $dir = Join-Path $Home_ 'markers'; if (!(Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    $f = Join-Path $dir ('{0}.txt' -f $h.ToInt64())
    [IO.File]::WriteAllLines($f, [string[]]@($x, $y, '#9678FF', 'Zahra', $label, 'client', (Get-Date).Ticks, $fromX, $fromY))   # from = a drag's start
    if ([VIn]::FindWindow($null, "vinput-marker $($h.ToInt64())") -eq [IntPtr]::Zero) {
        Start-Process $exe -ArgumentList @('--target', $h.ToInt64(), '--state', "`"$f`"") -WindowStyle Hidden
    }
}
# A minimized window has no drawn client area: points, posted keys and captures get a ghost restore first.
function Need-Render([IntPtr]$h) {
    if (![VIn]::IsIconic($h) -or $Script:GhostFile) { return }
    if ($O.noghost) { Fail 'the window is minimized and --no-ghost was given: this action needs a drawn window (a point, posted keys or a capture). Element actions (--name/--id) work on minimized windows directly.' 3 }
    $Script:GhostHwnd = $h; $Script:GhostBefore = [VIn]::PlacementText($h)
    $Script:GhostFile = Join-Path $GhostDir ('{0}.txt' -f $h.ToInt64())
    [void][VIn]::GhostBegin($h, $Script:GhostFile, $O.ghostsettle)
    if ($env:VINPUT_TEST_GHOST_FAIL) { throw 'forced test error while the window was ghost-restored' }
}
function Num($s) { $n = 0; [int]::TryParse([string]$s, [ref]$n) }
function To-Client([IntPtr]$h, [int]$x, [int]$y) { if (!$O.frame) { return @($x, $y) }; $f = [VIn]::FrameOffset($h); @(($x - $f[0]), ($y - $f[1])) }
function Guard-Field($e, [string]$label) {
    $isPw = $false; $nm = $label
    if ($e) { try { $isPw = $e.Current.IsPassword; $nm = "$($e.Current.Name) $($e.Current.AutomationId) $label" } catch { } }
    if ($isPw) { Fail 'this is a password field: the agent never types secrets. Ask the user to type it themselves.' 6 }
    if ($nm -match $Sensitive -and !$O.approved) { Fail "field '$($nm.Trim())' looks sensitive (credentials/payment); not typing. Only with --user-approved after the user explicitly agreed, and never real secrets." 6 }
}

# ---- keys ----
$VK = @{ enter = 0x0D; return = 0x0D; tab = 0x09; esc = 0x1B; escape = 0x1B; space = 0x20; backspace = 0x08; bs = 0x08
    delete = 0x2E; del = 0x2E; insert = 0x2D; ins = 0x2D; home = 0x24; end = 0x23; pgup = 0x21; pageup = 0x21; pgdn = 0x22; pagedown = 0x22
    up = 0x26; down = 0x28; left = 0x25; right = 0x27; shift = 0x10; ctrl = 0x11; control = 0x11; alt = 0x12
    # the names other tools use (Windows' own VK names, Mac and browser names)
    back = 0x08; bksp = 0x08; 'back_space' = 0x08; ret = 0x0D; 'page_up' = 0x21; 'page_down' = 0x22; prior = 0x21; next = 0x22
    arrowup = 0x26; arrowdown = 0x28; arrowleft = 0x25; arrowright = 0x27; menu = 0x12; option = 0x12; lmenu = 0xA4; rmenu = 0xA5
    lshift = 0xA0; rshift = 0xA1; lctrl = 0xA2; rctrl = 0xA3; lcontrol = 0xA2; rcontrol = 0xA3; lalt = 0xA4; ralt = 0xA5; altgr = 0xA5
    win = 0x5B; windows = 0x5B; lwin = 0x5B; rwin = 0x5C; meta = 0x5B; super = 0x5B; cmd = 0x5B; command = 0x5B; start = 0x5B
    apps = 0x5D; contextmenu = 0x5D; context = 0x5D; capslock = 0x14; capital = 0x14; caps = 0x14; numlock = 0x90; scrolllock = 0x91; scroll = 0x91
    printscreen = 0x2C; prtsc = 0x2C; print = 0x2C; snapshot = 0x2C; pause = 0x13; break = 0x13; clear = 0x0C
    volumeup = 0xAF; volumedown = 0xAE; volumemute = 0xAD; mute = 0xAD; medianext = 0xB0; mediaprev = 0xB1; mediaprevious = 0xB1; mediastop = 0xB2; mediaplaypause = 0xB3; playpause = 0xB3
    browserback = 0xA6; browserforward = 0xA7; browserrefresh = 0xA8; browserhome = 0xAC
    minus = 0xBD; hyphen = 0xBD; dash = 0xBD; '-' = 0xBD; plus = 0xBB; equals = 0xBB; equal = 0xBB; '=' = 0xBB; comma = 0xBC; ',' = 0xBC; period = 0xBE; dot = 0xBE; '.' = 0xBE
    slash = 0xBF; '/' = 0xBF; semicolon = 0xBA; ';' = 0xBA; quote = 0xDE; apostrophe = 0xDE; "'" = 0xDE; backquote = 0xC0; backtick = 0xC0; grave = 0xC0; '`' = 0xC0
    bracketleft = 0xDB; leftbracket = 0xDB; '[' = 0xDB; bracketright = 0xDD; rightbracket = 0xDD; ']' = 0xDD; backslash = 0xDC; '\' = 0xDC
    add = 0x6B; subtract = 0x6D; multiply = 0x6A; divide = 0x6F; decimal = 0x6E; separator = 0x6C }
foreach ($n in 0..9) { $VK["numpad$n"] = 0x60 + $n; $VK["num$n"] = 0x60 + $n }
$EXT = 'delete', 'del', 'insert', 'ins', 'home', 'end', 'pgup', 'pageup', 'pgdn', 'pagedown', 'up', 'down', 'left', 'right',
    'page_up', 'page_down', 'prior', 'next', 'arrowup', 'arrowdown', 'arrowleft', 'arrowright', 'rctrl', 'rcontrol', 'ralt', 'altgr', 'rmenu',
    'win', 'windows', 'lwin', 'rwin', 'meta', 'super', 'cmd', 'command', 'start', 'apps', 'contextmenu', 'context', 'divide', 'numlock', 'printscreen', 'prtsc', 'print', 'snapshot'
function Vk([string]$k) {
    $k = $k.Trim('{', '}').ToLower()
    # "Page Down", "page-down", "Arrow_Left" and the like: drop spaces, dashes and underscores
    if (!$VK.ContainsKey($k) -and $k.Length -gt 1) { $k2 = $k -replace '[\s_-]', ''; if ($VK.ContainsKey($k2)) { $k = $k2 } }
    if ($VK.ContainsKey($k)) { return @($VK[$k], ($k -in $EXT)) }
    if ($k -match '^f([1-9]|1[0-9]|2[0-4])$') { return @((0x6F + [int]$Matches[1]), $false) }
    if ($k.Length -eq 1 -and $k -match '[a-z0-9]') { return @([int][char]$k.ToUpper(), $false) }
    Fail "unknown key '$k'" 1
}

# ---- commands ----
switch ($Cmd) {
    'windows' {
        $f = [string]($Pos | Select-Object -First 1); $fg = [VIn]::GetForegroundWindow().ToInt64()
        $list = @([VIn]::Windows() | ForEach-Object { [ordered]@{ hwnd = $_.Hwnd; pid = $_.Pid; process = (Proc-Name $_.Pid); title = $_.Title
                    rect = @($_.X, $_.Y, $_.W, $_.H); minimized = $_.Minimized; foreground = ($_.Hwnd -eq $fg) } } |
            Where-Object { !$f -or $_.title.IndexOf($f, [StringComparison]::OrdinalIgnoreCase) -ge 0 -or $_.process -eq $f })
        Finish ([ordered]@{ ok = $true; action = 'windows'; windows = $list })
    }
    'find' {
        $h = Resolve-Window $O.window; $org = [VIn]::Client($h)
        $els = @(Find-Els $h ([string]($Pos | Select-Object -First 1)))
        $out = @($els | Select-Object -First 150 | ForEach-Object { El-Info $_ $org })
        Finish ([ordered]@{ ok = $true; action = 'find'; layer = 'uia'; window = (Win-Info $h); count = $els.Count; elements = $out }) $(if ($els.Count) { 0 } else { 4 })
    }
    { $_ -in 'click', 'rclick', 'dblclick', 'move', 'invoke' } {
        $h = Resolve-Window $O.window; Check-Target $h
        $kind = @{ click = 'click'; rclick = 'click'; dblclick = 'double'; move = 'move'; invoke = 'invoke' }[$Cmd]
        $btn = if ($Cmd -eq 'rclick') { 'right' } else { $O.button }
        $res = [ordered]@{ ok = $true; action = $Cmd; window = (Win-Info $h) }
        if ($O.name -or $O.id -or $O.type) {
            $e = One-El $h; $info = El-Info $e ([VIn]::Client($h)); $res.element = $info
            if ((Is-Classic $e) -and $kind -in 'click', 'invoke' -and $btn -eq 'left' -and !$O.uia) {
                $eh = [IntPtr][long]$info.hwnd
                if ([VIn]::ClassOf($eh) -match 'BUTTON') {
                    if ($info.center) { Overlay $h $info.center[0] $info.center[1] 'click' }
                    $err = [VIn]::ButtonClick($eh)
                    $res.layer = 'message:BM_CLICK'; $res.note = 'classic control: its own click message (its UIA proxy would take focus)'
                    if ($err) { $res.ok = $false; $res.error = $err; Finish $res 3 }
                    Start-Sleep -Milliseconds 200; $res.element_after = El-Info $e ([VIn]::Client($h)); Finish $res
                }
                $O.message = $true; $res.note = 'classic control: posted click at its center (its UIA proxy would take focus)'
            }
            if ($kind -in 'click', 'invoke' -and $btn -eq 'left' -and !$O.message) {
                foreach ($k in $PatMap.Keys) {
                    $p = Get-Pat $e $PatMap[$k]
                    if ($p) {
                        if ($info.center) { Overlay $h $info.center[0] $info.center[1] $k }
                        switch ($k) { 'Invoke' { $p.Invoke() } 'Toggle' { $p.Toggle() } 'SelectionItem' { $p.Select() }
                            'ExpandCollapse' { if ([string]$p.Current.ExpandCollapseState -eq 'Expanded') { $p.Collapse() } else { $p.Expand() } } }
                        $res.layer = "uia:$k"; Start-Sleep -Milliseconds 150; $res.element_after = El-Info $e ([VIn]::Client($h))
                        if ([VIn]::GetForegroundWindow().ToInt64() -ne $S0f) { $res.warning = "this app's UI Automation provider moved focus while acting (vinput itself never sets focus); for such apps prefer vinput click x y (posted)" }
                        Finish $res
                    }
                }
                if ($kind -eq 'invoke') { Fail "element '$($info.name)' has no Invoke/Toggle/SelectionItem/ExpandCollapse pattern; try vinput click (posted) at its center" 4 @{ element = $info } }
            }
            if ([VIn]::IsIconic($h)) { Need-Render $h; $info = El-Info $e ([VIn]::Client($h)); $res.element = $info }
            if (!$info.center) { Fail 'element has no on-screen rectangle to click' 4 @{ element = $info } }
            $x = $info.center[0]; $y = $info.center[1]
        }
        else {
            if ($kind -eq 'invoke') { Fail 'invoke needs --name / --id / --type' 1 }
            if ($Pos.Count -lt 2 -or !(Num $Pos[0]) -or !(Num $Pos[1])) { Fail "usage: vinput $Cmd -w <win> <x> <y>" 1 }
            Need-Render $h
            $xy = To-Client $h ([int]$Pos[0]) ([int]$Pos[1]); $x = $xy[0]; $y = $xy[1]
        }
        $before = Snap $h; Overlay $h $x $y $Cmd
        $err = [VIn]::Mouse($h, $kind, $btn, $x, $y, 0, 0, 0, $O.hold)
        $res.layer = 'message'; $res.point = @($x, $y); $cc = [VIn]::Client($h); $res.screen_point = @(($cc[0] + $x), ($cc[1] + $y))
        $res.target = [ordered]@{ hwnd = [VIn]::LastTarget; class = [VIn]::LastClass }
        if ($err) { $res.ok = $false; $res.error = $err; Finish $res $(if ($err -eq [VIn]::StopMsg) { 5 } else { 3 }) }
        Add-Change $res $h $before; Finish $res
    }
    'drag' {
        $h = Resolve-Window $O.window; Check-Target $h
        if ($Pos.Count -lt 4) { Fail 'usage: vinput drag -w <win> <x1> <y1> <x2> <y2>' 1 }
        Need-Render $h
        $p = @($Pos[0..3] | ForEach-Object { [int]$_ }); $a1 = To-Client $h $p[0] $p[1]; $a2 = To-Client $h $p[2] $p[3]; $p = @($a1[0], $a1[1], $a2[0], $a2[1])
        $before = Snap $h; Overlay $h $p[2] $p[3] 'drag' $p[0] $p[1]
        $err = [VIn]::Mouse($h, 'drag', $O.button, $p[0], $p[1], $p[2], $p[3], $O.steps, $O.hold)
        $res = [ordered]@{ ok = !$err; action = 'drag'; layer = 'message'; window = (Win-Info $h); from = $p[0..1]; to = $p[2..3]; target = [ordered]@{ hwnd = [VIn]::LastTarget; class = [VIn]::LastClass } }
        if ($err) { $res.error = $err; Finish $res $(if ($err -eq [VIn]::StopMsg) { 5 } else { 3 }) }
        Add-Change $res $h $before; Finish $res
    }
    'scroll' {
        $h = Resolve-Window $O.window; Check-Target $h
        $dir = [string]($Pos | Where-Object { $_ -in 'up', 'down', 'left', 'right' } | Select-Object -First 1); if (!$dir) { $dir = 'down' }
        $nums = @($Pos | Where-Object { Num $_ } | ForEach-Object { [int]$_ })
        $notches = if ($nums.Count -eq 1 -or $nums.Count -ge 3) { $nums[-1] } else { 3 }
        $res = [ordered]@{ ok = $true; action = 'scroll'; window = (Win-Info $h); direction = $dir; notches = $notches }
        if ($O.name -or $O.id -or $O.type) {
            $e = One-El $h; $sp = Get-Pat $e ([System.Windows.Automation.ScrollPattern]::Pattern); $res.element = El-Info $e ([VIn]::Client($h))
            if ((Is-Classic $e) -and !$O.uia -and !$O.message) {
                if ($res.element.center) { Overlay $h $res.element.center[0] $res.element.center[1] "scroll $dir" }
                $lines = $notches * 3 * $(if ($dir -in 'up', 'left') { -1 } else { 1 })
                $err = [VIn]::ScrollLines([IntPtr][long]$res.element.hwnd, $lines, ($dir -in 'left', 'right'))
                $res.layer = 'message:WM_' + $(if ($dir -in 'left', 'right') { 'HSCROLL' } else { 'VSCROLL' })
                if ($err) { $res.ok = $false; $res.error = $err; Finish $res $(if ($err -eq [VIn]::StopMsg) { 5 } else { 3 }) }
                if ($sp) { $res.scroll_v_after = [math]::Round($sp.Current.VerticalScrollPercent, 1) }; Finish $res
            }
            if ($sp -and !$O.message) {
                $amt = if ($dir -in 'up', 'left') { [System.Windows.Automation.ScrollAmount]::SmallDecrement } else { [System.Windows.Automation.ScrollAmount]::SmallIncrement }
                $none = [System.Windows.Automation.ScrollAmount]::NoAmount
                for ($i = 0; $i -lt $notches; $i++) { if ($dir -in 'up', 'down') { $sp.Scroll($none, $amt) } else { $sp.Scroll($amt, $none) } }
                if ($res.element.center) { Overlay $h $res.element.center[0] $res.element.center[1] "scroll $dir" }
                $res.layer = 'uia:Scroll'; $res.scroll_v_after = [math]::Round($sp.Current.VerticalScrollPercent, 1); Finish $res
            }
            if ([VIn]::IsIconic($h)) { Need-Render $h; $res.element = El-Info $e ([VIn]::Client($h)) }
            $x = $res.element.center[0]; $y = $res.element.center[1]
        }
        elseif ($nums.Count -ge 2) { Need-Render $h; $xy = To-Client $h $nums[0] $nums[1]; $x = $xy[0]; $y = $xy[1] }
        else { Need-Render $h; $c = [VIn]::Client($h); $x = [int]($c[2] / 2); $y = [int]($c[3] / 2) }
        $sign = if ($dir -in 'up', 'right') { 1 } else { -1 }
        $before = Snap $h; Overlay $h $x $y "scroll $dir"
        $err = [VIn]::Wheel($h, $x, $y, $sign * $notches, ($dir -in 'left', 'right'))
        $res.layer = 'message'; $res.point = @($x, $y); $res.target = [ordered]@{ hwnd = [VIn]::LastTarget; class = [VIn]::LastClass }
        if ($err) { $res.ok = $false; $res.error = $err; Finish $res $(if ($err -eq [VIn]::StopMsg) { 5 } else { 3 }) }
        Add-Change $res $h $before; Finish $res
    }
    'type' {
        $h = Resolve-Window $O.window; Check-Target $h
        $text = [string]($Pos -join ' '); if (!$text) { Fail 'usage: vinput type -w <win> "text" [--name field]' 1 }
        $res = [ordered]@{ ok = $true; action = 'type'; window = (Win-Info $h); chars = $text.Length }
        $t = [IntPtr]::Zero
        if ($O.name -or $O.id -or $O.type) {
            $e = One-El $h; Guard-Field $e ''; $info = El-Info $e ([VIn]::Client($h)); $res.element = $info
            if ($info.hwnd) { $t = [IntPtr][long]$info.hwnd }
            else {
                $vp = Get-Pat $e ([System.Windows.Automation.ValuePattern]::Pattern)
                if (!$vp) { Fail 'the field has no window handle and no Value pattern; click into it first (vinput click) and type without --name' 4 @{ element = $info } }
                $vp.SetValue($vp.Current.Value + $text); $res.layer = 'uia:Value (appended)'; $res.value_after = $vp.Current.Value; Finish $res
            }
        }
        else { Need-Render $h; $t = [VIn]::FocusOf($h); $fe = $null; try { $fe = $UIA::FromHandle($t) } catch { }; Guard-Field $fe '' }
        if ($info -and $info.center) { Overlay $h $info.center[0] $info.center[1] 'type' }
        $before = Snap $h
        $err = [VIn]::Chars($t, $text, $O.gap)
        $res.layer = 'message:WM_CHAR'; $res.target = [ordered]@{ hwnd = $t.ToInt64(); class = [VIn]::ClassOf($t) }
        if ($err) { $res.ok = $false; $res.error = $err; Finish $res $(if ($err -eq [VIn]::StopMsg) { 5 } else { 3 }) }
        Add-Change $res $h $before
        if ($e) { Start-Sleep -Milliseconds 100; $res.element_after = El-Info $e ([VIn]::Client($h)) }
        Finish $res
    }
    'key' {
        $h = Resolve-Window $O.window; Check-Target $h
        if (!$Pos.Count) { Fail 'usage: vinput key -w <win> ENTER [more keys]' 1 }
        Need-Render $h
        $t = if ($O.name -or $O.id) { $e = One-El $h; if ($e.Current.NativeWindowHandle) { [IntPtr][long]$e.Current.NativeWindowHandle } else { [VIn]::FocusOf($h) } } else { [VIn]::FocusOf($h) }
        $res = [ordered]@{ ok = $true; action = 'key'; layer = 'message:WM_KEYDOWN/UP'; window = (Win-Info $h); keys = @($Pos); target = [ordered]@{ hwnd = $t.ToInt64(); class = [VIn]::ClassOf($t) } }
        $before = Snap $h
        foreach ($k in $Pos) {
            if ([VIn]::Stopped()) { $res.ok = $false; $res.error = [VIn]::StopMsg; Finish $res 5 }
            $parts = @($k -split '\+'); $mods = @($parts | Select-Object -SkipLast 1); $main = Vk $parts[-1]
            if ($mods) { $res.warning_combo = 'modifier combos are posted as key messages; apps that read the real modifier state (most shortcuts) will not see them. Prefer UIA (invoke the menu item).' }
            foreach ($m in $mods) { $v = Vk $m; $err = [VIn]::Key($t, $v[0], $v[1], 0, 'down'); if ($err) { break } }
            if (!$err) { $err = [VIn]::Key($t, $main[0], $main[1], $O.hold, 'both') }
            [array]::Reverse($mods); foreach ($m in $mods) { $v = Vk $m; [void][VIn]::Key($t, $v[0], $v[1], 0, 'up') }
            if ($err) { $res.ok = $false; $res.error = $err; Finish $res $(if ($err -eq [VIn]::StopMsg) { 5 } else { 3 }) }
            Start-Sleep -Milliseconds 60
        }
        Add-Change $res $h $before; Finish $res
    }
    'keys' {   # appctl-style: plain text and {ENTER} {ESC} {TAB} {BS} {DEL} {UP} {DOWN} {LEFT} {RIGHT} {HOME} {END} {SPACE} {F1}-{F12}
        $h = Resolve-Window $O.window; Check-Target $h
        $text = [string]($Pos -join ' '); if (!$text) { Fail 'usage: vinput keys -w <win> "text{ENTER}"' 1 }
        Need-Render $h
        $t = [VIn]::FocusOf($h); $fe = $null; try { $fe = $UIA::FromHandle($t) } catch { }
        if ([regex]::Replace($text, '\{\w+\}', '').Length) { Guard-Field $fe '' }
        $res = [ordered]@{ ok = $true; action = 'keys'; layer = 'message:WM_CHAR/WM_KEYDOWN'; window = (Win-Info $h); chars = $text.Length; target = [ordered]@{ hwnd = $t.ToInt64(); class = [VIn]::ClassOf($t) } }
        $before = Snap $h
        foreach ($m in [regex]::Matches($text, '\{(\w+)\}|([^{]+)')) {
            if ([VIn]::Stopped()) { $res.ok = $false; $res.error = [VIn]::StopMsg; Finish $res 5 }
            if ($m.Groups[1].Success) { $v = Vk $m.Groups[1].Value; $err = [VIn]::Key($t, $v[0], $v[1], $O.hold, 'both') }
            else { $err = [VIn]::Chars($t, $m.Groups[2].Value, $O.gap) }
            if ($err) { $res.ok = $false; $res.error = $err; Finish $res $(if ($err -eq [VIn]::StopMsg) { 5 } else { 3 }) }
            Start-Sleep -Milliseconds 40
        }
        Add-Change $res $h $before; Finish $res
    }
    'set-value' {
        $h = Resolve-Window $O.window; Check-Target $h
        $e = One-El $h; Guard-Field $e ''; $vp = Get-Pat $e ([System.Windows.Automation.ValuePattern]::Pattern); $info = El-Info $e ([VIn]::Client($h))
        if (!$vp) { Fail "element '$($info.name)' has no Value pattern; use vinput type" 4 @{ element = $info } }
        if ($info.center) { Overlay $h $info.center[0] $info.center[1] 'set value' }
        $layer = 'uia:Value'
        if ((Is-Classic $e) -and !$O.uia) { $err = [VIn]::SetText([IntPtr][long]$info.hwnd, [string]($Pos -join ' ')); $layer = 'message:WM_SETTEXT'; if ($err) { Fail $err 3 } }
        else { $vp.SetValue([string]($Pos -join ' ')) }
        Finish ([ordered]@{ ok = $true; action = 'set-value'; layer = $layer; window = (Win-Info $h); element = $info; value_after = $vp.Current.Value })
    }
    'screenshot' {
        $file = [string]($Pos | Where-Object { $_ -match '\.png$' } | Select-Object -First 1)
        if (!$file) { $file = Join-Path $env:TEMP ("vinput-{0:yyyyMMdd-HHmmss}.png" -f (Get-Date)) }
        $file = [IO.Path]::GetFullPath($file)
        if ($O.screen) { $b = [VIn]::Screen($O.screen[0], $O.screen[1], $O.screen[2], $O.screen[3]); $src = 'screen region (what is visible there now)'; $wi = $null }
        else { $h = Resolve-Window $O.window; Need-Render $h; $b = [VIn]::Capture($h); $src = 'PrintWindow (works behind other windows)'; $wi = Win-Info $h }
        if ($null -eq $b) { Fail 'nothing to capture (window has no size)' 3 }
        $b.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
        Finish ([ordered]@{ ok = $true; action = 'screenshot'; source = $src; window = $wi; file = $file; size = @($b.Width, $b.Height); blank = [VIn]::Blank($b) })
    }
    'close' {
        $h = Resolve-Window $O.window; $err = [VIn]::Close($h)
        Finish ([ordered]@{ ok = !$err; action = 'close'; layer = 'message:WM_CLOSE'; window = (Win-Info $h); error = $err }) $(if ($err) { 3 } else { 0 })
    }
    'start' {
        $wait = 20; $show = 4; $cwd = ''; $i = 0; $private = $false; $raise = $true
        while ($i -lt $R.Count -and $R[$i] -like '--*') {
            switch ($R[$i]) { '--wait' { $wait = [int]$R[++$i] } '--active' { $show = 1 } '--cwd' { $cwd = $R[++$i] } '--private' { $private = $true }
                '--behind' { $raise = $false } default { Fail "unknown start option $($R[$i])" 1 } }; $i++
        }
        if ($i -ge $R.Count) { Fail 'usage: vinput start [--wait s] [--active] <exe> [args...]' 1 }
        $exe = $R[$i]; $rest = @($R | Select-Object -Skip ($i + 1))
        if ($exe -in 'browser', 'default-browser') {   # the user's default browser PROGRAM, never their profile
            $prog = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice' -EA SilentlyContinue).ProgId
            $exe = switch -Wildcard ($prog) { 'MSEdge*' { 'msedge' } 'Chrome*' { 'chrome' } 'Brave*' { 'brave' } 'Firefox*' { 'firefox' } default { 'msedge' } }
        }
        $bname = [IO.Path]::GetFileNameWithoutExtension($exe).ToLower(); if ($bname -eq 'edge') { $exe = 'msedge'; $bname = 'msedge' }
        $aiRoot = Join-Path (Split-Path (Split-Path $PSScriptRoot)) 'app-data\ai-browser'
        if ($bname -in 'msedge', 'chrome', 'brave', 'vivaldi', 'opera') {   # a separate browser process with the AI's own profile
            $prof = Join-Path $aiRoot $bname; New-Item -ItemType Directory -Force $prof | Out-Null
            $rest = @("--user-data-dir=$prof", '--no-first-run', '--no-default-browser-check', '--new-window') + $(if ($private) { @($(if ($bname -eq 'msedge') { '--inprivate' } else { '--incognito' })) } else { @() }) + $rest
        } elseif ($bname -eq 'firefox') {
            $prof = Join-Path $aiRoot 'firefox'; New-Item -ItemType Directory -Force $prof | Out-Null
            $rest = @('-no-remote', '-profile', $prof) + $(if ($private) { @('-private-window') } else { @() }) + $rest
        }
        # Browsers are rarely on PATH: also look in Windows' App Paths and the usual install folders.
        $found = $null
        if (Test-Path -LiteralPath $exe) { $found = (Resolve-Path -LiteralPath $exe).Path }
        if (!$found) { $c = Get-Command $exe -ErrorAction SilentlyContinue | Select-Object -First 1; if ($c) { $found = $c.Source } }
        if (!$found) { $leaf = [IO.Path]::GetFileName($exe); if ($leaf -notlike '*.exe') { $leaf += '.exe' }
            foreach ($k in "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\$leaf", "HKLM:\Software\Microsoft\Windows\CurrentVersion\App Paths\$leaf") {
                $v = (Get-ItemProperty -LiteralPath $k -ErrorAction SilentlyContinue).'(default)'; if ($v -and (Test-Path -LiteralPath $v.Trim('"'))) { $found = $v.Trim('"'); break } } }
        if (!$found) { $sub = @{ 'msedge.exe' = 'Microsoft\Edge\Application'; 'chrome.exe' = 'Google\Chrome\Application'; 'brave.exe' = 'BraveSoftware\Brave-Browser\Application'; 'firefox.exe' = 'Mozilla Firefox' }[[IO.Path]::GetFileName($exe) + $(if ($exe -notlike '*.exe') { '.exe' })]
            if ($sub) { foreach ($base in ${env:ProgramFiles(x86)}, $env:ProgramFiles, $env:LOCALAPPDATA) { $t = Join-Path $base (Join-Path $sub ($bname + '.exe')); if ($base -and (Test-Path -LiteralPath $t)) { $found = $t; break } } } }
        if (!$found) { Fail "program not found: $exe" 1 }
        $exe = $found
        # A local file for a browser becomes a file:/// link (a bare name would be read as a web address).
        if ($bname -in 'msedge', 'chrome', 'brave', 'vivaldi', 'opera', 'firefox') {
            $rest = @($rest | ForEach-Object { if ($_ -notlike '-*' -and $_ -notmatch '^[a-z][a-z0-9+.-]*://' -and (Test-Path -LiteralPath (Join-Path $(if ($cwd) { $cwd } else { (Get-Location).Path }) $_) -PathType Leaf)) {
                ([Uri](Resolve-Path -LiteralPath (Join-Path $(if ($cwd) { $cwd } else { (Get-Location).Path }) $_)).Path).AbsoluteUri } else { $_ } }) }
        function Quote([string]$s) { if ($s -ne '' -and $s -notmatch '[\s"]') { return $s }; '"' + (($s -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"' }
        $line = ((@($exe) + $rest) | ForEach-Object { Quote $_ }) -join ' '
        $np = [VIn]::Start($exe, $line, $cwd, [int16]$show)
        if ($np -lt 0) { Fail "could not start (Windows error $(-$np))" 3 }
        $win = $null; $t0 = Get-Date
        while (((Get-Date) - $t0).TotalSeconds -lt $wait) {
            $win = @([VIn]::Windows() | Where-Object Pid -eq $np | Sort-Object { $_.W * $_.H } -Descending | Select-Object -First 1)
            if ($win) { break }; Start-Sleep -Milliseconds 250
        }
        $res = [ordered]@{ ok = $true; action = 'start'; pid = $np; command = $line; shown = $(if ($show -eq 4) { 'on screen, not activated' } else { 'normal (may take focus)' }) }
        # Studio closes the programs the AI started (server.py close_ai_test_apps reads this registry)
        try { $reg = Join-Path $Home_ 'appctl-started.json'; $st = @{}
              if (Test-Path $reg) { (Get-Content $reg -Raw | ConvertFrom-Json).PSObject.Properties | ForEach-Object { $st[$_.Name] = $_.Value } }
              $st[("vinput|" + [IO.Path]::GetFileName($exe) + '|' + ($rest -join ' ')).ToLower()] = $np; $st | ConvertTo-Json -Compress | Set-Content -LiteralPath $reg -Encoding UTF8 } catch { }
        if ($win -and $raise -and $show -eq 4) { $res.raised = [VIn]::RaiseNoActivate([IntPtr][long]$win[0].Hwnd); $res.shown = 'on screen, on top of other windows, not activated (your keyboard focus stays)' }
        if ($win) { $res.window = [ordered]@{ hwnd = $win[0].Hwnd; title = $win[0].Title; rect = @($win[0].X, $win[0].Y, $win[0].W, $win[0].H) }
            if ([VIn]::GetForegroundWindow().ToInt64() -eq $win[0].Hwnd -and $show -eq 4) { $res.warning = 'the app activated its own window after starting (vinput did not); focus moved to it' } }
        else { $res.note = "no window yet after $wait s (it may still be loading, or its window belongs to a child process)" }
        Finish $res
    }
    'browser' {
        $br = @($R); if (!$br.Count) { Fail 'usage: vinput browser open <url|file> | fill <field> <value> | click <text|x,y> | scroll <dy> [dx] | press <key> | eval <js> | text | shot [file] | clip [seconds] [file.mp4] | upload <file> [css] | show --user-asked | hide' 1 }
        if ($br[0] -eq 'scroll') { $br = @('wheel') + @($br | Select-Object -Skip 1) }
        if ($br[0] -eq 'fill') {
            if ("$($br[1])" -match '(?i)pass(word|code)') { Fail 'password field: the agent never types secrets. Ask the user to type it themselves.' 6 }
            if ("$($br[1])" -match $Sensitive -and $br -notcontains '--user-approved') { Fail "field '$($br[1])' looks sensitive (credentials/payment); not filling without --user-approved" 6 }
            $br = @($br | Where-Object { $_ -ne '--user-approved' })
        }
        $logArgs = @($br | Select-Object -First 2); if ($br.Count -gt 2) { $logArgs += "<$(([string]($br[2..($br.Count - 1)] -join ' ')).Length) chars>" }
        # The AI's own checks run headless (STUDIO_BROWSER_HEADLESS=1, Studio's default); `show --user-asked` puts the
        # browser on screen, centred, for an errand or a page the owner wants to see (pages fake pointer lock either way).
        $br = @($br | Where-Object { $_ -ne '--user-asked' })
        if ($br -contains '--overlay') { $env:VINPUT_MARKER = '1'; $br = @($br | Where-Object { $_ -ne '--overlay' }) }   # marker drawn inside the page
        $node = Get-ChildItem (Join-Path $PSScriptRoot '..\node-v*-win-x64\node.exe') -ErrorAction SilentlyContinue | Select-Object -First 1
        $node = if ($node) { $node.FullName } else { (Get-Command node -ErrorAction SilentlyContinue).Source }
        if (!$node) { Fail 'Node.js not found (the browser layer needs it)' 1 }
        $outFile = Join-Path $Home_ "vinput-browser-out-$PID.txt"
        Get-ChildItem $Home_ -Filter 'vinput-browser-out*.txt' -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -lt (Get-Date).AddHours(-1) } | Remove-Item -ErrorAction SilentlyContinue
        function QuoteArg([string]$s) { if ($s -ne '' -and $s -notmatch '[\s"]') { return $s }; '"' + (($s -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"' }
        $line = ((@($node, (Join-Path $PSScriptRoot 'browse.js')) + $br) | ForEach-Object { QuoteArg $_ }) -join ' '
        $code = [VIn]::RunCaptured($node, $line, $outFile, 180000)
        $out = if (Test-Path $outFile) { [IO.File]::ReadAllText($outFile, [Text.Encoding]::UTF8) } else { '' }
        Remove-Item -LiteralPath $outFile -ErrorAction SilentlyContinue
        if ($out.Trim()) { [Console]::Out.WriteLine($out.TrimEnd()) }      # the page's own output first (text, console errors), then the JSON line
        Finish ([ordered]@{ ok = ($code -eq 0); action = "browser $($br[0])"; layer = 'cdp (Studio private Chromium, Playwright)'; browser_args = $logArgs; output = $out.Trim() }) $(if ($code -eq 0) { 0 } else { 3 })
    }
    'stop' {
        Set-Content -LiteralPath $StopFile -Value (Get-Date).ToString('o')
        Finish ([ordered]@{ ok = $true; action = 'stop'; stop_file = $StopFile; note = 'every vinput action now refuses or halts at its next step; vinput resume clears it' })
    }
    'resume' {
        Remove-Item -LiteralPath $StopFile -ErrorAction SilentlyContinue
        Finish ([ordered]@{ ok = $true; action = 'resume'; stop_file_present = (Test-Path $StopFile) })
    }
    'marker' {   # vinput marker off [-w <win>]: remove the in-window marker(s); the marker process exits by itself
        $dir = Join-Path $Home_ 'markers'; $n = 0
        $files = if ($O.window) { @(Join-Path $dir ('{0}.txt' -f (Resolve-Window $O.window).ToInt64())) } else { @(Get-ChildItem -LiteralPath $dir -Filter '*.txt' -ErrorAction SilentlyContinue | ForEach-Object FullName) }
        foreach ($f in $files) { if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f; $n++ } }
        Finish ([ordered]@{ ok = $true; action = 'marker off'; removed = $n })
    }
    'log' {
        $n = if ($Pos.Count -and (Num $Pos[0])) { [int]$Pos[0] } else { 20 }
        $lines = if (Test-Path $LogFile) { @(Get-Content -LiteralPath $LogFile -Tail $n) } else { @() }
        $lines; exit 0
    }
    default { Fail "unknown command '$Cmd' (vinput help)" 1 }
}
