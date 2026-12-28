# Refusal handling after the library comparison

The initial YouTube media refusal is unresolved. The changes below address two
local failure paths. They do not change the requested range, signed URL,
credentials or client identity. No provider retry or library fallback was added.

## What the reports establish

Running `python ci/stream_reports.py REPORT_DIRECTORY` on the 23 available
Windows snapshots (four V7, five V9, five V10 and nine V11) yielded 8,074
distinct event occurrences in seven groups. There were 96 HTTP 206 responses,
18 redirects and 17 HTTP 403 responses. Eleven refused spans crossed the
1,048,576-byte boundary and six started above it. All 17 targeted bytes beyond
that boundary. There were also 12 successful returned ranges reaching beyond it
(one V9, ten V10, one V11). Three header events could not be paired to spans.
The 206 counts above use returned_end, independent of request pairing.

In V9 operation 29, the CDN returned bytes through 1,064,959 then refused the
next request starting at 1,064,960. In V11 group 5, operation 34 received
a range through 2,293,891 and operation 35 had a refusal at 901,120–1,163,263.
Those operations may involve different recordings or grants. These snapshots
are selected by failure triggers and cannot estimate a general refusal rate.
See the [matched recordings](../CI-V2-HTTP-403.md) and
[redacted groups](evidence/windows-reports.jsonl).

No ticket renewal event occurs in these groups. The player API and media CDN
are different stages. The two reproduced defects below cannot establish the
CDN decision. [HTTP 403](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.4)
does not require a reason. [YouTube's documented policies](https://developers.google.com/youtube/terms/developer-policies)
restrict undocumented access and audio separation. No approved native grant
was available for a matched YouTube trial. Live YouTube verification is blocked.

## Reproductions against fa3ef920

* In `cancelled_owner_does_not_replay_a_completed_refusal`, one resolver owns the
  lookup, a second listener joins, and the owner cancels just as the lookup
  returns a 403. The original code let the listener call its own resolver,
  returning the test sentinel Network. The corrected listener receives
  HttpForbidden. The owner still receives cancellation. An abandoned lookup
  with no provider decision still permits takeover. The provider also preserves
  completed access decisions through player cancellation and visitor backoff.
* In `transient_renewal_failure_is_not_a_shared_access_refusal`, an expiring
  ticket needs a replacement. A transient lookup failure originally populated
  the shared denial with TransientNetwork. It now fails that read without
  invalidating other readers. Explicit refusals and rate limits still latch.
  No expired URL is reused. The only media request is the initial prefix.

Both tests failed before the changes and passed afterwards. The Windows GNU
release suite passed 60 library, 50 binary and one integration test with
three ignored. Run `cargo test --release --locked` to repeat the offline checks.
The prior library comparison used a different binary. None of these results
is evidence of a repaired live YouTube grant.
