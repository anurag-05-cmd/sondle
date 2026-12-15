$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Path dependencies | Out-Null
gh release download 2026.12.12 --repo yt-dlp/yt-dlp --pattern yt-dlp_win.zip -O dependencies/yt-dlp_win.zip
if ($LASTEXITCODE) { throw "Resolver download failed" }
gh release download v0.18.0 --repo quickjs-ng/quickjs --pattern qjs-windows-x86_64.exe -O dependencies/qjs.exe
if ($LASTEXITCODE) { throw "QuickJS download failed" }
Invoke-WebRequest https://raw.githubusercontent.com/quickjs-ng/quickjs/v0.18.0/LICENSE -OutFile dependencies/QuickJS-LICENSE.txt
Invoke-WebRequest https://raw.githubusercontent.com/yt-dlp/yt-dlp/2026.12.12/THIRD_PARTY_LICENSES.txt -OutFile dependencies/yt-dlp-THIRD_PARTY_LICENSES.txt
# Verbatim https://www.gnu.org/licenses/gpl-3.0.txt distributed with the pinned runtime.
if ((Get-FileHash packaging/GPL-3.0.txt -Algorithm SHA256).Hash -ne "3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986") { throw "GPL notice changed" }
Copy-Item -LiteralPath packaging/GPL-3.0.txt -Destination dependencies/GPL-3.0.txt
python ci/bundle.py veloce.exe dependencies dist --compiler "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
if ($LASTEXITCODE) { throw "Packaging failed" }
# Disposable CI runner only. Never exercise an existing user's installation.
if ($env:GITHUB_ACTIONS -ne 'true') { throw "Installer tests require a disposable runner" }
$install = Join-Path $env:LOCALAPPDATA 'Programs\Sondle'
$data = Join-Path $env:LOCALAPPDATA 'Sondle'
if ((Test-Path $install) -or (Test-Path $data)) { throw "Existing installation or profile" }
New-Item -ItemType Directory -Path $data | Out-Null
Set-Content -Path "$data\library.json" -Value 'sentinel'
function Test-SondleSetup([string]$program) {
    $proc = Start-Process -FilePath $program -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -WindowStyle Hidden -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "Setup failed" }
    if ((Get-Content "$data\library.json" -Raw).Trim() -ne 'sentinel') { throw "Library overwritten" }
}
Test-SondleSetup 'dist\Sondle-Setup-x64.exe'
Test-SondleSetup 'dist\Sondle-Setup-x64.exe'
foreach ($file in 'sondle.exe','qjs.exe','yt-dlp.exe') {
    if (!(Test-Path "$install\$file")) { throw "Incomplete installation" }
}
rustc --edition=2024 -D warnings tests/fixtures/resolver_child.rs -o resolver-child.exe
if ($LASTEXITCODE) { throw "Could not compile the resolver fixture" }
Expand-Archive dist\Sondle-Portable-x64.zip -DestinationPath 'Portable Sondle'
# Each run gets its own temporary profile, resolver gates and audio fixture.
# Wait for both exits before uninstalling or promoting either distribution.
$players = @("$install\sondle.exe", 'Portable Sondle\sondle.exe')
$expected = (Get-FileHash veloce.exe).Hash
foreach ($player in $players) {
    if ((Get-FileHash $player).Hash -ne $expected) { throw "Player mismatch" }
}
$results = $players | ForEach-Object -Parallel {
    $log = python ci/check_playback.py $_ .\resolver-child.exe
    [pscustomobject]@{ ExitCode = $LASTEXITCODE; Player = $_; Log = $log }
} -ThrottleLimit 2
$results | ForEach-Object { Write-Output "$($_.Player) $($_.Log)" }
if ($results.Count -ne 2 -or @($results | Where-Object { $_.ExitCode -ne 0 }).Count) {
    throw "Packaged playback failed"
}
Test-SondleSetup "$install\unins000.exe"
if (Test-Path "$install\_internal") { throw "Resolver runtime left behind" }
if (Test-Path "$install\sondle.exe") { throw "Uninstall incomplete" }
Write-Output "Verified player $((Get-FileHash veloce.exe).Hash.ToLowerInvariant()) $((Get-Item veloce.exe).Length)"
Get-Content dist/SHA256SUMS
