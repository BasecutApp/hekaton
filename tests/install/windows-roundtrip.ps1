# Install, update and uninstall Hekaton in a throwaway Windows profile, the way a person would,
# and check each step. Nothing outside the throwaway folder changes, except one throwaway registry
# key (HKCU:\Software\HekatonInstallTest\<id>) that stands in for the PATH, sign-in and Installed
# apps lists, and is removed at the end.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tests\install\windows-roundtrip.ps1
#
# -Build    folder with the built hekaton.exe and hekatond.exe (default target\release)
# -Python   private: fetch a private Python as on a PC without one (default); system: use py
# -Way      line: the one-line install, irm | iex (default); winget: unzip the release and run
#           `hekaton.exe install --quiet` in it, which is what the winget manifest makes winget do
# -Keep     leave the throwaway folder for a look afterwards
#
# The fake AI apps: Claude Code and Hermes are small .cmd files that log what they are asked;
# Claude Desktop, Cursor and Codex are their config files, each with another server in it that
# must survive. The daemon runs on port 47899, so a real Hekaton on 47811 is not touched. The ear
# is set up but not started (it would open the microphone); its speech reader is loaded once
# offline instead, to show the setup works.
[CmdletBinding()]
param(
    [string]$Build = '',
    [ValidateSet('private', 'system')][string]$Python = 'private',
    [ValidateSet('line', 'winget')][string]$Way = 'line',
    [switch]$Keep
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = (Resolve-Path (Join-Path $here '..\..')).Path
if (-not $Build) { $Build = Join-Path $repoRoot 'target\release' }
$Build = (Resolve-Path $Build).Path
$id = [guid]::NewGuid().ToString('N').Substring(0, 8)
$root = Join-Path ([IO.Path]::GetTempPath()) "hekaton-roundtrip-$id"
$regTest = "HKCU:\Software\HekatonInstallTest\$id"
$results = New-Object System.Collections.Generic.List[object]
$times = [ordered]@{}

function Check([string]$what, [bool]$ok, [string]$detail = '') {
    $results.Add([pscustomobject]@{ ok = $ok; what = $what; detail = $detail })
    $mark = if ($ok) { 'pass' } else { 'FAIL' }
    Write-Host ("  [$mark] $what" + $(if ($detail) { ": $detail" } else { '' }))
}
function Mb([string]$path) {
    if (-not (Test-Path $path)) { return 0 }
    [math]::Round(((Get-ChildItem $path -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum) / 1MB, 1)
}

# --- the throwaway profile ------------------------------------------------------------------------
$profileDir = Join-Path $root 'profile'
$local = Join-Path $profileDir 'AppData\Local'
$roaming = Join-Path $profileDir 'AppData\Roaming'
$shims = Join-Path $root 'shims'
$dist = Join-Path $root 'dist'
$log = Join-Path $root 'apps.log'
foreach ($d in $local, $roaming, $shims, $dist, (Join-Path $roaming 'Claude'), (Join-Path $profileDir '.cursor'), (Join-Path $profileDir '.codex')) {
    New-Item -ItemType Directory -Force $d | Out-Null
}
foreach ($app in 'claude', 'hermes') {
    Set-Content (Join-Path $shims "$app.cmd") -Encoding ascii -Value "@echo $app %*>> `"$log`"`r`n@exit /b 0"
}
$other = '{"mcpServers": {"other": {"command": "other.exe"}}, "theme": "dark"}'
Set-Content (Join-Path $roaming 'Claude\claude_desktop_config.json') $other -Encoding ascii
Set-Content (Join-Path $profileDir '.cursor\mcp.json') $other -Encoding ascii
Set-Content (Join-Path $profileDir '.codex\config.toml') "model = `"gpt`"`n`n[mcp_servers.other]`ncommand = 'other.exe'`n" -Encoding ascii
# A speech reader another program already has: the uninstaller must leave it.
$hub = Join-Path $profileDir '.cache\huggingface\hub'
New-Item -ItemType Directory -Force (Join-Path $hub 'models--Systran--faster-whisper-small') | Out-Null
Set-Content (Join-Path $hub 'models--Systran--faster-whisper-small\keep.txt') 'not ours'

# --- the release, packed the way .github/workflows/release.yml packs it ------------------------------
$out = Join-Path $root 'hekaton-windows-x64'
New-Item -ItemType Directory $out | Out-Null
Copy-Item (Join-Path $Build 'hekaton.exe'), (Join-Path $Build 'hekatond.exe'), (Join-Path $repoRoot 'LICENSE') $out
Copy-Item (Join-Path $repoRoot 'install\install-windows.ps1'), (Join-Path $repoRoot 'install\uninstall-windows.ps1') $out
foreach ($d in 'ear', 'talk') {
    Copy-Item -Recurse (Join-Path $repoRoot $d) "$out\$d"
    Get-ChildItem "$out\$d" -Recurse -Force -Include '__pycache__', 'test_*.py', '*.pyc', '*.log' | Remove-Item -Recurse -Force
}
$zip = Join-Path $dist 'hekaton-windows-x64.zip'
Compress-Archive -Path "$out\*" -DestinationPath $zip
Copy-Item (Join-Path $repoRoot 'install\install-windows.ps1') $dist
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Set-Content (Join-Path $dist 'SHA256SUMS.txt') "$hash  hekaton-windows-x64.zip" -Encoding ascii
$times['zip_mb'] = [math]::Round((Get-Item $zip).Length / 1MB, 1)

# --- the environment every step runs in ------------------------------------------------------------
$envs = @{
    USERPROFILE = $profileDir; HOME = $profileDir; LOCALAPPDATA = $local; APPDATA = $roaming
    HEKATON_PORT = '47899'; HEKATON_INSTALL_REGISTRY = $regTest; HEKATON_INSTALL_NO_START = '1'
    HEKATON_INSTALL_BASE_URL = ([Uri]$dist).AbsoluteUri; HEKATON_INSTALL_QUIET = '1'
    HEKATON_INSTALL_PYTHON = $(if ($Python -eq 'private') { 'private' } else { '' })
    Path = "$env:SystemRoot\System32;$env:SystemRoot;$env:SystemRoot\System32\Wbem;$env:SystemRoot\System32\WindowsPowerShell\v1.0;$shims" +
           $(if ($Python -eq 'system') {
               # the py launcher cannot see installed Pythons under a swapped profile, so a python.exe on the PATH
               ';' + (Split-Path (@(Get-Command python.exe -All | Where-Object Source -notmatch 'WindowsApps')[0]).Source)
           } else { '' })
}
$saved = @{}
function Enter-Profile { foreach ($k in $envs.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $envs[$k]) } }
function Exit-Profile { foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) } }

$dest = Join-Path $local 'Programs\Hekaton'
$exe = Join-Path $dest 'hekaton.exe'
$venv = Join-Path $local 'hekaton-talk\venv'
$runKey = "$regTest\Software\Microsoft\Windows\CurrentVersion\Run"
$arpKey = "$regTest\Software\Microsoft\Windows\CurrentVersion\Uninstall\Hekaton"
function Own-Processes {
    Get-CimInstance Win32_Process | Where-Object {
        ([string]$_.ExecutablePath).StartsWith($root, [StringComparison]::OrdinalIgnoreCase) -or
        ([string]$_.CommandLine).IndexOf($root, [StringComparison]::OrdinalIgnoreCase) -ge 0
    } | Where-Object { $_.ProcessId -ne $PID }
}

$bridge = $null
# From here on, a program's warnings on stderr are not failures; the checks decide.
$ErrorActionPreference = 'Continue'
try {
    Enter-Profile
    # ============================== 1. install: the one line, as a person runs it ==================
    Write-Host "== 1. install ($Way, $Python Python) into $root"
    $env:HEKATON_INSTALL_VOICE = '1'
    $t = [Diagnostics.Stopwatch]::StartNew()
    if ($Way -eq 'winget') {
        $unpacked = Join-Path $root 'winget-temp'
        Expand-Archive $zip $unpacked
        & (Join-Path $unpacked 'hekaton.exe') install --quiet
    } else {
        $installLine = "irm '$($envs.HEKATON_INSTALL_BASE_URL)/install-windows.ps1' | iex"
        & powershell.exe -NoProfile -Command $installLine
    }
    $times['install_s'] = [math]::Round($t.Elapsed.TotalSeconds)
    Remove-Item Env:HEKATON_INSTALL_VOICE
    Check 'install finished' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE, $($times['install_s']) s"
    Check 'program in place' ((Test-Path $exe) -and (Test-Path "$dest\hekatond.exe") -and (Test-Path "$dest\ear\ear.py") -and (Test-Path "$dest\talk\talk.py") -and (Test-Path "$dest\uninstall-windows.ps1"))
    $path = (Get-ItemProperty "$regTest\Environment" -ErrorAction SilentlyContinue).Path
    Check 'on the PATH' (($path -split ';') -contains $dest) $path
    $arp = Get-ItemProperty $arpKey -ErrorAction SilentlyContinue
    Check 'in Installed apps' ($arp -and $arp.DisplayName -eq 'Hekaton' -and $arp.UninstallString -match 'uninstall-windows\.ps1') "version $($arp.DisplayVersion), $([math]::Round($arp.EstimatedSize / 1024)) MB"
    $run = (Get-ItemProperty $runKey -ErrorAction SilentlyContinue).'Hekaton ear'
    Check 'ear starts at sign-in' ([bool]($run -match 'pythonw\.exe.*ear\\ear\.py')) $run
    $logText = if (Test-Path $log) { Get-Content $log -Raw } else { '' }
    Check 'Claude Code connected' ($logText -match 'claude mcp add -s user hekaton -- .*hekaton\.exe mcp')
    Check 'Hermes connected' ($logText -match 'hermes mcp add hekaton --command .*hekaton\.exe --args mcp')
    $desk = Get-Content (Join-Path $roaming 'Claude\claude_desktop_config.json') -Raw | ConvertFrom-Json
    Check 'Claude Desktop connected, other server kept' ($desk.mcpServers.hekaton.command -eq $exe -and $desk.mcpServers.other -and $desk.theme -eq 'dark')
    $cur = Get-Content (Join-Path $profileDir '.cursor\mcp.json') -Raw | ConvertFrom-Json
    Check 'Cursor connected' ($cur.mcpServers.hekaton.command -eq $exe -and $cur.mcpServers.other)
    $codex = Get-Content (Join-Path $profileDir '.codex\config.toml') -Raw
    Check 'Codex connected' ($codex -match '\[mcp_servers\.hekaton\]' -and $codex -match '\[mcp_servers\.other\]')
    Check 'voice: Python setup ready' (Test-Path "$venv\ready")
    $privatePy = Test-Path (Join-Path $local 'hekaton-talk\python')
    Check "voice: $(if ($Python -eq 'private') { 'private Python fetched' } else { 'the PC''s own Python used' })" ($privatePy -eq ($Python -eq 'private'))
    $models = @(Get-ChildItem $hub -Directory | Where-Object Name -match 'faster-whisper-(tiny|base)$')
    Check 'voice: small speech readers fetched' ($models.Count -eq 2) (($models | ForEach-Object Name) -join ', ')
    $rec = Get-Content "$dest\installed.json" -Raw | ConvertFrom-Json
    Check 'record lists only the readers it fetched' (@($rec.models).Count -eq 2 -and -not (@($rec.models) -match 'small'))
    $times['program_mb'] = Mb $dest
    $times['venv_mb'] = Mb $venv
    $times['private_python_mb'] = Mb (Join-Path $local 'hekaton-talk\python')
    foreach ($m in $models) { $times["model_$($m.Name -replace '.*-','')_mb"] = Mb $m.FullName }

    # The ear's setup works: its packages load and the small reader reads a second of silence offline.
    $smoke = Join-Path $root 'smoke.py'
    Set-Content $smoke -Encoding ascii -Value @'
import os, time, numpy as np
os.environ["HF_HUB_OFFLINE"] = "1"
import sounddevice, PySide6
from faster_whisper import WhisperModel
t = time.time(); m = WhisperModel("tiny", device="cpu", compute_type="int8", cpu_threads=2)
parts, _ = m.transcribe(np.zeros(16000, np.float32), language="en")
print("ok", round(time.time() - t, 2), repr(" ".join(p.text for p in parts)))
'@
    $smokeOut = & "$venv\Scripts\python.exe" -I $smoke 2>&1 | Select-Object -Last 1
    Check 'voice: ear packages load, tiny reader works offline' ([string]$smokeOut -match '^ok') ([string]$smokeOut)
    $site = Join-Path $venv 'Lib\site-packages'
    if (Test-Path $site) {
        $parts = foreach ($d in Get-ChildItem $site -Directory) { [pscustomobject]@{ n = $d.Name; mb = [double](Mb $d.FullName) } }
        $top = @($parts | Sort-Object mb -Descending | Select-Object -First 6)
        Write-Host ('  biggest in the voice setup: ' + (($top | ForEach-Object { "$($_.n) $($_.mb) MB" }) -join ', '))
    }
    $help = & "$venv\Scripts\python.exe" "$dest\ear\ear.py" --help 2>&1 | Out-String
    Check 'voice: ear.py starts' ($help -match 'usage')

    # ============================== 2. update, while an AI app holds the program open ===============
    Write-Host '== 2. update'
    $cfgFile = Join-Path $local 'hekaton\config.json'
    New-Item -ItemType Directory -Force (Split-Path $cfgFile) | Out-Null
    Set-Content $cfgFile '{"voice": true, "ask_first": "each", "max_image_px": 768}' -Encoding ascii
    Set-Content (Join-Path $local 'hekaton\acknowledged.json') '{"test": true}' -Encoding ascii
    # An AI app's bridge: `hekaton.exe mcp` with its input held open, so the program file is in use.
    $psi = New-Object Diagnostics.ProcessStartInfo $exe, 'mcp'
    $psi.UseShellExecute = $false; $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.CreateNoWindow = $true
    $bridge = [Diagnostics.Process]::Start($psi)
    & $exe start 2>&1 | Out-Null
    Start-Sleep 2
    $daemonBefore = @(Own-Processes | Where-Object Name -eq 'hekatond.exe' | ForEach-Object ProcessId)
    $t = [Diagnostics.Stopwatch]::StartNew()
    & $exe update
    $times['update_s'] = [math]::Round($t.Elapsed.TotalSeconds)
    Check 'update finished' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE, $($times['update_s']) s"
    Check 'settings and answers kept' (((Get-Content $cfgFile -Raw) -match '"each"') -and (Test-Path (Join-Path $local 'hekaton\acknowledged.json')))
    Start-Sleep 2
    $daemonAfter = @(Own-Processes | Where-Object Name -eq 'hekatond.exe' | ForEach-Object ProcessId)
    Check 'daemon restarted (new process)' ($daemonAfter.Count -eq 1 -and ($daemonBefore -notcontains $daemonAfter[0])) "before $($daemonBefore -join ','), after $($daemonAfter -join ',')"
    $status = & $exe status 2>&1 | Out-String
    Check 'daemon answers after update' ($LASTEXITCODE -eq 0) (($status -split "`n")[0].Trim())
    Check 'program swapped while in use (old copy set aside)' ([bool](Get-ChildItem $dest -Filter 'hekaton.exe.old-*'))
    Check 'the AI app''s bridge kept running through the update' (-not $bridge.HasExited)
    Check 'voice setup kept, not rebuilt' (Test-Path "$venv\ready")

    # ============================== 3. uninstall, everything ======================================
    Write-Host '== 3. uninstall'
    Set-Content $log '' -Encoding ascii
    $t = [Diagnostics.Stopwatch]::StartNew()
    & $exe uninstall --remove-settings
    $times['uninstall_s'] = [math]::Round($t.Elapsed.TotalSeconds)
    Check 'uninstall finished' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE, $($times['uninstall_s']) s"
    for ($i = 0; $i -lt 20 -and (Test-Path $dest); $i++) { Start-Sleep 1 }
    Check 'program folder gone' (-not (Test-Path $dest))
    Check 'Python setup gone' (-not (Test-Path $venv) -and -not (Test-Path (Join-Path $local 'hekaton-talk\python')))
    Check 'settings gone (asked for)' (-not (Test-Path (Join-Path $local 'hekaton')) -and -not (Test-Path (Join-Path $local 'hekaton-talk')))
    $left = @(Get-ChildItem $hub -Directory | ForEach-Object Name)
    Check 'fetched readers gone, the other program''s reader kept' (($left -join ',') -eq 'models--Systran--faster-whisper-small') ($left -join ', ')
    $path = (Get-ItemProperty "$regTest\Environment" -ErrorAction SilentlyContinue).Path
    Check 'off the PATH' (-not (($path -split ';') -contains $dest))
    Check 'out of Installed apps' (-not (Test-Path $arpKey))
    Check 'no sign-in entry' (-not (Get-ItemProperty $runKey -ErrorAction SilentlyContinue).'Hekaton ear')
    $logText = Get-Content $log -Raw
    Check 'Claude Code and Hermes disconnected' ($logText -match 'claude mcp remove hekaton -s user' -and $logText -match 'hermes mcp remove hekaton')
    $desk = Get-Content (Join-Path $roaming 'Claude\claude_desktop_config.json') -Raw | ConvertFrom-Json
    $cur = Get-Content (Join-Path $profileDir '.cursor\mcp.json') -Raw | ConvertFrom-Json
    Check 'Claude Desktop and Cursor: ours gone, other kept' (-not $desk.mcpServers.hekaton -and $desk.mcpServers.other -and -not $cur.mcpServers.hekaton -and $cur.mcpServers.other)
    $codex = Get-Content (Join-Path $profileDir '.codex\config.toml') -Raw
    Check 'Codex: ours gone, other kept' ($codex -notmatch 'hekaton' -and $codex -match '\[mcp_servers\.other\]')
    Start-Sleep 1
    $running = @(Own-Processes)
    Check 'nothing left running' ($running.Count -eq 0) (($running | ForEach-Object { "$($_.Name) $($_.ProcessId)" }) -join ', ')
}
finally {
    Exit-Profile
    Own-Processes | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Remove-Item -Recurse -Force "HKCU:\Software\HekatonInstallTest\$id" -ErrorAction SilentlyContinue
    if (-not (Get-ChildItem 'HKCU:\Software\HekatonInstallTest' -ErrorAction SilentlyContinue)) {
        Remove-Item 'HKCU:\Software\HekatonInstallTest' -ErrorAction SilentlyContinue
    }
    if (-not $Keep) {
        Start-Sleep 1
        Add-Type -AssemblyName Microsoft.VisualBasic
        try {
            [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($root, 'OnlyErrorDialogs', 'SendToRecycleBin')
        } catch { Write-Host "Could not move $root to the Recycle Bin: $_" }
    }
}

$failed = @($results | Where-Object { -not $_.ok }).Count
Write-Host ''
Write-Host "Checks: $($results.Count - $failed) pass, $failed fail"
$times.GetEnumerator() | ForEach-Object { Write-Host "  $($_.Key) = $($_.Value)" }
if ($failed) { exit 1 }
