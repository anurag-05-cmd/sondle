# Branch and storage audit

Inventory on 17 December 2026 after opening the experimental branch and before pruning. Behind and ahead are commit counts against main at 50aba5f. Tips are abbreviated. Only the experimental branch continued to advance during the audit. Each removed tip is an ancestor of main. We checked branch protection, release and tag references, documentation, workflow triggers, pull requests and per-branch run history. No open pull request or active job needed any removed branch. Both workspaces fetched with pruning after remote removal. No published tag or release changed.

## Remote (21 to 9)

| Branch | Tip | Behind | Ahead | Exact tags | Outcome |
|---|---|---:|---:|---|---|
| check/discovery-013 | 01955453e876 | 36 | 1 | – | Kept. Unique three-seed discovery probe |
| experimental/audio-engine-v2 | ef7d56755fc8 | 0 | 1 | – | Kept. Active V2 work |
| experimental/innertube | d667e1adfa61 | 47 | 0 | – | Deleted. Merged |
| main | 50aba5f5f751 | 0 | 0 | – | Kept. Stable branch, unchanged |
| perf/windows-024 | 9f261c000a00 | 4 | 0 | – | Kept. Still referenced by the stable endurance workflow |
| perf/windows-024-probe | 24507ab9415c | 3 | 3 | – | Kept. Unique timed pointer and provider probes |
| playback-checks | 515f439a3035 | 142 | 7 | – | Kept. Unique playback regressions |
| probe/radio-0.1.3 | ed91f0821e76 | 32 | 1 | – | Kept. Unique typed song seed |
| release/0.1.0 | 580fa329e976 | 53 | 0 | v0.1.0 | Deleted. Merged and tagged |
| release/0.1.1 | ab29a5cb9bb3 | 49 | 0 | v0.1.1 | Deleted. Merged and tagged |
| release/0.1.2 | a5f765b68249 | 41 | 0 | – | Deleted. Merged including reporting changes after the release tag |
| release/0.1.3 | 50fd2dd9cad9 | 33 | 0 | v0.1.3 | Deleted. Merged and tagged |
| release/0.2.0 | 33258238856a | 22 | 0 | v0.2.0 | Deleted. Merged and tagged |
| release/0.2.1 | 5c8703fe563e | 16 | 0 | v0.2.1 | Deleted. Merged and tagged |
| release/0.2.2 | d998d3282663 | 11 | 0 | v0.2.2 | Deleted. Merged and tagged |
| release/0.2.3 | 55cdfb43aa19 | 7 | 0 | v0.2.3 | Deleted. Merged and tagged |
| release/0.2.4 | b59845e3607b | 2 | 0 | v0.2.4 | Kept. Active signed release provenance |
| releases/windows-preview-5 | 4536fda9b818 | 132 | 0 | windows-0.1.0-preview.5 | Deleted. Merged and tagged |
| sondle-desktop | ec37f8d77493 | 152 | 0 | – | Deleted. Merged |
| sondle-preview8-integration | 59cbe63a829a | 121 | 1 | – | Kept. Unique listening ledger |
| sondle-upgrades | d667e1adfa61 | 47 | 0 | – | Deleted. Merged |

## Local sondle (12 to 9)

| Branch | Tip | Behind | Ahead | Exact tags | Outcome |
|---|---|---:|---:|---|---|
| archive/preview8-local | 95060c5268a6 | 152 | 30 | – | Kept. Unmerged local commits |
| experimental/audio-engine-v2 | 8c89d2d88c22 | 0 | 2 | – | Kept. Active V2 work |
| experimental/innertube | 3ff80a2235a6 | 96 | 0 | innertube-3ff80a2235a6 | Deleted. Merged and tagged |
| local/profiler | 523ccd16698d | 207 | 1 | – | Kept. Unmerged local commits |
| local/windows-preview-2 | bb4ea0ec2b22 | 207 | 4 | – | Kept. Unmerged local commits |
| local/windows-preview-3 | efae7791a0fe | 207 | 6 | – | Kept. Unmerged local commits |
| local/windows-preview-4 | ed4730746978 | 207 | 8 | – | Kept. Unmerged local commits |
| local/windows-preview-5 | ec2b9820dbd5 | 207 | 14 | – | Kept. Unmerged local commits |
| local/windows-preview-publisher | 8b0a6dcc2e53 | 207 | 2 | – | Kept. Unmerged local commits |
| main | 126598249f57 | 207 | 0 | – | Kept. Stable branch, unchanged |
| sondle-desktop | 3fa3845a528a | 195 | 0 | – | Deleted. Merged |
| sondle-upgrades | ab498214f2c9 | 111 | 0 | – | Deleted. Merged |

## Local sondle-current (18 to 9)

| Branch | Tip | Behind | Ahead | Exact tags | Outcome |
|---|---|---:|---:|---|---|
| archive/innertube-378d4fa | 378d4fae1341 | 102 | 6 | – | Kept. Unmerged local commits |
| archive/innertube-a6f3ec0 | a6f3ec06fe6b | 112 | 7 | – | Kept. Unmerged local commits |
| experimental/innertube | 7f639d184546 | 85 | 0 | innertube-7f639d184546, innertube-latest | Deleted. Merged and tagged |
| integrate/013 | b7fe03e43321 | 31 | 0 | – | Deleted. Merged |
| local/innertube-repair | c7ac23a1ab29 | 94 | 0 | innertube-c7ac23a1ab29 | Deleted. Merged and tagged |
| main | 50aba5f5f751 | 0 | 0 | – | Kept. Stable branch, unchanged |
| perf/windows-024 | 9f261c000a00 | 4 | 0 | – | Kept. Still referenced by the stable endurance workflow |
| perf/windows-024-probe | 24507ab9415c | 3 | 3 | – | Kept. Unique timed pointer and provider probes |
| probe/radio-0.1.3 | ed91f0821e76 | 32 | 1 | – | Kept. Unique typed song seed |
| release/0.1.0 | 580fa329e976 | 53 | 0 | – | Deleted. Merged |
| release/0.1.2 | a5f765b68249 | 41 | 0 | – | Deleted. Merged including reporting changes after the release tag |
| release/0.1.3 | 8d80d5362de3 | 39 | 4 | – | Kept. Unmerged local commits |
| release/0.2.0 | 33258238856a | 22 | 0 | – | Deleted. Merged |
| release/0.2.1 | 5c8703fe563e | 16 | 0 | – | Deleted. Merged |
| release/0.2.2 | d998d3282663 | 11 | 0 | – | Deleted. Merged |
| release/0.2.3 | 55cdfb43aa19 | 7 | 0 | – | Deleted. Merged |
| release/0.2.4 | b59845e3607b | 2 | 0 | – | Kept. Active signed release provenance |
| sondle-upgrades | bbbbb0c3b9ac | 116 | 4 | – | Kept. Unmerged local commits |

## GitHub storage

Of 16 caches, eight on retired release refs were deleted (5,793,821,538 bytes). A second inventory verified only main and release/0.2.4 caches remained before new runs completed. Removed IDs were 12305972530, 12305213704, 12303913880, 12299614222, 12258097915, 12252040598, 12234942239, 12230415623.

Of 336 artifacts, removed only five core-test-binary intermediates on retired sondle-desktop and sondle-windows-validation refs after verifying completed runs (16796088222, 16795443851, 16795012560, 16794280104, 16792959521). The follow-up count was 331. Preserved historical candidate binaries, lockfiles, release assets, traces and timings. New short-lived probes expire in 7 days, builds in 14 days, measurements in 30 days and verified bundles in 60 days. Published assets have no Actions expiration.
