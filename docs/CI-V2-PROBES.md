# Native streaming probe for Windows x64

Run from an extracted copy in PowerShell. No installation, user profile, account, browser, JS engine, player, decoder, sound output or media file is used. The executable contacts YouTube via Sondle's production anonymous resolver. Only use media you have permission to stream. A provider denial ends the test. Stop on access restrictions or rate limiting. Never rerun a denied ticket with changed parameters.

1. Compare the hashes printed by `Get-FileHash .\*.exe` with SHA256SUMS. The unsigned diagnostic tools are separate from the desktop release.
2. Choose one test. For example, for Blender Foundation's [Coffee Run](https://www.youtube.com/watch?v=PVGeM40dABA), where allowed, use the following command.

```powershell
.\sondle-probe-BC.exe jump PVGeM40dABA > jump.jsonl
$LASTEXITCODE
```

3. A successful jump reads the 16 KiB prefix, jumps immediately to byte 1,064,960, goes backwards to zero, revisits the target and reads at 278,528. The file must be long enough. For continuous reading replace `jump` with `paced` (roughly the declared bitrate) or `drain` (up to about 256 KiB/s). These read incrementally through natural EOF. No media is saved. Time is in microseconds except fields ending in _s.
4. If the provider permits further tests, use AD on an independent session with the same recording, network and mode. AD uses E6 transport, BC uses E9 transport. Both use the same resolver implementation. Builds verify that equivalence. A single command accepts up to ten space-separated IDs for warm resolution tests, stopping on the first failure. Do not substitute signed URLs, cookies or credentials.
5. Exit 0 covers the requested compressed reads only. Exit 1 is incomplete. Exit 2 is unverified or invalid input. MediaForbidden indicates refusal. Share only the JSONL output after reviewing it. To capture numeric range statuses and timings, optionally set `$env:SONDLE_PLAYBACK_TRACE='1'` and append `2> ranges.txt` to the command. Remove the environment setting afterwards. Neither output is uploaded.

The probe uses the resolver's original ticket and production range reader directly. It omits desktop queue prefetch, renewal callbacks, the index and decoder. Raw byte jumps do not test timestamp accuracy. For a desktop failure, use Settings in the experimental app to export the latest diagnostic instead. Do not share your library or profile.

For a source build with both historical Git objects available run `./tools/native-probe/build-matrix.ps1` from the repository root. The binaries are in target/probe-matrix. A regular `cargo build --release --locked --manifest-path tools/native-probe/Cargo.toml` targets the checked-out source. Attribution and open film information are available from [Blender Studio](https://studio.blender.org/remixing/).
