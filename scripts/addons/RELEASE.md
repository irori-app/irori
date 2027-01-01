# Extension origin runbook

Run this on protected maintainer machines with Python 3.11+, Git, the optional Python cryptography package, a trusted Irori CLI and a clean checkout. Nothing in this workflow uploads files. The only public output is the reviewed site tree. Keep keys, receipts, release logs and source review outside that directory. Do not use a rehearsal key, a pilot catalog, or an example author for a public release.

## Trust and separation

1. The root custodian and release operator independently provision separate Ed25519 signing keys. The offline tools accept PKCS#8 PEM files on POSIX owned by the invoking user with private permissions (0600) and a single hard link. Protect the signing host and encrypted storage. Give the root custodian the release operator's public PEM only. Confirm its fingerprint out of band.
2. The custodian runs the command below once for a new origin. It creates public bootstrap.json and a signed root.json. Deliver them through an authenticated channel. Review the bootstrap fingerprint independently. Keep the private root offline. This path initializes one root signer and one catalog signer with two years of validity.

```sh
python3 scripts/addons/release.py init-root --root-key "$OFFLINE_KEY" \
    --catalog-public "$CATALOG_PUBLIC_PEM" --output "$PUBLIC_KEYS"
```

3. A production client must embed that exact public bootstrap. Unset IRORI_ADDONS_REHEARSAL and IRORI_REHEARSAL_DIR, export IRORI_ADDONS_ROOT_JSON from bootstrap.json and run the packaging check and the release_root_can_bootstrap test. Keep the default HTTPS origin. Builds without a trusted root retain local installation. Never learn the initial trust root from the public host.
4. Keep a protected release log with the bootstrap fingerprint, sequence, head digest and expiration. Use one writer at a time. Before every update, independently confirm the deployed head against that log. The signer rejects a different base. An operator must serialize deployment and recheck the live head before switching indexes. Never use the initial command to reset an established origin.

## Review and stage official packages

Use the exact pinned source revision in the reviewed checkout. Generate the source inventory with `python3 scripts/extension_catalog.py --write`. A reviewer checks the two source files, independent ZIP SHA-256 pins in reviews.json, version increases, license, compatibility, permissions and changes. The existing pins form the input to the plan. They do not grant production approval. The plan only selects official files at the actual Git revision, excluding the pilot's synthetic Backlog versions and fictitious publisher. Confirm provenance and inspect every proposed change before signing.

```sh
set -- --root "$PUBLIC_KEYS/root.json" --bootstrap "$PUBLIC_KEYS/bootstrap.json" \
    --revision "$(git rev-parse HEAD)" --reviewer "$REVIEWER"
# Only for the first release
set -- "$@" --head initial
# For later releases use the following instead of --head initial
# set -- "$@" --site "$PREVIOUS" --head "$HEAD_DIGEST"
python3 scripts/addons/release.py plan "$@"
# After review, use the exact confirm digest printed by plan
python3 scripts/addons/release.py stage "$@" --key "$CATALOG_KEY" --bin "$IRORI_BIN" \
    --confirm "$CONFIRM" --output "$NEXT"
python3 scripts/addons/release.py verify --site "$NEXT" --bootstrap "$PUBLIC_KEYS/bootstrap.json" \
    --head "$NEXT_DIGEST" --bin "$IRORI_BIN"
```

Use the head from the signed stage result as NEXT_DIGEST. The stage command performs passive strict validation on new official ZIPs. Verify with the binary checks every ZIP without executing its scripts. The next snapshot retains older releases and notices and advances the sequence even for a renewal. The prepared site includes only v1/root.json, v1/catalog.json and v1/packages/. The release signer cannot rotate trust. Use a separately reviewed root rotation with at least 540 days of overlap and keep old package keys active for all retained offers. Schedule renewal well before the earliest key or index expiry. The index lasts at most 90 days.

Before enabling public access, repeat verify with `--production --bin "$IRORI_BIN" --head "$NEXT_DIGEST"` on an isolated release-validation host. Use the exact compact public bootstrap from init-root. This stricter check matches the embedded fingerprint, index digest, parser, sequence and origin. It rejects a rehearsal build and requires the helper to report os_wrapper for that host. It cannot certify isolation on another device. A failure requires investigation before rollout. The passive command `irori ext catalog-check --index path/to/catalog.json` uses the embedded root alone and writes no grant or trust watermark.

Follow [the community workflow](COMMUNITY.md) for enrolled authors. The unsigned Studio receipt alone cannot publish an extension. Never publish a staging bucket, a PR artifact, the review packet or its preview. The public worker serves the separate released bucket only.

## Advisory, withdrawal and recovery

Pass the same `--notices "$NOTICE_FILE"` to plan and stage for a subsequent release. Use an explicit JSON list, for example the following test values.

```json
[{"id":"irori.backlog","versions":["1.0.0"],"severity":"critical","reason":"Test withdrawal"}]
```

An advisory leaves the release offered with a warning. A critical notice removes the affected offers and preserves the block on future renewals. The replacement must have a higher reviewed version. Do not reuse a ZIP name for different bytes or downgrade the sequence. Keep old immutable objects for clients with a previous snapshot. A client offline since before the withdrawal cannot know it yet.

## Serve and check

Use a dedicated static HTTPS origin at addons.irori.app, or bind PUBLIC_CATALOG on [the edge service](../../services/addons-edge/README.md) to the private released bucket. A separate staging bucket is mandatory. Disable writes by visitors. Use the v1/ path prefix in the new tree. Upload immutable packages first, verify byte counts and SHA-256 on readback, then publish the authorized root and switch the signed catalog last. Avoid redirects and body transformations. Keep metadata caching short. The client verifies the signature, compatibility, size, archive and grants independently of the hosting layer.

Read back the exact public objects listed by the new snapshot into a fresh site directory. Run the verify command again with the protected bootstrap, expected head and trusted binary. Record the sequence, digest, time and expiration only after success. For a failed switch, restore service with a newly signed higher sequence that includes any outstanding critical notices. Do not deploy the kit or run unpublished third-party code on a signing host.
