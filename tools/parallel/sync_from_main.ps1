# Pulls the latest shared code from the main tree into D:\BANGBANG_RUST_AG.
# Never deletes files (Antigravity's draft kits survive) and never overwrites a file that is
# newer in the AG copy (/XO), so a kit being fixed locally is kept.
$Main = 'D:\BANGBANG_RUST'
$Ag = 'D:\BANGBANG_RUST_AG'
robocopy $Main $Ag /E /XO /XD "$Main\target" "$Main\port" "$Main\.diff_tmp" /NFL /NDL /NJH /NJS | Out-Null
if ($LASTEXITCODE -ge 8) { Write-Host "robocopy failed ($LASTEXITCODE)"; exit 1 }
Write-Host 'OK: synced from main. Run cargo build before continuing.'
