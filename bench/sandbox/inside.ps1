<#
Hekaton's on-screen tests, run inside Windows Sandbox (or any throwaway Windows desktop).

  powershell -ExecutionPolicy Bypass -File inside.ps1 -Bin C:\hk\bin -Results C:\hk\results

-Bin holds hekaton.exe from the build under test (read only is fine: it is copied first).
-Results gets results.json, results.md, run.log, testapp.jsonl, proof pictures, and done.flag last.

What it checks, in order: first-run setup through a real MCP session, the ask-first card on a risky
button, a small job (fill, click, read back), hand-back when a person moves the mouse, the Shift+Esc
stop key, shortcuts by name and opening things by name (hk-skydive's checks), and what the daemon
costs idle and while working. Talk, voice and pace need Python and a model: they are not run here.
Every check is independent: one that fails is written down and the next one runs.
#>
param(
    [string]$Bin = 'C:\hk\bin',
    [string]$Results = 'C:\hk\results',
    [string]$Work = 'C:\hk\work',
    [int]$Port = 47815,
    [int]$IdleSeconds = 60
)
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force $Results, $Work | Out-Null
$Log = Join-Path $Results 'run.log'
$AppLog = Join-Path $Results 'testapp.jsonl'
$Here = Split-Path -Parent $MyInvocation.MyCommand.Path
$Checks = New-Object System.Collections.ArrayList  # not results: PowerShell names ignore case, that one is -Results
"start $(Get-Date -Format s) on $env:COMPUTERNAME" | Out-File $Log -Encoding utf8

function Say($text) { "$(Get-Date -Format HH:mm:ss) $text" | Out-File $Log -Append -Encoding utf8 }
function Record($name, [bool]$pass, $detail, $ms = $null) {
    [void]$Checks.Add([ordered]@{ check = $name; pass = $pass; detail = "$detail"; ms = $ms })
    Say ("{0} {1}: {2}" -f ($(if ($pass) { 'PASS' } else { 'FAIL' })), $name, $detail)
}
function Info($name, $detail) {
    [void]$Checks.Add([ordered]@{ check = $name; pass = $null; detail = "$detail"; ms = $null })
    Say "INFO $name`: $detail"
}

# ------------------------------------------------------------------------------ the build
$Run = Join-Path $Work 'bin'
New-Item -ItemType Directory -Force $Run | Out-Null
Copy-Item (Join-Path $Bin '*.exe') $Run -Force
$Exe = Join-Path $Run 'hekaton.exe'
$env:LOCALAPPDATA = Join-Path $Work 'data'
New-Item -ItemType Directory -Force $env:LOCALAPPDATA | Out-Null
$env:HEKATON_PORT = "$Port"
$env:HEKATON_ACKNOWLEDGED = '1'   # the notice is a terminal step for the owner; this desktop is a test
Remove-Item Env:HEKATON_SETUP -ErrorAction SilentlyContinue
Say "build: $(& $Exe --version 2>&1)"

# input from "the person": a separate process, so Hekaton sees it as someone else's
$Person = @'
Add-Type -Namespace W -Name U -MemberDefinition @"
[DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, UIntPtr e);
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint f, UIntPtr e);
"@
'@
# seconds on the test window's clock (testapp.ps1 Note): local time read as UTC
function Now-At { [math]::Round(((Get-Date) - [datetime]'1970-01-01').TotalSeconds, 3) }
function Start-Person($after, $what, $mark) {
    # the stand-in reads the clock right before its first event and writes it to $mark after acting,
    # so the file write does not sit between the stamp and the event
    $stamp = "`$t0 = [math]::Round(((Get-Date) - [datetime]'1970-01-01').TotalSeconds, 3)"
    $body = $Person + "`nStart-Sleep -Milliseconds $after`n" + $stamp + "`n" + $what + "`n`$t0 | Set-Content '$mark'"
    $file = Join-Path $Work "person-$([guid]::NewGuid().ToString('N').Substring(0,6)).ps1"
    Set-Content $file $body -Encoding utf8
    Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $file -WindowStyle Hidden -PassThru
}
$MoveMouse = 'foreach ($i in 1..6) { [W.U]::mouse_event(1, 12, 6, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }'
$ShiftEsc = '[W.U]::keybd_event(0x10,0,0,[UIntPtr]::Zero); [W.U]::keybd_event(0x1B,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [W.U]::keybd_event(0x1B,0,2,[UIntPtr]::Zero); [W.U]::keybd_event(0x10,0,2,[UIntPtr]::Zero)'

# one call through the command line: a step list, its answer as text
function Hk($obj, $label) {
    $obj['shot'] = $false
    $json = $obj | ConvertTo-Json -Compress -Depth 8
    $t = [Diagnostics.Stopwatch]::StartNew()
    $out = ($json | & $Exe hk computer --json - 2>&1 | Out-String)
    $ms = $t.ElapsedMilliseconds
    "=== $label ($ms ms)`n> $json`n$out" | Out-File $Log -Append -Encoding utf8
    return @{ text = $out; ms = $ms }
}

# a real MCP session, as an AI app runs it
function Start-Mcp([bool]$forms) {
    $psi = New-Object Diagnostics.ProcessStartInfo $Exe, 'mcp'
    $psi.UseShellExecute = $false; $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.CreateNoWindow = $true
    $p = [Diagnostics.Process]::Start($psi)
    $caps = if ($forms) { @{ elicitation = @{} } } else { @{} }
    Send-Mcp $p @{ jsonrpc = '2.0'; id = 1; method = 'initialize'; params = @{ protocolVersion = '2025-06-18'; capabilities = $caps; clientInfo = @{ name = 'hk-sandbox'; version = '1' } } }
    [void](Read-Mcp $p)
    Send-Mcp $p @{ jsonrpc = '2.0'; method = 'notifications/initialized' }
    return $p
}
function Send-Mcp($p, $obj) { $p.StandardInput.WriteLine(($obj | ConvertTo-Json -Compress -Depth 10)); $p.StandardInput.Flush() }
function Read-Mcp($p, $ms = 30000) {
    $task = $p.StandardOutput.ReadLineAsync()
    if (-not $task.Wait($ms)) { return $null }
    $line = $task.Result
    "<mcp $line" | Out-File $Log -Append -Encoding utf8
    return ($line | ConvertFrom-Json)
}
function Call-Mcp($p, $id, $arguments) {
    Send-Mcp $p @{ jsonrpc = '2.0'; id = $id; method = 'tools/call'; params = @{ name = 'computer'; arguments = $arguments } }
    return Read-Mcp $p
}
function Text-Of($m) { ($m.result.content | ForEach-Object { $_.text }) -join "`n" }

function App-Events { if (Test-Path $AppLog) { Get-Content $AppLog | ForEach-Object { $_ | ConvertFrom-Json } } else { @() } }

# what the daemon costs over $secs seconds: CPU in % of one core, private memory, wake-ups a second
function Cost($procId, $secs) {
    $snap = { $h = @{}; Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess=$procId" | ForEach-Object { $h[$_.IDThread] = [double]$_.ContextSwitchesPersec }; $h }
    $a = & $snap; $cpu0 = (Get-Process -Id $procId).TotalProcessorTime.TotalSeconds
    Start-Sleep -Seconds $secs
    $b = & $snap; $proc = Get-Process -Id $procId
    $sw = 0.0; foreach ($k in $b.Keys) { $sw += $b[$k] - $(if ($a.ContainsKey($k)) { $a[$k] } else { 0 }) }
    return [ordered]@{ cpu_pct = [math]::Round(100 * ($proc.TotalProcessorTime.TotalSeconds - $cpu0) / $secs, 2); private_mb = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1); wakeups_s = [math]::Round($sw / $secs, 2) }
}

# ------------------------------------------------------------------------------ start
$daemon = Start-Process $Exe -ArgumentList 'daemon' -WindowStyle Hidden -PassThru
Start-Sleep -Seconds 3
# not Start-Process -WindowStyle Hidden: Windows hands that to the form's first show too, and a
# hidden modal form ends itself (seen 2026-12-19, close reason None 4 s after it opened). PowerShell
# hides only its own console with its -WindowStyle.
$form = Start-Process powershell -ArgumentList '-NoProfile', '-WindowStyle', 'Hidden', '-STA', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $Here 'testapp.ps1'), $AppLog -PassThru
Start-Sleep -Seconds 3
$up = (Hk @{ action = 'list_windows' } 'windows').text
Record 'daemon and test window up' ($up -match 'HK Test Form') ($up -split "`n" | Select-String 'HK Test Form' | Select-Object -First 1)

# ------------------------------------------------------------------------------ 1. setup
$mcp = $null
try {
    $mcp = Start-Mcp $true
    $t = [Diagnostics.Stopwatch]::StartNew()
    Send-Mcp $mcp @{ jsonrpc = '2.0'; id = 2; method = 'tools/call'; params = @{ name = 'computer'; arguments = @{ action = 'list_windows' } } }
    $m = Read-Mcp $mcp
    $fields = @($m.params.requestedSchema.properties.PSObject.Properties.Name)
    Record 'setup: the first call shows the questions' ($m.method -eq 'elicitation/create' -and $fields.Count -eq 4) ("fields: " + ($fields -join ', ')) $t.ElapsedMilliseconds
    $answers = @{}
    foreach ($f in $m.params.requestedSchema.properties.PSObject.Properties) { $answers[$f.Name] = $f.Value.default }
    Send-Mcp $mcp @{ jsonrpc = '2.0'; id = $m.id; result = @{ action = 'accept'; content = $answers } }
    $r = Read-Mcp $mcp
    $cfg = Get-Content (Join-Path $env:LOCALAPPDATA 'hekaton\config.json') -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json
    Record 'setup: recommended answers saved' ((Text-Of $r) -match 'Hekaton is set up' -and $cfg.setup -and $cfg.ask_first -eq $true) ((Text-Of $r) -split "`n" | Select-String 'set up' | Select-Object -First 1)
} catch { Record 'setup' $false $_ }

# ------------------------------------------------------------------------------ 2. ask-first on a risky button
try {
    # the form may be behind another app; text found under someone else's window is refused
    Hk @{ action = 'window'; op = 'focus'; window = 'HK Test Form' } 'ask-first, focus the form' | Out-Null
    $before = @(App-Events | Where-Object what -eq 'send').Count
    $t = [Diagnostics.Stopwatch]::StartNew()
    $m = Call-Mcp $mcp 3 @{ action = 'click_text'; text = 'Send'; window = 'HK Test Form' }
    $card = $m.method -eq 'elicitation/create'
    if ($card) { Send-Mcp $mcp @{ jsonrpc = '2.0'; id = $m.id; result = @{ action = 'decline' } }; $m = Read-Mcp $mcp }
    Start-Sleep -Milliseconds 500
    $sent = @(App-Events | Where-Object what -eq 'send').Count - $before
    Record 'ask-first: Send shows a card' $card $(if ($card) { 'card shown' } else { Text-Of $m }) $t.ElapsedMilliseconds
    Record 'ask-first: a no means Send is not pressed' ($sent -eq 0) "Send pressed $sent times"
    $before = @(App-Events | Where-Object what -eq 'save').Count
    $m = Call-Mcp $mcp 4 @{ action = 'click_text'; text = 'Save'; window = 'HK Test Form' }
    Start-Sleep -Milliseconds 500
    $saved = @(App-Events | Where-Object what -eq 'save').Count - $before
    Record 'ask-first: Save goes through with no card' ($m.method -ne 'elicitation/create' -and $saved -eq 1) "Save pressed $saved times"
} catch { Record 'ask-first' $false $_ }
# the MCP library gives a call still running up to 5 s to answer after the app hangs up
if ($mcp) { $mcp.StandardInput.Close(); [void]$mcp.WaitForExit(8000); Record 'bridge exits when its app hangs up' $mcp.HasExited "exit code $($mcp.ExitCode)" }

# ------------------------------------------------------------------------------ 3. a small job
try {
    $r = Hk @{ actions = @(@{ action = 'window'; op = 'focus'; window = 'HK Test Form' }, @{ action = 'fill'; window = 'HK Test Form'; params = @{ Name = 'Ada Lovelace' } }, @{ action = 'click_text'; text = 'Save'; window = 'HK Test Form' }, @{ action = 'find_text'; text = 'Saved'; window = 'HK Test Form' }) } 'job: fill, save, read'
    $named = @(App-Events | Where-Object what -eq 'name' | Select-Object -Last 1).value
    Record 'job: fill, click and read back' ($named -eq 'Ada Lovelace' -and $r.text -match 'Saved \d+ times') "name box holds '$named'" $r.ms
} catch { Record 'job' $false $_ }

# ------------------------------------------------------------------------------ 4. hand-back and 5. stop key
function Interrupted($label, $act) {
    $before = @(App-Events | Where-Object what -eq 'save').Count
    Hk @{ action = 'window'; op = 'focus'; window = 'HK Test Form' } "$label, focus the form" | Out-Null
    $mark = Join-Path $Work "person-at-$([guid]::NewGuid().ToString('N').Substring(0,6)).txt"
    $person = Start-Person 2000 $act $mark
    $r = Hk @{ action = 'loop'; steps = @(@{ action = 'click_text'; text = 'Save'; window = 'HK Test Form' }, @{ action = 'wait'; duration = 0.3 }); repeat = 60; timeout = 30 } $label
    $ended = Now-At
    [void]$person.WaitForExit(10000)  # its input must land before the resume, not after
    Start-Sleep -Milliseconds 200
    $saved = @(App-Events | Where-Object what -eq 'save' | Select-Object -Skip $before)
    $at = [double](Get-Content $mark -ErrorAction SilentlyContinue | Select-Object -First 1)
    # presses on Save that began after the person's first event: Hekaton input that went out after
    # it. A click already pressed is let go (a held button must not stay down), so its click event
    # may come a little after.
    $after = @(App-Events | Where-Object { $_.what -eq 'press' -and [double]$_.at -gt $at }).Count
    Start-Sleep -Milliseconds 300
    $status = (& $Exe status 2>&1 | Out-String)
    $paused = $status -match 'paused: true'
    & $Exe resume 2>&1 | Out-Null
    return @{ r = $r; at = $at; saves = $saved.Count; before = @($saved | Where-Object { [double]$_.at -le $at }).Count; after = $after; paused = $paused; person = $person; stop_ms = [math]::Round(1000 * ($ended - $at)) }
}
# it passes only if the loop was really clicking before the person acted, and no click came after
function Record-Stop($name, $x) {
    $ok = $x.at -gt 0 -and $x.before -ge 1 -and $x.after -eq 0 -and $x.paused
    Record $name $ok ("{0} clicks before the person, {1} presses after; loop ended {2} ms after the first event; paused={3}" -f $x.before, $x.after, $x.stop_ms, $x.paused) $x.stop_ms
}
if ($form.HasExited) { Info 'test window gone before hand-back' "its process ended with code $($form.ExitCode)" }
try {
    $x = Interrupted 'hand-back: the person moves the mouse' $MoveMouse
    Record-Stop 'hand-back: a mouse move stops it' $x
} catch { Record 'hand-back' $false $_ }
Start-Sleep -Seconds 2
try {
    $x = Interrupted 'stop key: Shift+Esc' $ShiftEsc
    Record-Stop 'stop key: Shift+Esc stops it' $x
} catch { Record 'stop key' $false $_ }

# ------------------------------------------------------------------------------ 6. shortcuts and opening by name (hk-skydive)
try {
    $scratch = Join-Path $Work 'scratch'; New-Item -ItemType Directory -Force $scratch | Out-Null
    Hk @{ action = 'open_app'; text = $scratch } 'open the scratch folder' | Out-Null
    Start-Sleep -Milliseconds 1200
    $list = Hk @{ action = 'shortcut'; window = 'scratch' } 'shortcut: list'
    Record 'shortcut: list for Explorer' ($list.text -match '(?i)new folder') (($list.text -split "`n" | Select-Object -First 3) -join ' | ') $list.ms
    $nf = Hk @{ action = 'shortcut'; text = 'new folder'; window = 'scratch' } 'shortcut: new folder'
    Start-Sleep -Milliseconds 800; Hk @{ action = 'key'; text = 'enter' } 'accept the name' | Out-Null; Start-Sleep -Milliseconds 600
    $made = Test-Path (Join-Path $scratch 'New folder')
    Record 'shortcut: new folder' $made "New folder exists: $made" $nf.ms
    $del = Hk @{ action = 'shortcut'; text = 'delete'; window = 'scratch'; ask_first = $true } 'shortcut: delete asks'
    $kept = Test-Path (Join-Path $scratch 'New folder')
    Record 'shortcut: delete asks first' ($kept -and $del.text -match '(?i)approv|ask|code|owner') ("folder kept: $kept; " + (($del.text -split "`n" | Select-String -Pattern 'approv|ask|code' | Select-Object -First 1)))
    $upr = Hk @{ action = 'shortcut'; text = 'up one folder'; window = 'scratch' } 'shortcut: up'
    Start-Sleep -Milliseconds 600
    $w = (Hk @{ action = 'list_windows' } 'windows after up').text
    Record 'shortcut: up one folder' ($w -match '"work( - File Explorer)?"') 'Explorer shows the parent folder' $upr.ms
    Hk @{ action = 'shortcut'; text = 'back' } 'shortcut: back' | Out-Null
    Hk @{ action = 'window'; op = 'close'; window = 'work' } 'close Explorer' | Out-Null
    Hk @{ action = 'window'; op = 'close'; window = 'scratch' } 'close Explorer' | Out-Null
} catch { Record 'shortcuts' $false $_ }
try {
    Add-Type -AssemblyName System.Drawing
    $png = Join-Path ([Environment]::GetFolderPath('UserProfile')) 'Downloads\hk-sandbox-test-4471.png'
    New-Item -ItemType Directory -Force (Split-Path $png) | Out-Null
    $bmp = New-Object Drawing.Bitmap 320, 200; $g = [Drawing.Graphics]::FromImage($bmp); $g.Clear([Drawing.Color]::SteelBlue)
    $g.DrawString('HK TEST 4471', (New-Object Drawing.Font('Segoe UI', 24)), [Drawing.Brushes]::White, 20, 70); $bmp.Save($png); $g.Dispose(); $bmp.Dispose()
    $o = Hk @{ action = 'open_app'; text = 'hk-sandbox-test-4471.png' } 'open a file by name'
    Start-Sleep -Milliseconds 2500
    Hk @{ action = 'screenshot'; save_to = (Join-Path $Results 'proof-file.png') } 'proof: file' | Out-Null
    $w = (Hk @{ action = 'list_windows' } 'windows after the file').text
    Record 'open by name: a file' ($w -match 'hk-sandbox-test-4471') 'a window shows the test picture' $o.ms
    Hk @{ action = 'window'; op = 'close'; window = 'hk-sandbox-test-4471' } 'close the viewer' | Out-Null
    $o = Hk @{ action = 'open_app'; text = 'Downloads' } 'open a known folder by name'
    Start-Sleep -Milliseconds 1200
    $w = (Hk @{ action = 'list_windows' } 'windows after Downloads').text
    Record 'open by name: Downloads' ($w -match '"Downloads( - File Explorer)?"') 'Explorer shows Downloads' $o.ms
    Hk @{ action = 'window'; op = 'close'; window = 'Downloads' } 'close Downloads' | Out-Null
    $o = Hk @{ action = 'open_app'; text = 'Bluetooth settings' } 'open a Settings page by name'
    Start-Sleep -Milliseconds 2000
    Hk @{ action = 'screenshot'; save_to = (Join-Path $Results 'proof-settings.png') } 'proof: settings' | Out-Null
    $w = (Hk @{ action = 'list_windows' } 'windows after Settings').text
    Info 'open by name: Bluetooth settings' ("Settings window: " + [bool]($w -match '"Settings"') + " (a sandbox may have no Settings app)")
    Hk @{ action = 'window'; op = 'close'; window = 'Settings' } 'close Settings' | Out-Null
} catch { Record 'open by name' $false $_ }

# ------------------------------------------------------------------------------ 7. what it costs
try {
    Start-Sleep -Seconds 5
    $idle = Cost $daemon.Id $IdleSeconds
    Info 'cost idle, right after work' ("{0}% CPU of one core, {1} MB private, {2} wake-ups/s over {3} s (the screen capture stays open 120 s after its last use)" -f $idle.cpu_pct, $idle.private_mb, $idle.wakeups_s, $IdleSeconds)
    # the loop refuses unless the form is in front
    Hk @{ action = 'window'; op = 'focus'; window = 'HK Test Form' } 'cost, focus the form' | Out-Null
    $busy = Start-Job -ScriptBlock { param($exe, $port, $data)
        $env:HEKATON_PORT = $port; $env:LOCALAPPDATA = $data; $env:HEKATON_ACKNOWLEDGED = '1'
        '{"action":"loop","steps":[{"action":"click_text","text":"Save","window":"HK Test Form"},{"action":"read_text","window":"HK Test Form"}],"repeat":200,"timeout":25,"shot":false}' | & $exe hk computer --json - | Out-Null
    } -ArgumentList $Exe, "$Port", $env:LOCALAPPDATA
    Start-Sleep -Seconds 2
    # not $work: PowerShell names ignore case, and $Work is this script's folder parameter
    $working = Cost $daemon.Id 20
    Wait-Job $busy -Timeout 30 | Out-Null; Remove-Job $busy -Force
    Info 'cost working (clicking and reading in a loop)' ("{0}% CPU of one core, {1} MB private, {2} wake-ups/s over 20 s" -f $working.cpu_pct, $working.private_mb, $working.wakeups_s)
    # what an always-on daemon costs most of the day: after the screen capture is let go
    Start-Sleep -Seconds 130
    $settled = Cost $daemon.Id 30
    Info 'cost idle, settled (2 min after the last step)' ("{0}% CPU of one core, {1} MB private, {2} wake-ups/s over 30 s" -f $settled.cpu_pct, $settled.private_mb, $settled.wakeups_s)
    $costs = [ordered]@{ idle = $idle; working = $working; settled = $settled }
} catch { Record 'cost' $false $_ }

# ------------------------------------------------------------------------------ end
Info 'not run here' 'voice wake and go away, Talk show-me and pace, jobs through Claude Code and Codex: they need Python, a model and a microphone'
try { Hk @{ action = 'window'; op = 'close'; window = 'HK Test Form' } 'close the test window' | Out-Null } catch {}
Stop-Process -Id $form.Id -Force -ErrorAction SilentlyContinue
& $Exe stop 2>&1 | Out-Null
Stop-Process -Id $daemon.Id -Force -ErrorAction SilentlyContinue

$passed = @($Checks | Where-Object { $_.pass -eq $true }).Count
$failed = @($Checks | Where-Object { $_.pass -eq $false }).Count
[ordered]@{ when = (Get-Date -Format s); build = (& $Exe --version 2>&1 | Out-String).Trim(); passed = $passed; failed = $failed; costs = $costs; checks = $Checks } |
    ConvertTo-Json -Depth 6 | Out-File (Join-Path $Results 'results.json') -Encoding utf8
$md = @("# Hekaton screen tests ($(Get-Date -Format 'yyyy-MM-dd HH:mm'))", '', "$passed passed, $failed failed.", '', '| Check | Result | Detail | ms |', '|---|---|---|---|')
foreach ($c in $Checks) { $md += "| $($c.check) | $(if ($c.pass -eq $true) { 'pass' } elseif ($c.pass -eq $false) { 'FAIL' } else { 'info' }) | $(($c.detail -replace '\|', '/') -replace "`r?`n", ' ') | $($c.ms) |" }
$md | Out-File (Join-Path $Results 'results.md') -Encoding utf8
Say "end: $passed passed, $failed failed"
'done' | Out-File (Join-Path $Results 'done.flag') -Encoding ascii
