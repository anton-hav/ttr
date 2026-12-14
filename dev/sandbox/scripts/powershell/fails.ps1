# A program's exit code fails the run, as a throw does.
Write-Output 'about to fail'
if ($IsWindows) { cmd /c exit 3 } else { sh -c 'exit 3' }
