# Measures a running Aux: the app and every WebView2 process under it. Read-only.
# "Private WS" is the private working set, the figure in Task Manager's Memory column, read per
# PID with GetProcessMemoryInfo (performance-counter instance names get reshuffled as processes
# come and go, so they are not used). "Commit" is private bytes, much of which may be paged out.
#   measure.ps1 [-ProcessId N] [-Seconds S]   (-Seconds also reports CPU % over that window)
param([int]$ProcessId = (Get-Process auxplayer -ErrorAction Stop | Select-Object -First 1).Id, [int]$Seconds = 0)
if (-not ('Mem' -as [type])) {
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Mem {
  [StructLayout(LayoutKind.Sequential)] public struct PMC2 {
    public uint cb, PageFaultCount; public UIntPtr Peak, WorkingSet, QPPeak, QPPool, QNPPeak, QNPPool, Pagefile, PeakPagefile, Private, PrivateWS, SharedCommit;
  }
  [DllImport("psapi.dll")] static extern bool GetProcessMemoryInfo(IntPtr h, out PMC2 c, uint cb);
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint a, bool i, int pid);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  public static ulong[] Get(int pid) {
    IntPtr h = OpenProcess(0x1000, false, pid); if (h == IntPtr.Zero) return null;
    PMC2 c; c.cb = (uint)Marshal.SizeOf(typeof(PMC2));
    bool ok = GetProcessMemoryInfo(h, out c, c.cb); CloseHandle(h);
    return ok ? new ulong[] { (ulong)c.PrivateWS, (ulong)c.Private, (ulong)c.WorkingSet } : null;
  }
}
"@
}
$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CommandLine, CreationDate
$started = @{}; foreach ($p in $all) { $started[[int]$p.ProcessId] = $p.CreationDate }
$tree = @($ProcessId)
do {
    # A child counts only if it started after its parent: Windows reuses process IDs, so a process
    # whose recorded parent ID now belongs to Aux may be unrelated (it was Riot Vanguard's tray once).
    $added = $all | Where-Object {
        $tree -contains $_.ParentProcessId -and $tree -notcontains $_.ProcessId -and
        $_.CreationDate -ge $started[[int]$_.ParentProcessId]
    } | ForEach-Object ProcessId
    $tree += $added
} while ($added)
$cpu0 = @{}; foreach ($id in $tree) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $cpu0[$id] = $p.TotalProcessorTime.TotalSeconds } }
if ($Seconds -gt 0) { Start-Sleep -Seconds $Seconds }
$cores = [Environment]::ProcessorCount
$rows = foreach ($id in $tree) {
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue; $m = [Mem]::Get($id)
    if (-not $p -or -not $m) { continue }
    $cmd = ($all | Where-Object ProcessId -eq $id).CommandLine
    $kind = if ($id -eq $ProcessId) { 'app' } elseif ($cmd -match '--type=([\w-]+)') { $matches[1] } else { 'browser' }
    if ($cmd -match '--utility-sub-type=([\w.]+)') { $kind += ' ' + ($matches[1] -replace '\.mojom\.', '.') }
    $row = [ordered]@{ Pid = $id; Kind = $kind; 'Private WS (MB)' = [math]::Round($m[0] / 1MB, 1); 'Commit (MB)' = [math]::Round($m[1] / 1MB, 1); Threads = $p.Threads.Count }
    if ($Seconds -gt 0) { $row['CPU %'] = [math]::Round(100 * ($p.TotalProcessorTime.TotalSeconds - $cpu0[$id]) / $Seconds / $cores, 2) }
    [pscustomobject]$row
}
$rows | Sort-Object 'Private WS (MB)' -Descending | Format-Table -AutoSize | Out-String -Width 160
$line = 'Total private WS (MB): {0:N1}   commit (MB): {1:N1}   processes: {2}   threads: {3}' -f `
    (($rows | Measure-Object 'Private WS (MB)' -Sum).Sum), (($rows | Measure-Object 'Commit (MB)' -Sum).Sum), $rows.Count, (($rows | Measure-Object Threads -Sum).Sum)
if ($Seconds -gt 0) { $line += '   CPU over {0}s: {1:N2}% of all cores' -f $Seconds, (($rows | Measure-Object 'CPU %' -Sum).Sum) }
$line
