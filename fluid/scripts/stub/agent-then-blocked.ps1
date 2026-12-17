# Stand-in for an agent that works for a few seconds, then waits for the user (OSC 7501 states).
$esc = [char]27
$pi = [char]0x03C0
[Console]::Out.Write("$esc]0;$pi > Needs approval$([char]7)")
[Console]::Out.Write("$esc]7501;state=working:app=omp$esc\")
Start-Sleep -Seconds 8
[Console]::Out.Write("$esc]7501;state=blocked:app=omp$esc\")
Start-Sleep -Seconds 3600
