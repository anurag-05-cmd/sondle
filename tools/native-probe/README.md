# Sondle transport lab for Windows x64

This command-line diagnostic shares Sondle's native recording parser, HTTP reader, scheduler, cache and ticket checks. It has no GUI, decoder, sound output, account storage or automatic report upload. It does not install or update Sondle. The local build is unsigned.

Extract the ZIP into a writable folder and open PowerShell there. Compare the first command's SHA-256 with the supplied checksum.

```powershell
Get-FileHash .\sondle-native-probe.exe -Algorithm SHA256
.\sondle-native-probe.exe matrix > matrix.jsonl
$LASTEXITCODE
Get-Content matrix.jsonl -Tail 1
.\sondle-native-probe.exe soak 500 0 > burst.jsonl
$LASTEXITCODE
Get-Content burst.jsonl -Tail 1
```

These checks are local. The first deliberately simulates interruptions, bad metadata, refusals, delays, competing work and cancellations. The second verifies 500 fresh reader lifetimes. For the six-hour local test, keep Windows awake and the shell open.

```powershell
.\sondle-native-probe.exe soak 720 21600 > six-hour.jsonl
$LASTEXITCODE
Get-Content six-hour.jsonl -Tail 1
```

Require exit code 0 and the final PASS row. Interrupted runs are incomplete. Keep report files separate. Timing uses microseconds unless a field specifies another unit. A byte seek measures a position and verified read, with no audio output.

The optional command `.\sondle-native-probe.exe speech > speech.jsonl` contacts public speech test files only. Run it where permitted. It discards the media after checking the transport. It cannot verify YouTube playback. Do not supply credentials, personal media, URLs or tokens. Provider tests remain unverified without a provider-approved integration.

[Investigation and source audit](https://github.com/anurag-05-cmd/sondle/tree/investigation/stream-lifecycle/docs/stream-lab)
