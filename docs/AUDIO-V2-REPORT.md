# Sondle Audio Engine V2 Experimental

This unsigned Windows x64 experiment uses a separate profile. Run the EXE
directly or extract the portable ZIP. The optional per-user installer has a separate application ID.
There is no automatic update. See AUDIO-V2.md for opt-in import. Keep the stable installation.

## Comparison

The stable reference is the 0.2.4 executable published as veloce.exe,
SHA-256 `2ad2f0ac7d03e10333982ae352bb6637676120c7b7ebad88d8b8e37b090ab92b`.
Its digest matches the locally archived candidate. The base main commit is
`50aba5f5f751144caf7c8a246965febde3db5158ed2eab194f62e24172e2143c`.
The release job attaches comparison.json with the two executable hashes,
100 samples per layout and operation, p50/p95/p99 latency, range counts,
verified payload bytes, cumulative phase timings, accelerated process CPU,
and short active memory samples. The stable and V2 consumer paths differ.
A missing metric is unknown. Software consumption excludes WASAPI and hardware.

### Local development observations

Windows GNU release decoder microbenchmark, 1,500 identical in-memory
stereo packets repeated six times, 48 kHz, 20 ms. CPU includes checking the
decoded floats. Seek trials reset the decoder and decode five packets, 200
times. The machine also compiled software during the test.

| Decoder | CPU ms/audio s | One core | Private commit B | Peak WS B | Test EXE B | Reset + 100 ms p50/p95/p99 µs |
|---|---:|---:|---:|---:|---:|---:|
| opus-decoder 0.1.1 | 1753.30 | 175.33% | 1335296 | 6078464 | 1532416 | 187220 / 277676 / 320178 |
| libopus via opus 0.3.1 | 3.99 | 0.40% | 1429504 | 5832704 | 1791488 | 317 / 2258 / 8327 |

The first uninterrupted 30 seconds yielded 1,440,000 frames per decoder.
RMS difference was 0.0000100, 89.18 dB relative to native output. Both
peaked near 0.631. Repeating the encoded corpus without resetting the codec
produced over-range native floats at the artificial loop seam. Output is
clamped after DSP. The native decoder's CPU and seek advantage justified
the extra 259,072 bytes in the test binary. These numbers are workload and
machine specific. They establish neither subjective fidelity nor an inherent
difference between Opus and AAC. See codecs.txt for the independent MSVC run.

A local debug build decoded 191.704 s AAC and 180 s stereo Opus over
loopback in 8 and 10 verified transfers respectively. Single delayed probes
at 155 s took 1 / 1 / 2 requests for AAC / front cues / tail cues.
After seeking back to 2 s, the same jumps took zero requests and 1.74 /
3.93 / 3.23 ms to the software consumer. These are individual observations.

The first hosted Windows MSVC run (50124921461, decoder job 154556605620)
measured 6.16 versus 389.41 CPU ms/audio s (0.62% versus 38.94% of a core)
for native versus Rust. Peak working sets were 4,435,968 and 4,489,216 bytes,
private commits 1,236,992 and 1,200,128 bytes, binaries 710,144 and 464,384
bytes. Reset and decode took 612/651/679 and 38,837/40,906/46,628 microseconds
at p50/p95/p99. Relative difference measured 89.18 dB.

## Known limitations

- No live-provider latency, audible gapless transition, physical device
  timing or complete UI parity claim. Verification and rate limits still apply.
- Nonstandard fragment offsets, missing indexes, edit lists, priming and
  unusual channel layouts need additional corpus testing. Unindexed remote
  jumps have a transfer ceiling. Unsupported seeks can roll back or stop
  with the item selected. The resampler uses linear interpolation.
- Cached bytes are private to one open representation. Reopening a queue
  can require new HTTP requests. Download ownership and credentials are
  deliberately excluded from stable profile import.
- The resource targets remain objectives. A cache cap does not cap the whole
  process. The 5-second active sample does not establish long-term stability
  or idle memory. Device changes can require reopening the output.
