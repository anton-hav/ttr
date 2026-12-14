# include: powershell/setup
# env: GREETING=hello from the item's script
Write-Output $banner
Show-Step 'the environment'
Write-Output "GREETING = $env:GREETING"
Show-Step 'a few files'
Get-ChildItem -Name | Select-Object -First 5
foreach ($i in 1..3) {
    Show-Step "step $i of 3"
    Start-Sleep -Milliseconds 500
}
Write-Output 'done'
