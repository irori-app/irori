# Irori Addons Edge API (`addons.irori.app`)

Cloudflare Worker backed by D1 and R2 that powers dynamic catalog metrics, privacy-preserving download counts, OAuth-authenticated upvotes, and zero-git addon submissions for `irori-app/irori-addons`.

## Architecture and privacy invariants

1. Unsigned `GET /v1/metrics.json` returns `{ generated_at, packs }` with `Cache-Control: public, max-age=60`, matching `crates/packs/src/catalog/metrics.rs::MetricsSnapshot` so desktop clients merge live counts without invalidating the Ed25519-signed `catalog.json`.
2. Anonymous download counting truncates client IPs to `/24` (IPv4 and IPv4-mapped IPv6) or `/48` (IPv6) immediately, hashes the coarse prefix with a volatile 256-bit daily salt stored only in Worker isolate memory, and batches counter deltas into D1. No raw IP, subnet prefix, or daily salt ever leaves isolate memory.
3. Upvotes and addon authorship require an opt-in GitHub or Discord OAuth account that is at least 7 days old. D1 stores only `HMAC-SHA256(UPVOTE_PEPPER, provider + ":" + provider_user_id)` and never stores raw OAuth user IDs.
4. Zero-git submissions stream `.zip` uploads (up to 20 MiB by default for packs and 4 MiB + 128 KiB for extensions) directly from `request.body` through an O(1)-memory byte-cap and SHA-256 `TransformStream` into R2 staging (`STAGING_BUCKET`). Pull requests in `irori-app/irori-addons` carry only the small JSON metadata file (`submissions/<addon_id>.json`) containing the checksum and R2 staging key.

## Signed releases

Bind PUBLIC_CATALOG to the dedicated irori-addons-published bucket. Keep STAGING_BUCKET separate and private. Use the [offline release procedure](../../scripts/addons/RELEASE.md) to verify the objects before deployment. The public read routes expose no staging keys or directory listings. A missing public binding fails closed. The Worker has no signing key. Community intake rejects the reserved irori. namespace, including tokens issued before the restriction.

## Endpoint contract

| Method and path | Auth | Response and behavior |
| --- | --- | --- |
| `GET, HEAD /v1/root.json` and `/v1/catalog.json` | Public | Signed JSON objects with 60-second revalidation, capped at 256 KiB and 8 MiB respectively. |
| `GET, HEAD /v1/packages/id-1.2.3.irori-ext.zip` | Public | Stream a released ZIP of at most 4 MiB plus 128 KiB with immutable caching. |
| `GET /v1/health` | Public | `200 OK` `{ "status": "ok" }` with `Cache-Control: no-store`. |
| `GET /v1/metrics.json` | Public | `200 OK` `{ "generated_at": <unix>, "packs": { "<id>": { "downloads": n, "upvotes": n } } }` with `Cache-Control: public, max-age=60`. |
| `POST /v1/downloads/:id` or `GET /v1/downloads/:id` | Public | Validates reverse-DNS `:id`, deduplicates per `(utc_day, addon_id, subnet_hash)`, batches D1 increments via `ctx.waitUntil`. Returns `202` (`POST`) or `200` (`GET`). |
| `POST /v1/auth/oauth/callback` | Public | Exchanges `{ provider, code, redirect_uri? }` with GitHub or Discord, rejects accounts younger than 7 days (`403`), and returns short-lived `access_token` plus `refresh_token`. |
| `POST /v1/auth/refresh` | Refresh JWT | Exchanges `{ refresh_token }` for a new short-lived `access_token`. |
| `POST /v1/upvotes/:id` | Bearer JWT | Idempotently adds one peppered HMAC upvote in D1 and updates `addon_metrics.upvotes`. |
| `DELETE /v1/upvotes/:id` | Bearer JWT | Idempotently removes the caller's upvote and updates `addon_metrics.upvotes`. |
| `POST /v1/submissions/init` | Bearer JWT | Verifies `addon_authors` ownership (`403` on hijack) and the per-kind size limit (`413`), returning a short-lived signed `upload_token` and staging `r2_key`. |
| `PUT /v1/submissions/upload/:token` | Bearer JWT + token | Streams archive directly to R2 staging with the same per-kind limit (`413`) and streaming SHA-256 verification (`422` on mismatch). |
| `POST /v1/submissions/finalize` | Bearer JWT | Verifies R2 staging object and ownership, commits `submissions/<addon_id>.json` (metadata, SHA-256, R2 key), and opens or updates the PR on `irori-app/irori-addons`. |

## Setup and deployment

1. Create the D1 database and R2 staging bucket in Cloudflare and replace `REPLACE_WITH_D1_DATABASE_ID` in `wrangler.jsonc`.
2. Apply the D1 migration:
   ```bash
   wrangler d1 migrations apply irori-addons-edge --remote
   ```
3. Provision required secrets with `wrangler secret put` (never commit secrets into `wrangler.jsonc` or source files):
   - `JWT_SIGNING_KEY`
   - `UPVOTE_PEPPER`
   - `UPLOAD_TOKEN_SECRET`
   - `GITHUB_OAUTH_CLIENT_ID`
   - `GITHUB_OAUTH_CLIENT_SECRET`
   - `DISCORD_OAUTH_CLIENT_ID`
   - `DISCORD_OAUTH_CLIENT_SECRET`
   - `GITHUB_APP_TOKEN`
4. Regenerate Wrangler binding types after editing bindings (`wrangler types`) and deploy with `wrangler deploy`.

## Offline verification

Run the full offline test suite without network access or `node_modules`:

```bash
cd services/addons-edge
bun test
```
