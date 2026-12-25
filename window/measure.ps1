# Measures the window on Windows with your own logs. Quit the window first, then
# leave the computer alone while this runs (about 1 minute).
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$log = Join-Path $env:TEMP 'tokhog-measure.log'
Remove-Item $log -ErrorAction SilentlyContinue
$p = Start-Process (Join-Path $here 'Tokhog.exe') -ArgumentList '--log', "`"$log`"" -PassThru
Start-Sleep -Seconds 30
$p.Refresh()
$before = $p.TotalProcessorTime.TotalSeconds
Start-Sleep -Seconds 20
$p.Refresh()
$cpu = ($p.TotalProcessorTime.TotalSeconds - $before) / 20 * 100
# The "Memory" of Task Manager: PrivateWorkingSetSize in PROCESS_MEMORY_COUNTERS_EX2.
Add-Type -Namespace Tokhog -Name Memory -MemberDefinition @'
[DllImport("psapi.dll", SetLastError = true)]
public static extern bool GetProcessMemoryInfo(IntPtr process, byte[] counters, int size);
'@
$counters = New-Object byte[] 96
[BitConverter]::GetBytes([int]96).CopyTo($counters, 0)
if (-not [Tokhog.Memory]::GetProcessMemoryInfo($p.Handle, $counters, 96)) { throw 'Windows did not tell the memory used' }
$mem = [BitConverter]::ToUInt64($counters, 80) / 1MB
'{0:N1} MiB private memory, {1:N2}% of one core' -f $mem, $cpu
Get-Content $log | Where-Object { $_ -match '^(first|totals)' } | Select-Object -First 3
Stop-Process -Id $p.Id
