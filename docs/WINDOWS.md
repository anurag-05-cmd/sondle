# Windows builds and release verification

Use Python 3.11+, Node with SQLite support, stable Rust, Windows 10 or 11 x64 with the Windows SDK and MSVC build tools. The production project uses the checked-in Studio lockfile. Python and Node are build and validation tools only.

~~~powershell
cargo fmt --check
cargo clippy --locked --features catalog --all-targets -- -D warnings
cargo test --locked --features catalog --lib --bins --tests
$env:CARGO_BUILD_TARGET = "x86_64-pc-windows-msvc"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
$manifest = "prototypes/studio-slint/Cargo.toml"
cargo fmt --manifest-path $manifest --all -- --check
cargo test --manifest-path $manifest --release --locked --bins --features live,catalog
cargo clippy --manifest-path $manifest --release --locked --features live,catalog --all-targets -- -D warnings
cargo build --manifest-path $manifest --release --locked --features live,catalog --bin veloce
node --experimental-sqlite --test cloud/test.mjs
node ci/test-sign.mjs
python -m unittest discover -s ci -p test_promote_preview.py
~~~

## Build tiers

* Development builds run on relevant dev/** pushes or by manual dispatch of desktop-development.yml. Superseded development pushes are cancelled. The reusable desktop workflow checks formatting, builds the locked live player without the preview target, runs the local song, playback and queue smoke plus focused ranking and import tests, then uploads veloce.exe. These are development artifacts. No installer or update is published.
* Candidate pushes on release/** also build the preview target for UI checks. The smoke-tested executable is uploaded immediately. Look for its SHA-256 in the job summary. Rust tests, Clippy, native screenshots, drag and keyboard probes still gate the candidate. The installer and transport jobs consume that same executable, verify its hash independently and run in parallel. The root engine job runs separately. When the entire workflow passes, Sondle-Windows contains the installer, portable ZIP, checksums, native snapshots and process-tree budget data. Confirm the ZIP's internal player matches the early artifact. Failed workflows cannot be promoted.
* Extended checks include manual provider diagnostics, authorized live playback, long recovery and soak measurements, and wider corpora. Run them where relevant. Publishing still requires the separate signed promotion process below. Release and promotion work is never cancelled by a development push.

The Rust cache uses the checked-in lockfile and shared Studio cache key. A missing lockfile stops the build. Cargo timing HTML accompanies the artifacts. Production optimization and static CRT settings are unchanged. For focused local feedback, keep the same toolchain and target directory, use incremental dev builds and run only the affected module tests, as shown below.

~~~powershell
cargo test --manifest-path prototypes/studio-slint/Cargo.toml --locked --features live,catalog --bin veloce -- ranking:: imports::migration:: imports::files::
~~~

## Repeatable playback measurements

Use the same machine, display scale, output and fixture for both players. Record the executable SHA-256. All paths below are relative to the repository root. Use new output filenames for each run.

~~~powershell
$player = "prototypes/studio-slint/target/x86_64-pc-windows-msvc/release/veloce.exe"
Get-FileHash $player
python ci/check_budget.py $player --combined --import-playback
python ci/soak_ranges.py $player target/steady-after.json --fragments 300
python docs/tools/measure_window.py $player
python ci/verify_native.py $player
python ci/test_resumable_transport.py $player
python ci/test_engine.py $player
python ci/probe_native.py $player
~~~

Omit --import-playback for the earlier experimental binary. The import scenario adds 2,500 ordered rows including 500 repeated IDs during local playback, synced lyrics, search, ranking, LAN, backup and download checks. Budget probes use temporary Windows profiles and fail on incomplete process sampling or a sampled process-tree working set or private memory above 150,000,000 bytes. The longer range probe plays about 11½ minutes of paced fragmented AAC. Its JSON sample fields are elapsed seconds, native CPU seconds, native working set, native private bytes, tree working set and tree private bytes. The live Blender check requires access to the recording. Treat a challenge as a refusal.

## Publish the exact tested build

1. Set the Studio version, update RELEASE.md and docs/releases/vX.Y.Z.md, and push the reviewed source to release/X.Y.Z. The candidate workflow builds the optimized Slint player, checks both upgrade routes on disposable Windows runners and uploads Sondle-Windows. Inno Setup 6 is used only on the build host.
2. Validate the successful run, commit, artifact ID and archive digest. Verify both dist files against SHA256SUMS, extract the ZIP and verify its player against the independently uploaded veloce.exe. Test the actual executable and confirm the local system's playback and process budget.
3. Sign the tested executable hash and size with ci/publisher.ps1 using the existing offline publisher. Keep the private key outside the checkout. Verify the JSON signature using ci/verify-update.mjs.
4. Fast-forward main to the validated source and reviewed release infrastructure. Put the reviewed tag, run, commit, artifact, archive_sha256, files and signed update in .github/windows-stable.json. Pushing that record to main triggers the promotion workflow. It checks provenance, hashes, signature and release notes, publishes a stable release pointing to the tested source and verifies all five public downloads. It refuses an existing tag. A direct tag build is a separate path requiring configured CI signing.
5. Verify the [latest installer](https://github.com/anurag-05-cmd/sondle/releases/latest/download/Sondle-Setup-x64.exe), [portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/latest/download/Sondle-Portable-x64.zip) and signed updater manifest through the public endpoints.

The standalone update asset is named veloce.exe for older clients. Setup and the ZIP install the same bytes as sondle.exe. See [upgrades](UPGRADES.md) and [import limits](IMPORTS.md).
