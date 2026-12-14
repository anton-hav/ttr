# Included by powershell/hello: dot-sourced first, so what it sets is there for the rest.
$banner = "PowerShell $($PSVersionTable.PSVersion), set up by powershell/setup.ps1"
function Show-Step($name) { Write-Host "→ $name" -ForegroundColor Cyan }
