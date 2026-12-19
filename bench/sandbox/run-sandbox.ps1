<#
Run Hekaton's screen tests inside Windows Sandbox, so they never touch the real desktop.

  powershell -ExecutionPolicy Bypass -File bench\sandbox\run-sandbox.ps1 -Bin D:\bench-data\hk-integrate\bin -Results D:\bench-data\hk-integrate\sandbox

-Bin      a folder holding hekaton.exe (and hekatond.exe) of the build under test. Mapped read only.
-Results  a parent folder; each run gets its own new folder in it, mapped writable.
-Timeout  seconds to wait for the tests (default 1200).
-Keep     leave the sandbox open at the end, to look around.

The sandbox has no network, microphone, camera, clipboard or printer, and gets 4 GB of memory.
Windows Sandbox must be turned on (Windows Features) and the PC restarted once after that.
Its window opens on the desktop and must not be minimized while the tests run (a minimized sandbox
stops drawing its screen). It may come to the front once when it starts.
#>
param(
    [Parameter(Mandatory)] [string]$Bin,
    [Parameter(Mandatory)] [string]$Results,
    [int]$Timeout = 1200,
    [switch]$Keep
)
$ErrorActionPreference = 'Stop'
$exe = Get-Command WindowsSandbox.exe -ErrorAction SilentlyContinue
if (-not $exe) { throw 'Windows Sandbox is not available: turn it on in Windows Features and restart the PC.' }
if (Get-Process WindowsSandboxRemoteSession, WindowsSandboxClient -ErrorAction SilentlyContinue) { throw 'A sandbox is already open: only one can run at a time.' }
$Bin = (Resolve-Path $Bin).Path
if (-not (Test-Path (Join-Path $Bin 'hekaton.exe'))) { throw "no hekaton.exe in $Bin" }
$harness = Split-Path -Parent $MyInvocation.MyCommand.Path
$run = Join-Path $Results ('run-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force $run | Out-Null

$wsb = @"
<Configuration>
  <Networking>Disable</Networking>
  <AudioInput>Disable</AudioInput>
  <VideoInput>Disable</VideoInput>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <PrinterRedirection>Disable</PrinterRedirection>
  <MemoryInMB>4096</MemoryInMB>
  <MappedFolders>
    <MappedFolder><HostFolder>$Bin</HostFolder><SandboxFolder>C:\hk\bin</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$harness</HostFolder><SandboxFolder>C:\hk\harness</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$run</HostFolder><SandboxFolder>C:\hk\results</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
  </MappedFolders>
  <LogonCommand>
    <Command>powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Minimized -File C:\hk\harness\inside.ps1 -Bin C:\hk\bin -Results C:\hk\results</Command>
  </LogonCommand>
</Configuration>
"@
$file = Join-Path $run 'hekaton-screen.wsb'
Set-Content $file $wsb -Encoding utf8
"sandbox config: $file"
Start-Process $exe.Source -ArgumentList "`"$file`""

$flag = Join-Path $run 'done.flag'
$until = (Get-Date).AddSeconds($Timeout)
while (-not (Test-Path $flag) -and (Get-Date) -lt $until) { Start-Sleep -Seconds 5 }
if (-not $Keep) {
    Get-Process WindowsSandboxRemoteSession, WindowsSandboxClient, WindowsSandbox -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
if (Test-Path $flag) {
    Get-Content (Join-Path $run 'results.md')
    exit 0
}
"timed out after $Timeout s; the log so far is $run\run.log"
exit 1
