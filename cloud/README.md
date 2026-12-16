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
sessions are retained per account. They expire after 30 days. The desktop
keeps the token in memory and requires a new login after exit. Revoke the
GitHub application separately if needed. Never share device codes.

Cloud records contain metadata in plaintext at the application layer.
The service operator can read them. Local audio, files, cover art, search
history, lyrics and media URLs are excluded by the desktop projection.
History and statistics are off by default. Disabling them stops future
sync but keeps existing cloud data. Account deletion removes all current
records and sessions. D1 recovery copies follow Cloudflare retention.
Do not log requests, authorization headers, OAuth responses or user records.

## Production deployment

The deployable source is the cloud directory on main. Keep the desktop branch's API fixtures and schema in sync when updating this directory. Pushes run offline authentication and sync tests, a Wrangler bundle check and local D1 migration. Only manual dispatch from main can publish.

1. Verify the account is on Workers Free with no paid services or billing enabled. Reserve its workers.dev subdomain. Register a GitHub OAuth app for Sondle with device flow enabled. The project homepage can be used as the callback URL for the device flow. No client secret is used.
2. In the GitHub environment named cloudflare-free restrict deployment to main. Set CLOUDFLARE_ACCOUNT_ID and SONDLE_GITHUB_CLIENT_ID as environment variables. Store CLOUDFLARE_API_TOKEN as an environment secret scoped to D1 edit and Workers Scripts edit for this account. Keep it out of source, issue text, logs and chat.
3. Run the Sondle sync on Cloudflare Free workflow on main and confirm the account plan. The workflow trusts the operator's confirmation. It creates the sondle database on first deploy, validates the bundle and migrations locally, applies migrations remotely, then deploys sondle-sync. If a database already exists, check its ownership and set SONDLE_D1_ID to its UUID before retrying. Keep this ID for future deploys.
4. Verify the workers.dev hostname in the dashboard. Test login and two-account isolation with disposable profiles before rollout. Review error rates, CPU, quota usage and the privacy notice. This service stores plaintext metadata and is optional.
5. On the publisher PC, use the reviewed desktop checkout to run ./ci/publisher.ps1 -SyncOrigin https://sondle-sync.SUBDOMAIN.workers.dev with the verified lowercase subdomain. Put only the resulting public JSON in cloud/service.json on main. Preview 6 fetches that file on sign-in, verifies its Ed25519 signature and expiry and pins the origin until exit. Renew before the one-year expiry. Remove the manifest to stop discovery by new clients. Disable the Worker to stop current sessions immediately. Do not release a workers.dev name while a signed record is valid.
6. Smoke test first restore, edits, deletion, retry, logout and account deletion. A build-time HTTPS SONDLE_SYNC_URL remains available for isolated staging builds. Leave it unset in public releases.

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
sync input document at 4 MiB. Larger imports stop with a visible error.
Renames use a new name-derived key. Conflicting playlist edits are resolved
as whole records. There is no item-level merge. Local sync scans the bounded
document to compute deltas. Only changed records cross the network.

Run `node --experimental-sqlite --test test.mjs` on Node 22.14+. The test
adapter uses SQLite transactions and a simulated GitHub provider. It does
not establish deployed OAuth, D1 latency or free-tier CPU compliance.
