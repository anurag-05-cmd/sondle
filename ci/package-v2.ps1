$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Disposable CI only' }
$root = Join-Path $env:LOCALAPPDATA 'Programs\Sondle Audio V2 Experimental'
$stable = Join-Path $env:LOCALAPPDATA 'Sondle'
$profile = Join-Path $env:LOCALAPPDATA 'SondleAudioV2'
foreach ($dir in $root,$stable,$profile) {
    if (Test-Path -LiteralPath $dir) { throw 'Existing installation or user data' }
}
foreach ($dir in $stable,$profile) {
    New-Item -ItemType Directory $dir
    Set-Content -LiteralPath "$dir\library.json" -Value 'untouched'
}
$name = 'Sondle-Audio-V2-Experimental.exe'
$setup = 'dist\Sondle-Audio-V2-Setup-x64.exe'
$zip = 'dist\Sondle-Audio-V2-Portable-x64.zip'
New-Item -ItemType Directory dist,payload
Copy-Item veloce.exe "payload\$name"
Copy-Item docs/AUDIO-V2.md,docs/AUDIO-V2-REPORT.md,docs/OPUS-LICENSE.txt,LICENSE,packaging/GPL-3.0.txt payload
Copy-Item "payload\$name",docs/AUDIO-V2.md,docs/AUDIO-V2-REPORT.md,docs/OPUS-LICENSE.txt dist
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products '*' -property installationPath
$dump = Get-ChildItem "$vs\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Sort-Object FullName -Descending | Select-Object -First 1
$deps = & $dump.FullName /nologo /dependents veloce.exe
if ($LASTEXITCODE -or !($deps -match 'kernel32\.dll') -or $deps -match '(VCRUNTIME|MSVCP|CONCRT|VCOMP|opus).*\.dll') { throw 'Unexpected DLL dependencies' }
python -c "import sys,pathlib;sys.path.insert(0,'ci');import windows_icon,bundle;p=pathlib.Path;bundle.check_gui_subsystem(p('veloce.exe'));p('v2.ico').write_bytes(windows_icon.extract(p('veloce.exe')));bundle.checksums(p('payload'))"
if ($LASTEXITCODE) { throw 'Invalid player' }
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" "/DVersion=0.2.4.$env:GITHUB_RUN_NUMBER" "/DPayload=$pwd\payload" "/DBrandIcon=$pwd\v2.ico" "/O$pwd\dist" packaging/audio-v2.iss
if ($LASTEXITCODE) { throw 'Installer build failed' }
Compress-Archive payload/* $zip
Expand-Archive $zip portable
function Test-V2Player([string]$path) {
    if ((Get-FileHash -LiteralPath $path).Hash -ne $env:EXPECTED) { throw 'Player mismatch' }
    python ci/verify_native.py $path
    if ($LASTEXITCODE) { throw 'Player failed verification' }
}
function Invoke-V2Setup([string]$path) {
    $proc = Start-Process -FilePath $path -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -WindowStyle Hidden -Wait -PassThru
    if ($proc.ExitCode) { throw 'Setup failed' }
    foreach ($dir in $stable,$profile) {
        if ((Get-Content -LiteralPath "$dir\library.json" -Raw).Trim() -ne 'untouched') { throw 'Library changed' }
    }
}
Test-V2Player "portable\$name"
Invoke-V2Setup $setup
Test-V2Player "$root\$name"
Set-Content -LiteralPath "$root\$name" -Value 'older candidate'
Invoke-V2Setup $setup
Test-V2Player "$root\$name"
# Run the installed binary after upgrade. The probe owns fresh temporary
# profiles and must leave both sentinel libraries untouched.
python ci/check_budget.py "$root\$name" --seconds 10 --combined --import-playback | Tee-Object -FilePath dist/installed.jsonl
if ($LASTEXITCODE) { throw 'Installed desktop budget validation failed' }
$reports=Get-Content dist/installed.jsonl | ForEach-Object { $_ | ConvertFrom-Json }
if ($reports.Count -ne 5 -or ($reports | Where-Object sha256 -ne $env:EXPECTED)) { throw 'Installed player mismatch' }
$reg = Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\org.sondle.audio-v2.experimental_is1'
if ($reg.DisplayVersion -ne "0.2.4.$env:GITHUB_RUN_NUMBER") { throw 'Incorrect version' }
Invoke-V2Setup "$root\unins000.exe"
if (Test-Path "$root\$name") { throw 'Uninstall failed' }
