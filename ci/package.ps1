$ErrorActionPreference = 'Stop'
# Verify the actual PE dependency table, including on runners with a VC runtime installed.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$dumpbin = Get-ChildItem "$vs\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Sort-Object FullName -Descending | Select-Object -First 1
if (!$dumpbin) { throw 'Visual Studio dependency inspector missing' }
$deps = & $dumpbin.FullName /nologo /dependents veloce.exe
if ($LASTEXITCODE -or !($deps -match 'kernel32\.dll')) { throw 'Cannot read player dependencies' }
if ($deps -match '(VCRUNTIME|MSVCP|CONCRT|VCOMP)[0-9].*\.dll') { throw 'Unexpected Visual C++ runtime dependency' }
$deps
python ci/bundle.py veloce.exe dist --compiler "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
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
$expected = (Get-FileHash veloce.exe).Hash
if ((Get-FileHash "$install\sondle.exe").Hash -ne $expected) { throw "Fresh installation mismatch" }
# Model a previous installation. The same AppId must replace stale bytes in place.
Set-Content -LiteralPath "$install\sondle.exe" -Value 'previous build'
Test-SondleSetup 'dist\Sondle-Setup-x64.exe'
$registration = Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\org.sondle.desktop_is1'
$version = python -c "import tomllib,pathlib; print(tomllib.loads(pathlib.Path('prototypes/studio-slint/Cargo.toml').read_text('utf-8'))['package']['version'])"
if ($LASTEXITCODE -or $registration.DisplayVersion -ne $version) { throw "Installer version mismatch" }
Expand-Archive dist\Sondle-Portable-x64.zip -DestinationPath 'Portable Sondle'
$players = @("$install\sondle.exe", 'Portable Sondle\sondle.exe')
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
# Exercise the real previous installers on the disposable runner, including coexistence.
$legacy = Join-Path $env:LOCALAPPDATA 'Programs\Sondle InnerTube'
if (Test-Path $legacy) { throw 'Existing InnerTube installation' }
function Install-SondlePrevious([string]$tag, [string]$file, [string]$sha) {
    $dest = Join-Path $env:RUNNER_TEMP $file
    Invoke-WebRequest "https://github.com/anurag-05-cmd/sondle/releases/download/$tag/$file" -OutFile $dest
    if ((Get-FileHash $dest).Hash -ne $sha) { throw 'Previous installer checksum mismatch' }
    Test-SondleSetup $dest
}
Install-SondlePrevious 'innertube-7f639d184546' 'Sondle-InnerTube-Setup-x64.exe' 'edcbfda55ede85381a7058930a1dbf3d08178c3aecb9965fb47c3408b44fe357'
Test-SondleSetup 'dist\Sondle-Setup-x64.exe'
Test-SondleSetup "$legacy\unins000.exe"
if ((Get-FileHash "$install\sondle.exe").Hash -ne $expected) { throw 'InnerTube transition failed' }
Test-SondleSetup "$install\unins000.exe"
Install-SondlePrevious 'windows-0.1.0-preview.8' 'Sondle-Setup-x64.exe' '6aea3aae6a2cb7f145203e537c865435ac46327fe216f29b2e5e05cf25cdd366'
Test-SondleSetup 'dist\Sondle-Setup-x64.exe'
if ((Get-FileHash "$install\sondle.exe").Hash -ne $expected -or (Test-Path "$install\yt-dlp.exe") -or (Test-Path "$install\qjs.exe")) { throw 'Preview upgrade failed' }
Test-SondleSetup "$install\unins000.exe"
Write-Output "Verified player $((Get-FileHash veloce.exe).Hash.ToLowerInvariant()) $((Get-Item veloce.exe).Length)"
Get-Content dist/SHA256SUMS
