# Install or update Hekaton on Windows. One line in PowerShell, no admin, no Rust:
#
#   irm https://github.com/basecutapp/hekaton/releases/latest/download/install-windows.ps1 | iex
#
# What it does, in order:
#   1. Downloads hekaton-windows-x64.zip and checks it against SHA256SUMS.txt (and against
#      $env:HEKATON_SHA256 when you set it to the hash published in the README).
#   2. Puts Hekaton in %LOCALAPPDATA%\Programs\Hekaton, adds that folder to your PATH and adds
#      "Hekaton" to Settings > Apps > Installed apps, where Uninstall takes it all out again.
#   3. Adds Hekaton to the AI apps it finds (Claude Code, Claude Desktop, Codex and the ChatGPT
#      desktop app, Hermes, Cursor).
#   4. The first time: shows the safety notice and asks 4 short setup questions.
#   5. If you want voice: sets up the ear ("hey Hekaton") and Talk. That needs Python; it uses
#      Python 3.11 to 3.14 when you have it, and otherwise fetches a private copy that only
#      Hekaton uses. It fetches the two small speech readers (about 220 MB) and starts the ear
#      when you sign in. The big reader is only fetched on first use, when the graphics card has room.
#
# Run the same line again to update: settings and answers stay. `hekaton update` does the same, and
# `hekaton uninstall` (or Settings > Apps) removes everything this added.
#
# Options (as environment variables, because `irm | iex` cannot pass arguments):
#   HEKATON_VERSION=v0.7.0       a release (default: the newest)
#   HEKATON_SHA256=<hash>        refuse a download that does not match this hash
#   HEKATON_INSTALL_VOICE=1 / 0  set up voice / skip it, without asking
#   HEKATON_INSTALL_QUIET=1      ask nothing (the safety notice then waits for `hekaton acknowledge`)
[CmdletBinding()]
param(
    # A folder with the unpacked release (winget, tests). Without it the release is downloaded.
    [string]$Source = $env:HEKATON_INSTALL_SOURCE,
    [switch]$Update,
    [switch]$VoiceOnly,
    [switch]$Voice,
    [switch]$NoVoice,
    [switch]$Quiet
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
if ($env:HEKATON_INSTALL_QUIET -eq '1') { $Quiet = $true }
if ($env:HEKATON_INSTALL_VOICE -eq '1') { $Voice = $true }
if ($env:HEKATON_INSTALL_VOICE -eq '0') { $NoVoice = $true }

$repo = 'basecutapp/hekaton'
$version = if ($env:HEKATON_VERSION) { $env:HEKATON_VERSION } else { 'latest' }
$base = if ($env:HEKATON_INSTALL_BASE_URL) { $env:HEKATON_INSTALL_BASE_URL.TrimEnd('/') }  # tests
        elseif ($version -eq 'latest') { "https://github.com/$repo/releases/latest/download" }
        else { "https://github.com/$repo/releases/download/$version" }
$dest = if ($env:HEKATON_INSTALL_DIR) { $env:HEKATON_INSTALL_DIR.TrimEnd('\') }
        else { Join-Path $env:LOCALAPPDATA 'Programs\Hekaton' }
$exe = Join-Path $dest 'hekaton.exe'
$dataDir = Join-Path $env:LOCALAPPDATA 'hekaton'
$talkHome = Join-Path $env:LOCALAPPDATA 'hekaton-talk'
$venv = Join-Path $talkHome 'venv'
$record = Join-Path $dest 'installed.json'
# Tests point this at a throwaway registry key, so a test install never touches the real PATH,
# sign-in list or Installed apps list.
$reg = if ($env:HEKATON_INSTALL_REGISTRY) { $env:HEKATON_INSTALL_REGISTRY.TrimEnd('\') } else { 'HKCU:' }
$runKey = "$reg\Software\Microsoft\Windows\CurrentVersion\Run"
$arpKey = "$reg\Software\Microsoft\Windows\CurrentVersion\Uninstall\Hekaton"
# uv (by Astral) fetches a private Python when this PC has none. Pinned, and checked by hash.
$uvVersion = '0.14.0'
$uvSha256 = '4599e5fcab7f4eb1c1524c2ead0a95f825971b5d32015cdc22477193b4b7e27f'
$clock = [Diagnostics.Stopwatch]::StartNew()
$work = Join-Path ([IO.Path]::GetTempPath()) ("hekaton-install-" + [guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null

function Say([string]$text) { Write-Host "==> $text" }

# Delete a folder tree. Not Remove-Item with -Recurse: in Windows PowerShell 5.1 it follows folder
# links (junctions), and the private Python has one, so it could delete through it or stop on a
# prompt. rd removes a link without following it.
function Remove-Tree([string]$path) {
    if ($path -and (Test-Path -LiteralPath $path)) { & cmd.exe /d /c "rd /s /q `"$path`" >nul 2>nul" }
}

# Run a program and drop its output. In Windows PowerShell 5.1, redirecting a program's error
# output turns each line into an error, which would stop this script; here they are only dropped.
function Invoke-Quiet([string]$file, [string[]]$arguments) {
    $ErrorActionPreference = 'Continue'
    & $file @arguments *> $null
    return $LASTEXITCODE
}

function Get-Mb([string[]]$paths) {
    $bytes = 0
    foreach ($p in $paths) {
        if ($p -and (Test-Path $p)) {
            $bytes += (Get-ChildItem $p -Recurse -Force -File -ErrorAction SilentlyContinue |
                       Measure-Object Length -Sum).Sum
        }
    }
    [math]::Round($bytes / 1MB)
}

function Read-Record {
    if (Test-Path $record) {
        try { return Get-Content $record -Raw | ConvertFrom-Json } catch { }
    }
    return $null
}

# Hekaton's own processes: the daemon and helpers in the program folder, and the ear and Talk
# (Python running a script from the program folder). Never this script or what started it.
function Get-OwnProcesses {
    $all = @(Get-CimInstance Win32_Process)
    $keep = @{}
    $id = $PID
    while ($id -and -not $keep.ContainsKey($id)) {
        $keep[$id] = $true
        $id = ($all | Where-Object { $_.ProcessId -eq $id } | Select-Object -First 1).ParentProcessId
    }
    $roots = @("$dest\", "$talkHome\", (Join-Path $env:LOCALAPPDATA 'hekaton-ear\'))
    $all | Where-Object {
        if ($keep.ContainsKey($_.ProcessId)) { return $false }
        $path = [string]$_.ExecutablePath
        $line = [string]$_.CommandLine
        foreach ($r in $roots) {
            if ($path.StartsWith($r, [StringComparison]::OrdinalIgnoreCase)) { return $true }
        }
        return ($line.IndexOf("$dest\ear\", [StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $line.IndexOf("$dest\talk\", [StringComparison]::OrdinalIgnoreCase) -ge 0)
    }
}

function Set-UserPath([string]$add) {
    if ($env:HEKATON_INSTALL_REGISTRY) {
        New-Item -Force "$reg\Environment" | Out-Null
        $path = (Get-ItemProperty "$reg\Environment" -ErrorAction SilentlyContinue).Path
    } else {
        $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    }
    if (($path -split ';') -contains $add) { return $false }
    $new = ([string]$path).TrimEnd(';') + ";$add"
    $new = $new.TrimStart(';')
    if ($env:HEKATON_INSTALL_REGISTRY) {
        Set-ItemProperty "$reg\Environment" Path $new
    } else {
        [Environment]::SetEnvironmentVariable('Path', $new, 'User')
    }
    return $true
}

function Get-Release {
    if ($Source) { return (Resolve-Path $Source).Path.TrimEnd('\') }
    Say "Downloading Hekaton ($version)"
    $zip = Join-Path $work 'hekaton-windows-x64.zip'
    Invoke-WebRequest "$base/hekaton-windows-x64.zip" -OutFile $zip -UseBasicParsing
    # Saved to a file and read as text: GitHub serves release assets as bytes, not a string.
    $sumsFile = Join-Path $work 'SHA256SUMS.txt'
    Invoke-WebRequest "$base/SHA256SUMS.txt" -OutFile $sumsFile -UseBasicParsing
    Say 'Checking the download'
    $line = Get-Content $sumsFile | Where-Object { $_ -match '\shekaton-windows-x64\.zip\s*$' } | Select-Object -First 1
    $want = if ($line) { ($line.Trim() -split '\s+')[0] } else { '' }
    $got = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    if (-not $want -or $want.Trim().ToLower() -ne $got) {
        throw 'The download does not match SHA256SUMS.txt; nothing was installed.'
    }
    # SHA256SUMS.txt comes from the same release as the zip, so it only catches a broken download.
    # The README publishes each release's hash separately; HEKATON_SHA256 checks against that one.
    if ($env:HEKATON_SHA256) {
        if ($env:HEKATON_SHA256.Trim().ToLower() -ne $got) {
            throw 'The download does not match HEKATON_SHA256; nothing was installed.'
        }
        Say 'The download matches HEKATON_SHA256'
    } else {
        Write-Host "    SHA-256 of the download: $got (the README lists it for each release)"
    }
    $unz = Join-Path $work 'release'
    Expand-Archive -Path $zip -DestinationPath $unz -Force
    return $unz
}

# Copy the release into the program folder. A file in use (an AI app still runs the old
# `hekaton.exe mcp`) is renamed aside first, which Windows allows, so no app has to be closed.
function Copy-Release([string]$src) {
    if ($src -ieq $dest) { return }
    New-Item -ItemType Directory -Force $dest | Out-Null
    Get-ChildItem $dest -Filter '*.old-*' -Force -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
    foreach ($dir in 'ear', 'talk') { Remove-Tree "$dest\$dir" }
    foreach ($item in Get-ChildItem $src -Force) {
        $target = Join-Path $dest $item.Name
        if ($item.PSIsContainer) {
            Copy-Item -Recurse -Force $item.FullName $target
            continue
        }
        try {
            Copy-Item -Force $item.FullName $target
        } catch {
            Rename-Item $target ("$($item.Name).old-" + [DateTime]::Now.Ticks)
            Copy-Item -Force $item.FullName $target
        }
    }
}

# A Python 3.11 to 3.14 already on this PC, as the words to start it: the py launcher first, then a
# python.exe on the PATH. The speech packages have no build for Python 3.15 yet.
function Find-Python {
    if ($env:HEKATON_INSTALL_PYTHON -eq 'private') { return }
    $found = $null
    if (Get-Command py -ErrorAction SilentlyContinue) {
        foreach ($v in '3.11', '3.14', '3.12', '3.13') {  # the last one found wins
            if ((Invoke-Quiet 'py' @("-$v", '-c', '')) -eq 0) { $found = @('py', "-$v") }
        }
    }
    if (-not $found) {
        foreach ($c in @(Get-Command python.exe -All -ErrorAction SilentlyContinue)) {
            if ($c.Source -match '\\WindowsApps\\') { continue }  # the stand-in that opens the Store
            $check = 'import sys; sys.exit(0 if (3, 11) <= sys.version_info[:2] <= (3, 14) else 1)'
            if ((Invoke-Quiet $c.Source @('-c', $check)) -eq 0) { $found = @($c.Source); break }
        }
    }
    return $found
}

function Get-Uv {
    Say "Fetching uv $uvVersion, which sets up a private Python for Hekaton (16 MB)"
    $zip = Join-Path $work 'uv.zip'
    Invoke-WebRequest "https://github.com/astral-sh/uv/releases/download/$uvVersion/uv-x86_64-pc-windows-msvc.zip" -OutFile $zip -UseBasicParsing
    if ((Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() -ne $uvSha256) {
        throw 'The uv download does not match its known hash; voice was not set up.'
    }
    Expand-Archive -Path $zip -DestinationPath (Join-Path $work 'uv') -Force
    return (Join-Path $work 'uv\uv.exe')
}

function Install-Voice($rec) {
    $req = Join-Path $dest 'talk\requirements.txt'
    $hash = (Get-FileHash $req -Algorithm SHA256).Hash
    $ready = Join-Path $venv 'ready'
    $py = Join-Path $venv 'Scripts\python.exe'
    $have = (Test-Path $ready) -and (Test-Path $py) -and ((Get-Content $ready -Raw) -match $hash)
    if (-not $have) {
        $base = @(Find-Python)
        if ($base.Count -gt 0) {
            $baseArgs = @($base | Select-Object -Skip 1)
            Say "Setting up voice with the Python on this PC (Python packages, about 2 minutes)"
            & $base[0] @baseArgs -m venv --clear $venv
            if ($LASTEXITCODE -ne 0) { throw 'Could not make the Python setup for voice.' }
            & $py -m pip install -q --disable-pip-version-check --no-cache-dir -r $req
            if ($LASTEXITCODE -ne 0) { throw 'Could not install the speech packages. Check your connection, then run: hekaton update' }
        } else {
            $uv = Get-Uv
            $env:UV_PYTHON_INSTALL_DIR = Join-Path $talkHome 'python'
            $env:UV_CACHE_DIR = Join-Path $work 'uv-cache'
            Say 'Setting up voice with a private Python 3.12 (Python and packages, about 2 minutes)'
            & $uv venv --quiet --clear --python 3.12 --python-preference only-managed $venv
            if ($LASTEXITCODE -ne 0) { throw 'Could not make the Python setup for voice.' }
            & $uv pip install --quiet --python $py -r $req
            if ($LASTEXITCODE -ne 0) { throw 'Could not install the speech packages. Check your connection, then run: hekaton update' }
            $rec.python = $env:UV_PYTHON_INSTALL_DIR
        }
        Set-Content $ready "ok`n$hash"
    }
    $rec.venv = $venv

    # The two small speech readers, so "hey Hekaton" works at once and offline. Only the ones this
    # fetched are listed for the uninstaller: the speech cache can be shared with other programs.
    Say 'Fetching the small speech readers (tiny and base, about 220 MB, once)'
    $fetch = Join-Path $work 'fetch.py'
    Set-Content $fetch -Encoding ascii -Value @'
import json, os, sys
from huggingface_hub import constants
from faster_whisper.utils import _MODELS, download_model
cache, fetched = constants.HF_HUB_CACHE, []
for name in sys.argv[1:]:
    folder = os.path.join(cache, "models--" + _MODELS[name].replace("/", "--"))
    had = os.path.isdir(folder)
    download_model(name)
    if not had:
        fetched.append(folder)
print(json.dumps({"fetched": fetched}))
'@
    $env:HF_HUB_DISABLE_SYMLINKS_WARNING = '1'
    $env:HF_HUB_DISABLE_PROGRESS_BARS = '1'
    $out = & $py -I $fetch tiny base
    if ($LASTEXITCODE -ne 0) { throw 'Could not fetch the speech readers. Check your connection, then run: hekaton update' }
    $models = @($rec.models) + @(($out | Select-Object -Last 1 | ConvertFrom-Json).fetched) |
              Where-Object { $_ } | Select-Object -Unique
    $rec.models = @($models)

    # The ear starts when you sign in, asleep until it hears "hey Hekaton".
    $pyw = Join-Path $venv 'Scripts\pythonw.exe'
    New-Item -Force $runKey -ErrorAction SilentlyContinue | Out-Null
    Set-ItemProperty $runKey 'Hekaton ear' "`"$pyw`" `"$dest\ear\ear.py`""
    $rec.earAtLogin = $true
    if ($env:HEKATON_INSTALL_NO_START -ne '1') {
        Start-Process $pyw -ArgumentList "`"$dest\ear\ear.py`"" -WorkingDirectory "$dest\ear" -WindowStyle Hidden
        Say 'The ear is on. Say "hey Hekaton", then what you want.'
    }
}

function Write-InstalledApp($rec) {
    $ver = ((& $exe --version) -split ' ')[0]
    $kb = [int](((Get-Mb @($dest, $rec.venv, $rec.python)) + (Get-Mb @($rec.models))) * 1024)
    New-Item -Force $arpKey | Out-Null
    $uninstall = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$dest\uninstall-windows.ps1`""
    $values = @{
        DisplayName = 'Hekaton'; DisplayVersion = $ver; Publisher = 'Basecut'
        DisplayIcon = $exe; InstallLocation = $dest
        UninstallString = $uninstall; QuietUninstallString = "$uninstall -Quiet"
        URLInfoAbout = "https://github.com/$repo"
    }
    foreach ($k in $values.Keys) { Set-ItemProperty $arpKey $k $values[$k] }
    foreach ($k in 'NoModify', 'NoRepair') { Set-ItemProperty $arpKey $k 1 -Type DWord }
    Set-ItemProperty $arpKey EstimatedSize $kb -Type DWord
    return $ver
}

try {
    $old = Read-Record
    $rec = [pscustomobject]@{
        dest = $dest; pathAdded = $false; venv = $null; python = $null; models = @(); earAtLogin = $false
    }
    if ($old) {
        foreach ($k in 'pathAdded', 'venv', 'python', 'earAtLogin') { if ($old.$k) { $rec.$k = $old.$k } }
        $rec.models = @($old.models | Where-Object { $_ })
    }
    $wasInstalled = Test-Path $exe

    if (-not $VoiceOnly) {
        $src = Get-Release
        if ($wasInstalled) {
            Say 'Stopping Hekaton for the update (settings and answers stay)'
            Invoke-Quiet $exe @('stop') | Out-Null
            Get-OwnProcesses | Where-Object { [string]$_.CommandLine -notmatch '\smcp(\s|$)' } |
                ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
            Start-Sleep -Milliseconds 500
        }
        Say "Putting Hekaton in $dest"
        Copy-Release $src
        if (Set-UserPath $dest) { $rec.pathAdded = $true; Say 'Added it to your PATH' }
        if (($env:Path -split ';') -notcontains $dest) { $env:Path = "$env:Path;$dest" }
        Write-InstalledApp $rec | Out-Null
        $rec | ConvertTo-Json | Set-Content $record

        Say 'Adding Hekaton to your AI apps'
        & $exe connect
        $global:LASTEXITCODE = 0

        $acknowledged = Test-Path (Join-Path $dataDir 'acknowledged.json')
        if (-not $acknowledged -and -not $Quiet -and -not [Console]::IsInputRedirected) {
            Write-Host ''
            $env:HEKATON_INSTALL_RUNNING = '1'
            & $exe acknowledge
            Remove-Item Env:HEKATON_INSTALL_RUNNING -ErrorAction SilentlyContinue
        }
    }

    $config = $null
    $configFile = Join-Path $dataDir 'config.json'
    if (Test-Path $configFile) { try { $config = Get-Content $configFile -Raw | ConvertFrom-Json } catch { } }
    $wantVoice = if ($NoVoice) { $false }
                 elseif ($Voice -or $VoiceOnly) { $true }
                 else { ($config -and $config.voice -eq $true) -or [bool]$rec.venv }
    # Voice stays on through an update: Install-Voice only adds what is missing and starts the ear again.
    if ($wantVoice) { Install-Voice $rec }
    $ver = Write-InstalledApp $rec
    $rec | ConvertTo-Json | Set-Content $record
    if ($wasInstalled -and -not $VoiceOnly) {
        Invoke-Quiet $exe @('start') | Out-Null
    }

    $program = Get-Mb @($dest)
    $voiceMb = Get-Mb @($rec.venv, $rec.python)
    $modelMb = Get-Mb @($rec.models)
    Write-Host ''
    if ($VoiceOnly) { Write-Host 'Voice is set up.' }
    elseif ($wasInstalled) { Write-Host "Hekaton is updated to $ver. Your settings and answers are kept." }
    else { Write-Host "Hekaton $ver is installed." }
    Write-Host ("Disk: program $program MB" + $(if ($rec.venv) { ", voice $voiceMb MB, speech readers $modelMb MB" } else { '' }) +
                ". Took $([math]::Round($clock.Elapsed.TotalSeconds)) s.")
    Write-Host ''
    Write-Host 'Now open your AI app (Claude, ChatGPT, Codex, Cursor) and ask it to do something on this computer.'
    if (-not $rec.venv) { Write-Host 'Want to talk to it? Run  hekaton setup  and say yes to voice.' }
    if (-not (Test-Path (Join-Path $dataDir 'acknowledged.json'))) {
        Write-Host 'Before the first use, read the safety notice:  hekaton acknowledge'
    }
    Write-Host 'Later: hekaton update, hekaton uninstall (or Settings > Apps > Installed apps).'
}
finally {
    Remove-Tree $work
}
