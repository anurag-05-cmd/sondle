# Sondle sync deployment

This is an optional service. An unconfigured player works locally. Use a dedicated
Cloudflare **Free** account. Do not attach billing or enable Workers Paid.
The code uses one Worker, two local rate limit bindings and one D1 database.
There is no KV replication delay, object bucket, scheduled job or background socket.

## Capacity and privacy

[Workers limits](https://developers.cloudflare.com/workers/platform/limits/)
list 100,000 requests/day and 10 ms CPU per invocation.
[D1 pricing](https://developers.cloudflare.com/d1/platform/pricing/) lists
5 million rows read/day, 100,000 rows written/day and 5 GB total storage.
[D1 limits](https://developers.cloudflare.com/d1/platform/limits/) cap each
free database at 500 MB and each invocation at 50 queries. Index changes
and trigger writes consume quota too. An initial import costs more than a
delta. Monitor D1 rows written, CPU and remaining space before expanding
access. Daily exhaustion interrupts sync. It must never block local playback.
The 4 MiB logical account limit excludes indexes, keys and metadata. It does
not guarantee room for a particular number of listeners. Rate limits apply
[per Cloudflare location](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/).
They cannot prevent distributed exhaustion. Test CPU, deletion of a large
account and import volume on Free before opening public registration.

Registration and recovery use [GitHub OAuth device authorization](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps).
Use a dedicated OAuth application without additional scopes. The Worker
reads the authenticated numeric GitHub ID, discards the provider token and
returns a random Sondle session. D1 stores its SHA-256 digest. At most eight
sessions are retained per account. They expire after 30 days. From Windows Preview 7 the desktop saves the Sondle session in Windows Credential Manager, scoped to this PC and account generation. Sign-out removes that credential. If Windows refuses storage the session lasts until exit. Revoke the
GitHub application separately if needed. Never share device codes.

Cloud records contain metadata in plaintext at the application layer.
The service operator can read them. Local audio, files, cover art, search
history, lyrics and media URLs are excluded by the desktop projection.
History and statistics are off by default. Disabling them stops future
sync but keeps existing cloud data. Account deletion removes all current
records and sessions. D1 recovery copies follow Cloudflare retention.
Do not log requests, authorization headers, OAuth responses or user records.

## Deployment

Use the [production deployment instructions on main](https://github.com/anurag-05-cmd/sondle/tree/main/cloud).
Preview 6 and later fetch signed service metadata on sign-in. The public player
does not need rebuilding to enable backup. Keep staging overrides out of releases.

## API v1

POST JSON with Content-Length, no browser Origin, and at most 65,536 bytes.
All routes except login require Authorization Bearer followed by the Sondle
session. Never provide a GitHub token or a user ID. Responses are no-store.

| Route | Request | Response |
|---|---|---|
| /v1/login | {} | code, display, interval, expires |
| /v1/login | {"code":"device code"} | token, login, account after GitHub approval |
| /v1/sync | {"cursor":0,"changes":[]} | page, cursor, more, accepted |
| /v1/logout | {} | ok, current session revoked |
| /v1/delete | {"confirm":"account generation"} | ok, account and sessions removed |

Enter display at https://github.com/login/device. Poll only during this flow,
respect interval, increase by five seconds on slow_down, and stop at expiry.
Reauthenticate on 401 outside the device flow. Retry 429 after a minute.
A 413 signals quota exhaustion. Back off on 503.

Each change has key, base and value. A zero base inserts only if absent.
Updates compare the previous server sequence. A null value is a tombstone.
A stale edit returns null in accepted. The authoritative remote version wins.
Rows and cursor are read in the same D1 batch. Read at most 16 changes and
write at most 16 per request. A lost acknowledgement is safe to retry
because the previous sequence cannot apply again. Export starts at cursor
zero with no mutations and follows more until false. Account generation
prevents accidental reuse of another account's local sync state.

Keys use like, list, album, artist, hidden, stats, history or settings with
a colon and an identifier. A playlist is an ordered list of track objects.
The current desktop caps a playlist at 256 tracks or 16 KiB and the local
sync input document at 4 MiB. Oversized playlists remain local with a partial backup warning. Other eligible records continue syncing. An oversized local input document still stops sync.
Renames use a new name-derived key. Conflicting playlist edits are resolved
as whole records. There is no item-level merge. Local sync scans the bounded
document to compute deltas. Only changed records cross the network.

Run `node --experimental-sqlite --test test.mjs` on Node 22.14+. The test
adapter uses SQLite transactions and a simulated GitHub provider. It does
not establish deployed OAuth, D1 latency or free-tier CPU compliance.
