# Publishes one verified kit from D:\BANGBANG_RUST_AG into the main tree.
# usage: publish_kit.ps1 <name>      (file src\engine\kits\<name>.rs)
param([Parameter(Mandatory = $true)][string]$Name)
$Main = 'D:\BANGBANG_RUST'
$Ag = 'D:\BANGBANG_RUST_AG'
$src = "$Ag\src\engine\kits\$Name.rs"
$dst = "$Main\src\engine\kits\$Name.rs"
if (-not (Test-Path $src)) { Write-Host "missing $src"; exit 1 }
if (-not (Select-String -Path $src -Pattern '^//! kit: ' -Quiet)) { Write-Host 'kit file has no //! kit: header'; exit 1 }
$backup = $null
if (Test-Path $dst) { $backup = Get-Content -Raw $dst }
Copy-Item $src $dst -Force
Push-Location $Main
cargo check --quiet 2>&1 | Out-Host
$ok = $LASTEXITCODE -eq 0
Pop-Location
if (-not $ok) {
    if ($null -ne $backup) { Set-Content -NoNewline -Encoding utf8 $dst $backup } else { Remove-Item $dst }
    Write-Host "FAILED: main tree does not build with $Name.rs - reverted. Run sync_from_main.ps1, fix, retry."
    exit 1
}
Write-Host "OK: $Name published. Add a line to $Main\port\LOG_ANTIGRAVITY.md"
