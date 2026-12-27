# Windows transport soak

[Investigation PR and result addendum](https://github.com/anurag-05-cmd/sondle/pull/2) · [Reproduction](reproduction.md)

The required **live desktop YouTube soak is BLOCKED and UNVERIFIED**. There is no approved native audio-only contract available to this project. No number of synthetic iterations qualifies for this gate.

## Independent resource experiment

One Windows x64 GNU release process at [2fe29b9](https://github.com/anurag-05-cmd/sondle/commit/2fe29b98f24e28c5144f8555c16acf8590e6d4c799da32eeba8bd4c651b396ab), SHA-256 `1083883856481c316df49a8123b3ce74be264ca47f9a1404dfa04ac51833eb8e`, started on 27 December 2026 at 12:15:48 UTC. The command was `sondle-native-probe.exe soak 720 21600`. A 30-second cadence across six hours tests idle socket reuse, cancellation ownership at teardown and repeated open/drop with a persistent runtime. Every iteration checks the prefix, content of the entire stream, EOF and four random-access reads. A synthetic server and byte checker run in the same process. There is no real-time decoder, resolver HTTP call, media service, automatic track change, user profile, external TLS connection or audio endpoint.

Initial calibration was discarded. A nonblocking test listener on Windows produced accepted sockets that spun when idle. The corrected fixture explicitly restores blocking reads with a timeout. That finding belongs to the fixture. There is no evidence of this listener in the application.

At the first 40 completed readers the process had transferred 47,685,520 bytes in 280 requests over one connection. At 1,170.119 s the sample showed 105 handles, two Tokio tasks, 2,617,344 bytes of private commit, 10,280,960 bytes of working set and 1.766 process CPU seconds. Each quiescent sample had zero pending transfers, active transfers and reserved pages. A separate process query at about 18 minutes saw four threads. This is an interim observation. It does not establish six-hour success.

For the final result check the PR addendum and the local Windows evidence bundle. Require all 720 sample records, 858,339,360 verified bytes, clean counters at all 720 teardowns, the terminal synthetic PASS and successful process exit. The final 30 seconds follow the last sample. Compare the five equal groups over time, including allocation and working-set trends. The [two shorter cohorts](evidence/numeric-summary.json) are separate runs.
