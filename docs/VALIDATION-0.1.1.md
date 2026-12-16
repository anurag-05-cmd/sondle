# Windows 0.1.1 validation

16 December 2026 · [Windows candidate](https://github.com/anurag-05-cmd/sondle/actions/runs/49769950032) · [Tested source](https://github.com/anurag-05-cmd/sondle/tree/ab29a5cb9bb342301576dab285b019952faf99c55965dbe653fac4162a4a28d7)

## Memory and CPU

The measurements below use decimal MB. Each pair shows mean / highest sample. The same 1,000 by 700 window and silent WAV ran in 0.1.0, 0.1.1, 0.1.1, 0.1.0 order using [the window probe](tools/measure_window.py). The mixer clock advanced in all four runs. The live comparison used the same [125-second recording](https://www.youtube.com/watch?v=NPdgPZ0u3zQ), headless, with two seconds of warm-up. The player and process tree had equal memory values in both comparisons. CPU is a percentage of total logical processor capacity. Other testing and compilation overlapped some measurements.

| Player and workload | Working set | Private commit | CPU |
|---|---:|---:|---:|
| 0.1.0 visible, paired runs | 28.43 / 28.50 | 8.46 / 8.55 | 0.103% |
| 0.1.1 visible, paired runs | 29.92 / 30.11 | 8.23 / 8.52 | 0.109% |
| 0.1.0 live, headless | 17.97 / 18.27 | 4.74 / 5.21 | 0.034% |
| 0.1.1 live, headless | 18.07 / 18.51 | 5.04 / 5.29 | 0.033% |

The first visible 0.1.1 sample run averaged 82.72 MB working set and peaked at 86.22 MB. Private commit averaged 8.37 MB. The first 0.1.0 run in this session averaged 28.45 MB. A similar high initial reading occurred in the [previous release tests](VALIDATION-0.1.0.md). The cause remains unresolved. A strict 30 MB working-set maximum was **not** met. No working-set trimming was used.

In a separate normal idle test of the extracted players, 100 samples after three seconds of warm-up showed 41.41 → 42.30 MB working set, 12.15 → 11.98 MB private commit and 10.01 → 10.02 MB private resident memory. [Windows reports these separately](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex2). Private resident memory excludes shared pages.

The [standard budget checks](WINDOWS.md) below report the 0.1.1 process-tree peaks. The import fixture adds 2,500 ordered rows during playback and other work. The test uses synthetic data. It cannot establish access to a real Spotify playlist.

| Scenario | Local working set | Local private commit | CI working set | CI private commit |
|---|---:|---:|---:|---:|
| Normal idle | 42.38 | 12.19 | 46.86 | 12.58 |
| 1,000 likes | 43.46 | 12.89 | 45.11 | 12.19 |
| Desktop smoke | 27.22 | 4.44 | 17.53 | 4.11 |
| Combined playback with lyrics | 19.24 | 4.87 | 16.70 | 4.87 |
| Concurrent import | 27.61 | 8.16 | 31.60 | 9.32 |

## Playback and imports

* Both live decodes produced 11,028,480 samples and PCM fingerprint `83d9ff6c9ad5a4a6`. Both transferred 2,025,786 media bytes. Requests fell from 32 to 9 with zero retries. This single example does not establish a service-wide failure rate.
* The 272.79-second Blender reference that returned HTTP 403 on 0.1.0 completed in this test. A successful run does not guarantee future availability. The [native probe](../ci/probe_native.py) verified duration, 24,059,904 samples and a completed track on the first attempt.
* Local HTTP fixtures simulated refused first and subsequent ranges. Tests cover invalidation across ticket copies, distinct 401 and 403 outcomes and the one-step queue rule. Provider-wide failures and repeated denials stop the queue. Media permissions remain with YouTube.
* A public Spotify playlist link populated the name field in a disposable profile. For an independent three-row test, a repeated track link and one missing relationship yielded two matched positions and one explicit unresolved position. Saving the partial list kept both copies of the matched recording. The original playlist in the profile was unchanged. No complete list was available from the URL alone. No live authenticated playlist transfer was tested.
* Tests covered 10,000 pasted links, input limits, mixed and malformed text, repeated items, source order, ambiguous and missing relationships, review and cancellation. See [import limitations](IMPORTS.md).
* Windows CI passed 78 engine and 101 desktop tests, strict Clippy, formatting, installer, migration and transport checks. A redundant local GNU debug desktop build ran out of disk space while linking. Temporary compiler files were cleared. Testing used the verified optimized MSVC executable from CI. The player inside the portable ZIP matched the separately uploaded executable with SHA-256 `b3397571cc42f492e8e2e5113a9b58a74f52b0964fbea66129c632ec8bc38ded`.

## Published downloads and update

After [stable promotion](https://github.com/anurag-05-cmd/sondle/actions/runs/49772631046), anonymous downloads through the latest release links returned the [Windows installer](https://github.com/anurag-05-cmd/sondle/releases/download/v0.1.1/Sondle-Setup-x64.exe), [portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/download/v0.1.1/Sondle-Portable-x64.zip), signed update manifest and [checksums](https://github.com/anurag-05-cmd/sondle/releases/download/v0.1.1/SHA256SUMS). All four published hashes matched the installer, ZIP, player and manifest.

In an isolated Windows profile, 0.1.0 detected and downloaded the public 0.1.1 update. Installing from Settings restarted Sondle with the expected executable hash. The saved like, both playlist positions containing the same recording, volume, autoplay setting and listening statistics survived the update.

A separate [hosted YouTube check](https://github.com/anurag-05-cmd/sondle/actions/runs/49772630985) failed with `BotVerificationRequired`. The successful local full-track tests establish playback on the tested connection only. Sondle does not bypass YouTube verification.
