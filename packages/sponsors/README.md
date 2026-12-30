# Netcatty sponsor directory

The desktop app reads `GET https://sponsors.netcatty.app/v1/providers` on startup if its local copy is missing or older than 24 hours. While running it refreshes daily and at the next scheduled listing change. The response contains the schema, release number and ordered, enabled providers. A valid empty directory removes every listing. Invalid responses leave the last valid directory intact. Offline clients keep the last valid download and enforce each listing's expiry. A new client without a cached directory waits for its first successful download. `initial.json` is a seed and test fixture only.

## Publishing

Open [the admin page](https://sponsors-admin.netcatty.app/) and sign in using the owner's email code. Add a unique lowercase ID, URLs, protocol, model IDs (first is the default), optional context length, English copy, translations and an optional small PNG. Enable the entry and check the preview. Drag-free up/down buttons control order. Publish writes an immutable release. The history dialog loads any of the most recent 25 versions as a draft. Publish again to restore it. A stale tab cannot overwrite a later release.

IDs connect saved configurations with model suggestions and promotions. Never reuse a retired ID for another company. A refresh cannot change a saved endpoint or API key. The directory is public. Never enter API keys, private referral credentials or personal data. The dashboard counts requests by UTC day, including tests and retries, without collecting installation IDs. It cannot measure unique users.

## Sponsorship periods

The Kumo admin uses a separate provider detail view and modal editors. Open 登记赞助 or 续期 to record a payment. All dates are displayed in Beijing time (UTC+8). Each record has an ID, currency, integer hundredths of a unit, a private note, and start and end instants as Unix seconds. Start is inclusive and end is exclusive. Overlapping or adjoining periods keep the listing live without extending it by double-counting days. Gaps hide the listing. Turning a provider off overrides the schedule.

Save edits to the draft and publish together. Drafts are local to the current page. Releases store private terms alongside metadata in D1. Only the allowlisted metadata, the current listing expiry and the next directory refresh time are served publicly. Payments cannot be dropped on a history restore, and providers with payments can be unpublished without losing their ledger. A missing ledger on a pre-existing listing preserves its prior availability until the first period is entered. New listings without periods stay hidden. No paid dates or amounts are inferred from the original directory.

## Maintenance

Run `npm ci`, `npm test` and `npm run build` here with Node 24. Deploy `dist/worker.js` as the ES module of the Cloudflare Worker `netcatty-sponsors` on the two custom domains above. Disable workers.dev and preview URLs. Keep Worker request logs disabled.

- Bind `DB` to the D1 database `netcatty-sponsors`. Apply `schema.sql` once. For a fresh database, insert the validated JSON array from `initial.json` as release 1 with a bound parameter. Never reseed on deploy.
- Protect the entire admin hostname with Cloudflare Access using one-time PIN and one allow policy for the owner's exact email. Set secret `OWNER` to that address, `ISSUER` to the HTTPS Access team origin and `AUD` to this application's audience tag. Keep all three bindings on redeploy. Rotate the policy and secret together if ownership changes.
- Verify that the public directory returns 200, the public host returns 404 for admin paths and unauthenticated admin requests are redirected to Access. No public write endpoint exists.
