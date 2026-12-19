# Remove Hekaton from this PC: everything install-windows.ps1 added.
#
#   hekaton uninstall                    (or Settings > Apps > Installed apps > Hekaton > Uninstall)
#   hekaton uninstall --remove-settings  also delete your settings, answers and logs
#
# It takes Hekaton out of your AI apps, stops the daemon, the ear and Talk (and any AI app's
# `hekaton.exe mcp` bridge), removes the sign-in entry for the ear, the PATH entry, the
# Installed apps entry, the program folder, the Python setup for voice, and the speech readers
# the installer fetched. Speech readers that were there before Hekaton stay. Settings and answers
# (%LOCALAPPDATA%\hekaton, %LOCALAPPDATA%\hekaton-talk) stay unless you say to delete them.
[CmdletBinding()]
param(
    [switch]$RemoveSettings,
    [switch]$KeepSettings,
    [switch]$Quiet
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$dest = if ($env:HEKATON_INSTALL_DIR) { $env:HEKATON_INSTALL_DIR.TrimEnd('\') }
        elseif ($PSScriptRoot -and (Test-Path (Join-Path $PSScriptRoot 'hekaton.exe'))) { $PSScriptRoot.TrimEnd('\') }
        else { Join-Path $env:LOCALAPPDATA 'Programs\Hekaton' }
$exe = Join-Path $dest 'hekaton.exe'
$dataDir = Join-Path $env:LOCALAPPDATA 'hekaton'
$talkHome = Join-Path $env:LOCALAPPDATA 'hekaton-talk'
$earHome = Join-Path $env:LOCALAPPDATA 'hekaton-ear'
$reg = if ($env:HEKATON_INSTALL_REGISTRY) { $env:HEKATON_INSTALL_REGISTRY.TrimEnd('\') } else { 'HKCU:' }
$runKey = "$reg\Software\Microsoft\Windows\CurrentVersion\Run"
$arpKey = "$reg\Software\Microsoft\Windows\CurrentVersion\Uninstall\Hekaton"

function Say([string]$text) { Write-Host "==> $text" }

# Not Remove-Item with -Recurse: in Windows PowerShell 5.1 it follows folder links (junctions),
# and the private Python has one. rd removes a link without following it.
function Remove-Folder([string]$path, [switch]$Quiet) {
    if ($path -and (Test-Path -LiteralPath $path)) {
        & cmd.exe /d /c "rd /s /q `"$path`" >nul 2>nul"
        if (-not $Quiet -and (Test-Path -LiteralPath $path)) { Write-Host "    Could not remove all of $path (a file is in use)" }
    }
}

# Run a program and drop its output. In Windows PowerShell 5.1, redirecting a program's error
# output turns each line into an error, which would stop this script; here they are only dropped.
function Invoke-Quiet([string]$file, [string[]]$arguments) {
    $ErrorActionPreference = 'Continue'
    & $file @arguments *> $null
    return $LASTEXITCODE
}

# This script and what started it (for example `hekaton uninstall`) are left running; the rest of
# Hekaton's processes are stopped.
function Get-OwnProcesses {
    $all = @(Get-CimInstance Win32_Process)
    $keep = @{}
    $id = $PID
    while ($id -and -not $keep.ContainsKey($id)) {
        $keep[$id] = $true
        $id = ($all | Where-Object { $_.ProcessId -eq $id } | Select-Object -First 1).ParentProcessId
    }
    $roots = @("$dest\", "$talkHome\", "$earHome\")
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

$record = $null
if (Test-Path (Join-Path $dest 'installed.json')) {
    try { $record = Get-Content (Join-Path $dest 'installed.json') -Raw | ConvertFrom-Json } catch { }
}

if (-not $RemoveSettings -and -not $KeepSettings -and -not $Quiet -and -not [Console]::IsInputRedirected) {
    $answer = Read-Host 'Also delete your Hekaton settings, answers and logs? [y/N]'
    $RemoveSettings = $answer -match '^\s*y'
}

if (Test-Path $exe) {
    Say 'Taking Hekaton out of your AI apps'
    & $exe disconnect
    Say 'Stopping Hekaton'
    Invoke-Quiet $exe @('stop') | Out-Null
}
Get-OwnProcesses | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
Start-Sleep -Milliseconds 500

Say 'Removing the sign-in entry, the PATH entry and the Installed apps entry'
Remove-ItemProperty $runKey 'Hekaton ear' -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force $arpKey -ErrorAction SilentlyContinue
if ($env:HEKATON_INSTALL_REGISTRY) {
    $path = (Get-ItemProperty "$reg\Environment" -ErrorAction SilentlyContinue).Path
} else {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
}
if ($path -and (($path -split ';') -contains $dest)) {
    $new = (($path -split ';') | Where-Object { $_ -and $_ -ne $dest }) -join ';'
    if ($env:HEKATON_INSTALL_REGISTRY) { Set-ItemProperty "$reg\Environment" Path $new }
    else { [Environment]::SetEnvironmentVariable('Path', $new, 'User') }
}

Say 'Removing the Python setup for voice and the speech readers Hekaton fetched'
Remove-Folder (Join-Path $talkHome 'venv')
Remove-Folder (Join-Path $talkHome 'python')
Remove-Folder (Join-Path $earHome 'venv')
if ($record) {
    foreach ($m in @($record.models)) {
        if ($m -notmatch 'models--') { continue }
        Remove-Folder $m
        # the speech cache's lock folder for it, and the lock list when nothing else is in it
        $locks = Join-Path (Split-Path $m) '.locks'
        Remove-Folder (Join-Path $locks (Split-Path $m -Leaf))
        if ((Test-Path $locks) -and -not (Get-ChildItem $locks -Force)) { Remove-Folder $locks }
    }
}

if ($RemoveSettings) {
    Say 'Removing your settings, answers and logs'
    Remove-Folder $dataDir
    Remove-Folder $talkHome
    Remove-Folder $earHome
}

Say "Removing $dest"
Set-Location ([IO.Path]::GetTempPath())
Remove-Folder $dest -Quiet
if (Test-Path $dest) {
    # `hekaton uninstall` itself runs from this folder: finish once it has exited.
    $cmd = "for (`$i = 0; `$i -lt 60; `$i++) { cmd.exe /d /c 'rd /s /q `"$dest`" >nul 2>nul'; if (-not (Test-Path '$dest')) { break }; Start-Sleep 1 }"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($cmd))
    Start-Process powershell.exe -WindowStyle Hidden -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
    Write-Host '    The last files go as soon as this command ends.'
}

$left = @(Get-OwnProcesses)
Write-Host ''
if ($left.Count -gt 0) {
    Write-Host "Hekaton is removed, but $($left.Count) of its programs did not stop: $(($left | ForEach-Object { $_.Name }) -join ', ')"
} else {
    Write-Host 'Hekaton is removed. Nothing of it is running.'
}
if (-not $RemoveSettings -and (Test-Path $dataDir)) {
    Write-Host "Your settings and answers are kept in $dataDir (and $talkHome). Delete those folders to remove them too."
}
Write-Host 'Restart your AI apps so they stop looking for Hekaton.'
