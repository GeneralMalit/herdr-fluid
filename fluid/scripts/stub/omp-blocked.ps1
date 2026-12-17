# Stand-in for an agent that is waiting for the user: reports `blocked` over OSC 7501, then idles.
$esc = [char]27
$pi = [char]0x03C0
[Console]::Out.Write("$esc]0;$pi > Needs approval$([char]7)")
[Console]::Out.Write("$esc]7501;state=blocked:app=omp$esc\")
Start-Sleep -Seconds 3600
