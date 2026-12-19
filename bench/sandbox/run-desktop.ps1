<#
Run the same screen tests on the real desktop, only while nobody uses it.

  powershell -ExecutionPolicy Bypass -File bench\sandbox\run-desktop.ps1 -Bin <folder with hekaton.exe> -Results <folder>

It refuses to start unless there has been no input for -Idle seconds (default 180), Hekaton Talk is
closed and no game runs, and it takes the shared screen lock (C:\Users\<you>\tools\hekaton-screen.lock)
so no other session drives the screen at the same time. The lock is removed at the end, also on an
error. The tests use their own daemon on -Port (default 47816), their own data folder and their own
test window; the picture they put in Downloads goes to the Recycle Bin at the end.
#>
param(
    [Parameter(Mandatory)] [string]$Bin,
    [Parameter(Mandatory)] [string]$Results,
    [int]$Idle = 180,
    [int]$Port = 47816,
    [string]$Lock = (Join-Path $env:USERPROFILE 'tools\hekaton-screen.lock'),
    [string]$Games = 'deadlock|cs2|valorant|leagueclient|league of legends|fortnite|overwatch|dota2|rocketleague|eldenring|sts2|slaythespire'
)
$ErrorActionPreference = 'Stop'
Add-Type 'using System;using System.Runtime.InteropServices;public static class HkIdle{[StructLayout(LayoutKind.Sequential)]struct L{public uint c;public uint t;}[DllImport("user32.dll")]static extern bool GetLastInputInfo(ref L l);public static double S(){L l=new L();l.c=8;GetLastInputInfo(ref l);return (Environment.TickCount-l.t)/1000.0;}}'
$idle = [HkIdle]::S()
if ($idle -lt $Idle) { throw "someone used this PC $([math]::Round($idle)) s ago (needs $Idle s): not now" }
if (Get-CimInstance Win32_Process -Filter "Name like 'python%'" | Where-Object { $_.CommandLine -match 'talk\.py' }) { throw 'Hekaton Talk is open: not now' }
$game = Get-Process | Where-Object { $_.ProcessName -match "^($Games)" } | Select-Object -First 1
if ($game) { throw "a game runs ($($game.ProcessName)): not now" }
# any game, named or not: a window in front that covers its whole monitor (not the desktop itself)
Add-Type -AssemblyName System.Windows.Forms
Add-Type 'using System;using System.Runtime.InteropServices;public static class HkFront{[StructLayout(LayoutKind.Sequential)]public struct R{public int l,t,r,b;}[DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);}'
$fw = [HkFront]::GetForegroundWindow(); $rc = New-Object HkFront+R; [void][HkFront]::GetWindowRect($fw, [ref]$rc)
$fpid = [uint32]0; [void][HkFront]::GetWindowThreadProcessId($fw, [ref]$fpid)
$fname = (Get-Process -Id $fpid -ErrorAction SilentlyContinue).ProcessName
$mon = [Windows.Forms.Screen]::FromHandle($fw).Bounds
if ($fname -ne 'explorer' -and $rc.l -le $mon.Left -and $rc.t -le $mon.Top -and $rc.r -ge $mon.Right -and $rc.b -ge $mon.Bottom) { throw "a full-screen window is in front ($fname): not now" }

New-Item -ItemType Directory -Force (Split-Path $Lock) | Out-Null
try { $fs = [IO.File]::Open($Lock, 'CreateNew', 'Write'); $b = [Text.Encoding]::UTF8.GetBytes("hk-integrate screen tests $(Get-Date -Format s)"); $fs.Write($b, 0, $b.Length); $fs.Close() }
catch { throw "the screen lock is held by another session: $(Get-Content $Lock -ErrorAction SilentlyContinue)" }
$run = Join-Path $Results ('desktop-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force $run | Out-Null
$stopped = Join-Path $run 'stopped.txt'
$settingsBefore = [bool](Get-Process SystemSettings -ErrorAction SilentlyContinue)
try {
    $tests = Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $PSScriptRoot 'inside.ps1'), '-Bin', $Bin, '-Results', $run, '-Work', (Join-Path $run 'work'), '-Port', $Port -WindowStyle Hidden -PassThru
    # real mouse or keyboard input during the run ends it at once (guard.ps1)
    $guard = Start-Process powershell -ArgumentList '-NoProfile', '-STA', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $PSScriptRoot 'guard.ps1'), '-Watch', $tests.Id, '-Flag', $stopped -WindowStyle Hidden -PassThru
    $tests.WaitForExit()
    [void]$guard.WaitForExit(5000)
    if (Test-Path $stopped) { Write-Warning (Get-Content $stopped) }
} finally {
    if ($guard -and -not $guard.HasExited) { Stop-Process -Id $guard.Id -Force -ErrorAction SilentlyContinue }
    # the windows the tests open, if the run was cut short
    (New-Object -ComObject Shell.Application).Windows() | Where-Object { $_.LocationURL -like "*$((Split-Path $run -Leaf))*" -or $_.LocationName -eq 'Downloads' } | ForEach-Object { $_.Quit() }
    Get-Process | Where-Object { $_.MainWindowTitle -match 'hk-sandbox-test-4471' } | ForEach-Object { [void]$_.CloseMainWindow() }
    if (-not $settingsBefore) { Get-Process SystemSettings -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue }
    Add-Type -AssemblyName Microsoft.VisualBasic
    $png = Join-Path $env:USERPROFILE 'Downloads\hk-sandbox-test-4471.png'
    if (Test-Path $png) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($png, 'OnlyErrorDialogs', 'SendToRecycleBin') }
    Get-CimInstance Win32_Process -Filter "Name='hekaton.exe'" | Where-Object { $_.ExecutablePath -like "$run*" } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Remove-Item $Lock -Force -ErrorAction SilentlyContinue
}
if (Test-Path (Join-Path $run 'results.md')) { Get-Content (Join-Path $run 'results.md') }
