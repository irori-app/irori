# Publish a reviewed Studio extension

Use Python 3.11+, the maintainer's existing Python `cryptography` package and a trusted Irori binary. These tools work offline. They never upload files, execute the submitted JavaScript or change the active origin. The final output is a new, verified site directory, ready for the separate deployment step.

The publisher accepts stable extension versions with a lowercase reverse-DNS ID, an explicit compatibility range and API 1. The project contains `extension.json`, `index.js` and optionally the generated `irori.d.ts` and `extension-v1.schema.json`. The original archive is preserved byte for byte. The review ZIP, screenshot and review discussion stay private.

## Enroll the project once

An operator independently verifies the public author, project ID, source repository and key ownership before accepting a contribution. Keep the policy in a protected location outside the submission queue, website and source checkout. Enroll the reviewer separately. Use a different person and signing key for each role. The public key fields contain standard base64 of the 32 raw Ed25519 public bytes.

```json
{
  "owners": {
    "community.first": {
      "author": "Ana",
      "repository": "ana/first",
      "public_key": "<author public key>"
    }
  },
  "reviewers": {
    "Bia": "<reviewer public key>"
  }
}
```

Each signer provisions their own Ed25519 private key on a protected POSIX host as an unencrypted PKCS#8 PEM file owned by that account with mode 0600. Keep the key outside the project and public directories. To obtain the public field on that host, run the following from the Irori checkout. Only share the printed public value.

```sh
PYTHONPATH=scripts python3 - "$MY_KEY" <<'PY'
from pathlib import Path
import sys
from addons import publisher as pub
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
print(pub.encode(pub.load_key(Path(sys.argv[1])).public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)))
PY
```

Use a separately managed trust bootstrap and the verified site from [release.py](release.py). Record the sequence and `head` of the deployed site in the protected release log. The head is SHA-256 of the compact, sorted-key UTF-8 catalog payload. Take `HEAD_DIGEST` from that log each time. A valid older signature by itself cannot establish freshness. Keep the enrollment for withdrawn IDs. Key transfers and reassignment require separate operator review.

## Author

Use **Review ZIP** in the [Studio](../../examples/extensions/STUDIO.md) or `irori ext submit`. The CLI displays a confirmation digest for its metadata. After writing the packet, inspect it again and use the **whole packet** digest printed by [review.py](review.py) as `PACKET_DIGEST`. Confirm that your exact project files are at the specified 40-hex revision and repository path.

```sh
python3 scripts/addons/review.py first.review.zip
python3 scripts/addons/community.py claim first.review.zip \
  --confirm "$PACKET_DIGEST" --key "$AUTHOR_KEY" --repository ana/first \
  --revision "$REVISION" --path app --output claim.json
```

Send only the packet, signed claim and source reference to the reviewer through the agreed intake channel. A staging upload grants no publication rights.

## Reviewer

Set `SITE` to a local copy of the deployed directory containing `v1`. Set `BOOTSTRAP`, `POLICY` and `IRORI_BIN` to independently trusted files. Work in an isolated directory and treat every submission as untrusted.

```sh
python3 scripts/addons/community.py triage first.review.zip \
  --site "$SITE" --head "$HEAD_DIGEST" --bootstrap "$BOOTSTRAP" \
  --policy "$POLICY" --bin "$IRORI_BIN" --claim claim.json
```

Triage authenticates the submitter and site, rejects version reuse or a blocked release, and rechecks the public fields and preview through the launcher's passive submission validator. Compare previous and requested permissions. Inspect the code at the signed revision, access needs, dependencies, license, notes and screenshot. Check the preview for private information. Never run a candidate on the signing host.

Use the printed packet digest as `PACKET_DIGEST`. Set `CLEAN_PROJECT` to the exact source folder from that independently checked revision. To request changes, choose `--decision changes-requested`, omit the source and binary, return the feedback, then stop. After approval, give the author the unsigned feedback and keep the signed endorsement with the review evidence.

```sh
python3 scripts/addons/review.py first.review.zip --confirm "$PACKET_DIGEST" \
  --reviewer Bia --reason "$REASON" --decision approved --source "$CLEAN_PROJECT" \
  --bin "$IRORI_BIN" --output decision.json
python3 scripts/addons/community.py endorse first.review.zip \
  --site "$SITE" --head "$HEAD_DIGEST" --bootstrap "$BOOTSTRAP" \
  --policy "$POLICY" --bin "$IRORI_BIN" --claim claim.json \
  --receipt decision.json --source "$CLEAN_PROJECT" --confirm "$PACKET_DIGEST" \
  --key "$REVIEWER_KEY" --output endorsement.json
```

The endorsement includes the author's signed claim. It binds the packet, approval, source, bootstrap and current catalog for 14 days. A catalog change requires a fresh comparison and endorsement.

## Catalog operator

Use a serialized release queue. Verify the review record and your protected release log. Supply the current catalog key ID and its corresponding private key. Keep the root key offline.

```sh
python3 scripts/addons/community.py promote first.review.zip \
  --site "$SITE" --head "$HEAD_DIGEST" --bootstrap "$BOOTSTRAP" \
  --policy "$POLICY" --bin "$IRORI_BIN" --endorsement endorsement.json \
  --key-id catalog-1 --key "$CATALOG_KEY" --output next-site
```

Promotion rechecks both signatures and identities, the application metadata, all prior offers, compatibility and critical withdrawals. It adds one signed release, preserves the old offers and revocations, advances the sequence by one and verifies the complete staged site before exposing it. Existing output paths are refused. A project at the client's 128-version limit needs a separate retention review. The existing site stays untouched if a check fails.

Deploy only the verified site with the normal release procedure. Confirm the deployed sequence still matches the base before switching, then record the new head and sequence. Keep the enrollment, packet, pinned sources and signed endorsement in the protected audit log. The public catalog carries a reference to that evidence. Clients trust the catalog and package signatures.

## Reproduce offline

```sh
IRORI_COMMUNITY_BIN="$IRORI_BIN" python3 -m unittest discover -s scripts -p test_community.py -v
```

With a binary, tests generate real archives and review packets through the launcher using isolated temporary homes. Without a binary, synthetic packets exercise the signing and publication checks. All test keys are disposable.
