# Stand-in for omp in scratch tests: logs its arguments, sets a title, reports status over OSC 7501, then idles.
Add-Content -LiteralPath (Join-Path $PSScriptRoot 'stub.log') -Value ("omp " + ($args -join " "))
$esc = [char]27
$pi = [char]0x03C0
[Console]::Out.Write("$esc]0;$pi > Fix Login$([char]7)")
[Console]::Out.Write("$esc]7501;state=idle:app=omp$esc\")
Start-Sleep -Seconds 3600
