<#
What the sleeping ear costs while it listens to a recording in real time: the ear and every reader
process it starts (also ones that start, end and start again), sampled every 2 s.
CPU is processor time per second of wall time in percent of ONE core; wakeups are context switches
of all their threads per second; private and working set are summed over the live processes.

  powershell -File cpu_meter.ps1 -Ear <ear folder> -Clip room.wav -Out room.json
#>
param([string]$Ear, [string]$Clip, [string]$Out, [string]$Python = "python", [string]$Talk = "")

$args_ = @("-u", "$Ear\ear.py", "--wav", $Clip, "--port", "47899", "--no-sound")
if ($Talk) { $args_ += @("--talk", $Talk) }
$log = "$Out.log"
$root = Start-Process -FilePath $Python -ArgumentList $args_ -PassThru -WindowStyle Hidden -RedirectStandardOutput $log -RedirectStandardError "$Out.err"
$t0 = Get-Date
$cpu = @{}; $sw = @{}; $priv = @(); $ws = @(); $seen = @{}; $reader = @{}; $rpriv = @(); $rws = @(); $epriv = @()

function Get-Tree($id) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
    $ids = @($id); $grew = $true
    while ($grew) {
        $grew = $false
        foreach ($p in $all) {
            if ($ids -contains [int]$p.ParentProcessId -and -not ($ids -contains [int]$p.ProcessId)) { $ids += [int]$p.ProcessId; $grew = $true }
        }
    }
    return $ids
}

$n = 0
while (-not $root.HasExited) {
    $ids = Get-Tree $root.Id
    $p = 0; $w = 0; $rp = 0; $rw = 0
    foreach ($id in $ids) {
        $q = Get-Process -Id $id -ErrorAction SilentlyContinue
        if (-not $q -or $q.ProcessName -eq "conhost") { continue }
        if (-not $seen.ContainsKey($id)) {
            $cl = (Get-CimInstance Win32_Process -Filter "ProcessId=$id" -Property CommandLine).CommandLine
            $reader[$id] = [bool]($cl -match '--serve')
        }
        $seen[$id] = $q.ProcessName
        if ($reader[$id]) { $rp += $q.PrivateMemorySize64 / 1MB; $rw += $q.WorkingSet64 / 1MB }
        $c = $q.TotalProcessorTime.TotalSeconds
        if (-not $cpu.ContainsKey($id) -or $c -gt $cpu[$id]) { $cpu[$id] = $c }
        $p += $q.PrivateMemorySize64 / 1MB; $w += $q.WorkingSet64 / 1MB
    }
    $priv += $p; $ws += $w; $rpriv += $rp; $rws += $rw; $epriv += ($p - $rp)
    if ($n % 3 -eq 0) {
        foreach ($t in Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Property IDProcess, IDThread, ContextSwitchesPersec) {
            if ($ids -contains [int]$t.IDProcess) {
                $k = "$([int]$t.IDProcess)/$([int]$t.IDThread)"
                $v = [double]$t.ContextSwitchesPersec
                if (-not $sw.ContainsKey($k) -or $v -gt $sw[$k]) { $sw[$k] = $v }
            }
        }
    }
    $n++
    Start-Sleep -Milliseconds 2000
}
$dt = ((Get-Date) - $t0).TotalSeconds
$total = ($cpu.Values | Measure-Object -Sum).Sum
$rcpu = 0; foreach ($id in $cpu.Keys) { if ($reader[$id]) { $rcpu += $cpu[$id] } }
$switches = ($sw.Values | Measure-Object -Sum).Sum
$starts = (Select-String -Path $log -Pattern "reading speech with" -ErrorAction SilentlyContinue).Count
$names = (Select-String -Path $log -Pattern "heard its name" -ErrorAction SilentlyContinue).Count
$r = [ordered]@{
    clip = (Split-Path $Clip -Leaf); seconds = [math]::Round($dt)
    cpu_pct_core = [math]::Round(100 * $total / $dt, 2); cpu_s = [math]::Round($total, 1)
    private_mb_peak = [math]::Round(($priv | Measure-Object -Maximum).Maximum, 1)
    private_mb_mean = [math]::Round(($priv | Measure-Object -Average).Average, 1)
    ws_mb_peak = [math]::Round(($ws | Measure-Object -Maximum).Maximum, 1)
    wakeups_s = [math]::Round($switches / $dt, 1)
    ear_cpu_pct_core = [math]::Round(100 * ($total - $rcpu) / $dt, 2); reader_cpu_pct_core = [math]::Round(100 * $rcpu / $dt, 2)
    ear_private_mb_peak = [math]::Round(($epriv | Measure-Object -Maximum).Maximum, 1)
    reader_private_mb_peak = [math]::Round(($rpriv | Measure-Object -Maximum).Maximum, 1); reader_ws_mb_peak = [math]::Round(($rws | Measure-Object -Maximum).Maximum, 1)
    processes_seen = $seen.Count; reader_starts = $starts; woke = $names
}
$r | ConvertTo-Json | Set-Content -Encoding ascii $Out
$r | ConvertTo-Json -Compress
