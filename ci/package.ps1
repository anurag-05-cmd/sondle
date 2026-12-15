$ErrorActionPreference = 'Stop'
python ci/bundle.py veloce.exe dist --compiler "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
if ($LASTEXITCODE) { throw "Packaging failed" }
# Disposable CI runner only. Never exercise an existing user's installation.
if ($env:GITHUB_ACTIONS -ne 'true') { throw "Installer tests require a disposable runner" }
$install = Join-Path $env:LOCALAPPDATA 'Programs\Sondle InnerTube'
$data = Join-Path $env:LOCALAPPDATA 'Sondle'
if ((Test-Path $install) -or (Test-Path $data)) { throw "Existing installation or profile" }
New-Item -ItemType Directory -Path $data | Out-Null
Set-Content -Path "$data\library.json" -Value 'sentinel'
function Test-SondleSetup([string]$program) {
    $proc = Start-Process -FilePath $program -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -WindowStyle Hidden -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "Setup failed" }
    if ((Get-Content "$data\library.json" -Raw).Trim() -ne 'sentinel') { throw "Library overwritten" }
}
Test-SondleSetup 'dist\Sondle-InnerTube-Setup-x64.exe'
Test-SondleSetup 'dist\Sondle-InnerTube-Setup-x64.exe'
Expand-Archive dist\Sondle-InnerTube-Portable-x64.zip -DestinationPath 'Portable Sondle'
$players = @("$install\sondle.exe", 'Portable Sondle\sondle.exe')
$expected = (Get-FileHash veloce.exe).Hash
foreach ($player in $players) {
    if ((Get-FileHash $player).Hash -ne $expected) { throw "Player mismatch" }
    $dir = Split-Path -Parent $player
    foreach ($file in (Get-ChildItem -LiteralPath $dir -Force)) {
        if ($file.Name -notin @('sondle.exe','SHA256SUMS','LICENSE','GPL-3.0.txt','unins000.exe','unins000.dat')) {
            throw "Unexpected file $($file.Name)"
        }
    }
    python ci/verify_native.py $player
    if ($LASTEXITCODE) { throw 'Native package test failed' }
}
Test-SondleSetup "$install\unins000.exe"
if (Test-Path "$install\sondle.exe") { throw "Uninstall incomplete" }
Write-Output "Verified player $((Get-FileHash veloce.exe).Hash.ToLowerInvariant()) $((Get-Item veloce.exe).Length)"
Get-Content dist/SHA256SUMS
