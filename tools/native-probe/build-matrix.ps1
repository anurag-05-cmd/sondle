# Run from the repository root with both historical commits fetched.
$ErrorActionPreference = "Stop"
$e6 = "852e8d3773f469a170045201c6af03cc97aff479dce3369b046d7965c410c36f"
$e9 = "2c5d97f70a80d6997fe662a6a6f5f4667327180470dc9c20c9d76909891f6646"
$work = Join-Path $PWD "target/probe-matrix"
New-Item -Force -ItemType Directory -Path $work | Out-Null
# The only non-test resolver change is the media redirect validator.
# Prove the equivalence before collapsing A/D and B/C.
function Read-ProviderFile($revision, $file) {
    $lines = git show "${revision}:src/providers/youtube/$file"
    if ($LASTEXITCODE) { throw "Missing provider source" }
    return ($lines -join "`n")
}
foreach ($file in "session.rs","protocol.rs","resolver.rs","mod.rs","catalog.rs") {
    $old = Read-ProviderFile $e6 $file
    $new = Read-ProviderFile $e9 $file
    $new = $new.Replace("pub(crate) use resolver::media_redirect;`n","")
    $new = $new -replace '(?s)/// A redirect is a routing decision.*?// YouTube supplies','// YouTube supplies'
    if ($old -cne $new) {throw "Resolver implementations differ in $file"}
}
if (!$env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $work "cargo" }
foreach ($label in "AD","BC") {
    $revision = if ($label -eq "AD") {$e6} else {$e9}
    $dir = Join-Path $work $label
    New-Item -Force -ItemType Directory -Path "$dir/tools/native-probe" | Out-Null
    git archive --format=zip --output="$dir/source.zip" $revision src assets/open-music.json
    if ($LASTEXITCODE) {throw "archive failed"}
    Expand-Archive -Force -LiteralPath "$dir/source.zip" -DestinationPath $dir
    # E6/E9 predate open_playback. Freeze the corresponding historical harness too.
    git archive --format=zip --output="$dir/probe.zip" 72bf7f7e1e01d7b6c945a7167b2b64d46e7007cc4195ed9184a480b6678e52ed tools/native-probe
    if ($LASTEXITCODE) {throw "historical probe unavailable"}
    Expand-Archive -Force -LiteralPath "$dir/probe.zip" -DestinationPath $dir
    $env:SONDLE_VARIANT = $label
    # Distinct package paths can share target output. Recompile the main crate.
    (Get-Item -LiteralPath "$dir/tools/native-probe/src/main.rs").LastWriteTime = Get-Date
    cargo build --locked --release --manifest-path "$dir/tools/native-probe/Cargo.toml"
    if ($LASTEXITCODE) {throw "build failed"}
    $exe = "$work/sondle-probe-$label.exe"
    Copy-Item -LiteralPath "$env:CARGO_TARGET_DIR/release/sondle-native-probe.exe" -Destination $exe -Force
    Get-FileHash -LiteralPath $exe
}
Remove-Item Env:SONDLE_VARIANT
