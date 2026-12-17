# Creates Antigravity's private copy D:\BANGBANG_RUST_AG from the main tree (see PARALLEL_PORT.md).
$ErrorActionPreference = 'Stop'
$Main = 'D:\BANGBANG_RUST'
$Ag = 'D:\BANGBANG_RUST_AG'
if (Test-Path $Ag) { Write-Host "$Ag already exists - use sync_from_main.ps1 instead."; exit 1 }
robocopy $Main $Ag /E /XD "$Main\target" "$Main\port" "$Main\.diff_tmp" /NFL /NDL /NJH /NJS | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy failed ($LASTEXITCODE)" }
New-Item -ItemType Directory -Force "$Ag\.diff_tmp" | Out-Null
Write-Host "OK: $Ag created. Open it in Antigravity; read PARALLEL_PORT.md first."
