# HTTP 403 investigation after Experimental 11

**Release decision: hold Experimental 12.** A refusal of a media range explains the downstream read failure in these sessions. The service did not disclose which authorization condition it evaluated. There is no verified change that makes the denied requests authorized.

## Matched Windows observations

The comparisons below use numeric traces from the same PC and the production resolver, HTTP reader, decoder and CPAL consumer. Ranges are inclusive. The recording and reported representation length match within each row. Independent sessions do not share a proven identical signed ticket, CDN connection or visitor. Earlier runs and build hashes are in the [Experimental 11 comparison](CI-V2-BUFFERING.md).

| Recording | Successful observation | Refusal |
|---|---|---|
| Cosmos Laundromat, 11,824,961 bytes | V10 received 206 on 1,779,252–1,844,787 at 110 s. E11 also reached 143.577 s in the delayed seek sequence. | E11 received 403 on **exactly** 1,779,252–1,844,787 at 110 s. In both immediate jumps a forward transfer was outstanding and a callback had yet to acknowledge startup. Prefix and forward sizes differed between builds. |
| Caminandes 3, 2,430,993 bytes | E11 played to 150.140 s. The 206 covering 1,687,552–1,949,695 contains the complete later refused range. | E11 received 403 on 1,778,788–1,844,323 during the immediate 110 s jump. |
| Glass Half, 3,126,644 bytes | E11 GUI playback received 206 on 892,928–1,155,071 and 1,155,072–1,417,215 and continued past 96 s. | After three completed seeks in another E11 run, 787,176–1,049,319 succeeded. The next sequential range, 1,049,320–1,311,463, was refused. The last consumed position was 58.499 s. |
| Caminandes 2, 2,365,262 bytes | Earlier queue tests played the prefix only. They provide no positive evidence for the later range. | New instrumented run, no seek. Read-ahead at 892,928–1,155,071 received 403 after five verified responses. Last consumed position was 54.929 s. |

The starting offset alone, crossing 1 MiB, the size of the request, a seek, overlapping transfers and a specific elapsed time all fail as universal explanations. These traces are compatible with session-dependent media access. They cannot distinguish an authorization policy from an undocumented context requirement. No result establishes a particular token requirement.

## New sequential reproduction

A local diagnostic Windows engine build used an isolated profile, a 2% player setting and the Windows endpoint. This was an engineering build, not a packaged release. The test began before confirmation that the project has no approved direct media integration. It stopped at the refusal. No later live attempt was made.

* The player selected AAC at 130,510 bps. The media URL round-tripped unchanged through initial parsing. The resolver reported 21,600 s remaining. All six HTTP exchanges used HTTP/1.1. There was no redirect or ticket renewal.
* Verified ranges were 0–40,959, 40,960–106,495, 106,496–368,639, 368,640–630,783 and 630,784–892,927. There were no other outstanding transfers when the sixth request started at 50.927 s. The 403 arrived about 4.8 ms later. The response Date placed expiry 21,549 s in the future. That rules out the advertised expiry for this request. A signed URL may still be refused before expiry.
* The request used a date validator. The response reported zero body bytes and no WWW-Authenticate, Retry-After, Proxy-Authenticate or Proxy-Status. The absence of these fields supplies no policy reason. The player exhausted available input about 4.6 seconds later. No retry, starvation marker or natural queue advance occurred. The local failure report contained 572 numeric events.
* HTTP semantics allow a refusal with no explanation. See [RFC 9110 §15.5.4](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.4). The repository's [account integration](ACCOUNTS.md) covers library metadata. [YouTube Developer Policies](https://developers.google.com/youtube/terms/developer-policies) require express permission for undocumented services and restrict separate audio playback. An open license on a recording does not supply the project with an approved direct media interface. No credential, player profile, signed URL or request was changed to evade a denial.

## Verified local changes

The recorder now stores the initial URL round-trip result, protocol on error, validator kind, remaining lifetime against response Date when available, refusal coordinates and presence flags for authentication, retry and proxy indications. Unknown clock and expired ticket states are distinct. Header values, URLs, credentials and raw responses are excluded. The final version records clock and validator observations on every signed response. The live diagnostic build sampled the initial response and the refusal in this trial.

A packet read blocked by a provider refusal now records **media_read_refused** when both an input permission error and a latched denial exist. A packet error alone retains the decoder failure label. This corrects diagnostic attribution only. Network policy, validation, playback state, cache and denial handling are unchanged.

* A test with pinned dates and the same forward span 892,928–1,155,071 exercises both 206 and 403. It checks the preceding verified block, successful read or explicit permission error, no retry and no false end of media. A second test covers absent, ambiguous and expired clocks and private challenge headers.
* In paired Windows endpoint tests using an identical loopback AAC fixture, E11 and the diagnostic binary each received one 206 then one 403, sent zero further requests and preserved the failed selection without a natural transition. E11 emitted decoder_packet_failure. The updated engine emitted media_read_refused. This tests error classification only.
* Local Rust checks passed 58 library, 47 binary and one integration test. Three ignored tests were excluded. Library Clippy passed with warnings denied for the project.

Future live acceptance requires an authorized provider integration and the same denied workloads to succeed on a packaged Windows build. The comparison must include an immediate 110 s seek, sustained sequential playback past the failure region, the seek sequence from the E11 report, matching PCM and natural completion. No raw user report is included.
