<#
Measure what Hekaton and Talk cost this PC: CPU, memory, graphics memory, wakeups and disk writes.

  powershell -File bench\footprint.ps1 -Seconds 600 -Out footprint.json

Each part is a set of processes found by name and command line when the run starts:
  daemon   hekatond.exe (or "hekaton.exe daemon")
  bridges  every "hekaton.exe mcp"
  talk     Talk's pythonw (talk.py) and its launcher stub
  brain    the Claude Code process Talk started (claude.exe -p ... mcp__hands)
  ear      ear.py, when the separate ear runs

Wakeups are context switches of all the part's threads per second: each one is a thread that woke
up to do something. CPU is processor time used per second of wall time, in percent of ONE core.
Private is memory only this process holds (what it really costs); the working set also counts
shared program files. Graphics memory is the dedicated memory Windows charges to the process: the
highest and the last value seen.
Run it once while nothing is asked of the computer (idle) and once during a job.
#>
param([int]$Seconds = 600, [string]$Out = "", [int[]]$Extra = @())

function Find-Parts {
    $all = Get-CimInstance Win32_Process
    $parts = @{ daemon = @(); bridges = @(); talk = @(); brain = @(); ear = @() }
    foreach ($p in $all) {
        $c = [string]$p.CommandLine
        if ($p.Name -eq 'hekatond.exe' -or ($p.Name -eq 'hekaton.exe' -and $c -match '\sdaemon(\s|$)')) { $parts.daemon += [int]$p.ProcessId }
        elseif ($p.Name -eq 'hekaton.exe' -and $c -match '\smcp(\s|$)') { $parts.bridges += [int]$p.ProcessId }
        elseif ($p.Name -match '^pythonw?\.exe$' -and $c -match 'talk\.py') { $parts.talk += [int]$p.ProcessId }
        elseif ($p.Name -match '^pythonw?\.exe$' -and $c -match 'ear\.py') { $parts.ear += [int]$p.ProcessId }
        elseif ($p.Name -eq 'claude.exe' -and $c -match 'mcp__hands') { $parts.brain += [int]$p.ProcessId }
    }
    if ($Extra.Count) { $parts.extra = $Extra }
    $parts
}

function Read-Proc([int]$id) {
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $p) { return $null }
    $w = Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue
    [pscustomobject]@{
        cpu = $p.TotalProcessorTime.TotalSeconds
        ws = $p.WorkingSet64; priv = $p.PrivateMemorySize64; peakws = $p.PeakWorkingSet64
        write = [double]$w.WriteTransferCount; threads = $p.Threads.Count
    }
}

function Read-Switches {
    # raw, cumulative context switches per thread, summed per process
    # by thread, so a thread that ends between the two readings does not count against the rest
    $by = @{}
    foreach ($t in Get-CimInstance Win32_PerfRawData_PerfProc_Thread) {
        $by["$([int]$t.IDProcess)/$([int]$t.IDThread)"] = [double]$t.ContextSwitchesPersec
    }
    $by
}

function Get-Woken($before, $after, [int]$id) {
    $n = 0.0
    foreach ($k in $after.Keys) {
        if ($k -notlike "$id/*") { continue }
        $n += $after[$k] - [double]$before[$k]   # a new thread counts from zero
    }
    $n
}

function Read-Gpu {
    $g = @{}
    try {
        foreach ($s in (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction Stop).CounterSamples) {
            if ($s.InstanceName -match 'pid_(\d+)_') { $id = [int]$Matches[1]; $g[$id] = [double]($g[$id]) + $s.CookedValue }
        }
    } catch {}
    $g
}

$parts = Find-Parts
$ids = @($parts.Values | ForEach-Object { $_ }) | Where-Object { $_ } | Sort-Object -Unique
$a = @{}; foreach ($id in $ids) { $a[$id] = Read-Proc $id }
$sw0 = Read-Switches; $t0 = Get-Date
$gpuMax = @{}; $gpuEnd = @{}; $wsMax = @{}
$end = $t0.AddSeconds($Seconds)
while ((Get-Date) -lt $end) {
    Start-Sleep -Seconds ([math]::Min(15, [math]::Max(1, ($end - (Get-Date)).TotalSeconds)))
    $g = Read-Gpu
    foreach ($id in $ids) {
        if ($g[$id] -gt $gpuMax[$id]) { $gpuMax[$id] = $g[$id] }
        $gpuEnd[$id] = [double]$g[$id]
        $p = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($p -and $p.WorkingSet64 -gt $wsMax[$id]) { $wsMax[$id] = $p.WorkingSet64 }
    }
}
$sw1 = Read-Switches; $dt = ((Get-Date) - $t0).TotalSeconds
$rows = @()
foreach ($name in $parts.Keys) {
    $cpu = 0.0; $ws = 0.0; $priv = 0.0; $wr = 0.0; $wk = 0.0; $gpu = 0.0; $gend = 0.0; $n = 0; $thr = 0
    foreach ($id in $parts[$name]) {
        $b = Read-Proc $id; if (-not $b -or -not $a[$id]) { continue }
        $n++; $cpu += $b.cpu - $a[$id].cpu; $ws += $b.ws; $priv += $b.priv; $wr += $b.write - $a[$id].write; $thr += $b.threads
        $wk += Get-Woken $sw0 $sw1 $id; $gpu += [double]$gpuMax[$id]; $gend += [double]$gpuEnd[$id]
    }
    if ($n -eq 0) { continue }
    $rows += [pscustomobject]@{
        part = $name; procs = $n; threads = $thr
        cpu_pct_core = [math]::Round(100 * $cpu / $dt, 3)
        ws_mb = [math]::Round($ws / 1MB, 1); private_mb = [math]::Round($priv / 1MB, 1)
        gpu_peak_mb = [math]::Round($gpu / 1MB, 0); gpu_end_mb = [math]::Round($gend / 1MB, 0)
        wakeups_s = [math]::Round($wk / $dt, 1)
        disk_write_kb_s = [math]::Round($wr / 1KB / $dt, 2)
    }
}
$result = [pscustomobject]@{ when = $t0.ToString('s'); seconds = [math]::Round($dt); pids = $parts; rows = $rows }
$rows | Format-Table -AutoSize | Out-String -Width 200 | Write-Output
if ($Out) { $result | ConvertTo-Json -Depth 5 | Out-File -Encoding utf8 $Out }


