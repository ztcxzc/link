# SPDX-FileCopyrightText: 2027 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# What the streaming process costs the PC: everyday use first, then Gaming Mode with each format.
# Needs the trace build of the example `play`, see documentation/building.md. Takes about a minute.
#   powershell -ExecutionPolicy Bypass -File tools/load.ps1 > benchmarks/results/load.txt
$bin = Join-Path $PSScriptRoot '..\target\trace\release' | Resolve-Path
$out = New-TemporaryFile; $err = New-TemporaryFile
$play = Start-Process "$bin\examples\play.exe" -ArgumentList '12','codec=hevc,av1,h264','size=2560x1440','fps=120','mbps=100','road=good' -PassThru -WindowStyle Hidden -RedirectStandardOutput $out -RedirectStandardError $err
$cores = [Environment]::ProcessorCount; $last = @{}; $t0 = Get-Date
"Processor in % of all $cores threads, private memory in MB, graphics chip in % by engine. 2304x1440, 120 per second, 100 Mbps."
while (-not $play.HasExited) {
    Start-Sleep -Milliseconds 2000
    foreach ($p in Get-Process lan-remote -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$bin*" }) {
        $cpu = $p.TotalProcessorTime.TotalSeconds; $now = Get-Date
        if ($last[$p.Id]) {
            $share = ($cpu - $last[$p.Id][0]) / ($now - $last[$p.Id][1]).TotalSeconds * 100 / $cores
            $gpu = (Get-Counter "\GPU Engine(pid_$($p.Id)_*)\Utilization Percentage" -ErrorAction SilentlyContinue).CounterSamples | Where-Object CookedValue -gt 0.3 |
                ForEach-Object { ($_.InstanceName -replace '.*engtype_', '') + ' ' + [math]::Round($_.CookedValue, 1) }
            '{0,5:n1} s  processor {1:n2}  memory {2:n0}  {3}' -f ($now - $t0).TotalSeconds, $share, ($p.PrivateMemorySize64 / 1MB), ($gpu -join ', ')
        }
        $last[$p.Id] = @($cpu, $now)
    }
}
'The runs, in order:'
Get-Content $out | ForEach-Object { $r = $_ | ConvertFrom-Json; '{0}: {1}, {2} per second, {3} Mbps' -f $r.way, $r.codec, $r.fps, $r.mbps }
Remove-Item $out, $err
