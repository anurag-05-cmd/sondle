$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Path dependencies | Out-Null
gh release download 2026.12.06 --repo yt-dlp/yt-dlp --pattern yt-dlp.exe -O dependencies/yt-dlp.exe
if ($LASTEXITCODE) { throw "Resolver download failed" }
gh release download v0.18.0 --repo quickjs-ng/quickjs --pattern qjs-windows-x86_64.exe -O dependencies/qjs.exe
if ($LASTEXITCODE) { throw "QuickJS download failed" }
Invoke-WebRequest https://raw.githubusercontent.com/quickjs-ng/quickjs/v0.18.0/LICENSE -OutFile dependencies/QuickJS-LICENSE.txt
Invoke-WebRequest https://raw.githubusercontent.com/yt-dlp/yt-dlp/2026.12.06/THIRD_PARTY_LICENSES.txt -OutFile dependencies/yt-dlp-THIRD_PARTY_LICENSES.txt
Invoke-WebRequest https://www.gnu.org/licenses/gpl-3.0.txt -OutFile dependencies/GPL-3.0.txt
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
Test-SondleSetup "$install\unins000.exe"
if (Test-Path "$install\sondle.exe") { throw "Uninstall incomplete" }
