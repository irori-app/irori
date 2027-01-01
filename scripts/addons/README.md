# Extension catalog

For a production candidate, use the [origin runbook](RELEASE.md) and the [community review process](COMMUNITY.md). These workflows use separate keys and do not deploy anything.

## Local catalog rehearsal

These optional maintainer tools use Python 3.11+ and the Python `cryptography` package with Ed25519 support. Neither ships in Irori. The tools read local files and never upload anything. Use a fresh directory outside the source tree.

```sh
python3 scripts/addons/pilot.py --output ../pilot
python3 scripts/addons/audit.py ../pilot
python3 -m unittest discover -s scripts -p test_publisher.py
```

The generator checks the example sources against the source index and the independent ZIP digests in [reviews.json](reviews.json). The fictitious author of `example.shelf` uses the same review path as the twenty official examples. Each ZIP contains the exact two reviewed files, stored in a fixed order with a fixed timestamp and permissions. The derived Backlog builds change the title and manifest as specified in `backlog_variant`. The immutable ZIP digest also covers these changes. Each run generates new in-memory signing keys. Identical source inputs yield identical ZIPs across runs, while the trust roots and signatures intentionally differ.

For a dedicated test build only, compile the launcher and helper with the generated **public** bootstrap. Keep this directory with this build. A different run will require a new test build.

```sh
export IRORI_ADDONS_ROOT_JSON="$(cat ../pilot/bootstrap.json)"
export IRORI_ADDONS_REHEARSAL=1
cargo build --locked --profile quick -p irori -p irori-ext-host
python3 scripts/addons/audit.py ../pilot --bin "${CARGO_TARGET_DIR:-target}/quick/irori"
```

The optional `--bin` runs the 25 reviewed ZIPs through `ext check --hub` and `ext test` using temporary homes and synthetic inputs. The verifier compares each package against pinned local source bytes before running it. Never run unknown scripts to evaluate a contribution.

## Walk through the updates

In a disposable profile, choose one directory per launch through `IRORI_REHEARSAL_DIR`, initially an absolute path to `../pilot/01-initial`. Refresh Addons after switching. Reuse the profile for this sequence. Start over with a new test profile to repeat an earlier step. Keep real accounts and production credentials out of the rehearsal.

| Directory | What to verify |
| --- | --- |
| 01-initial | Find and preview Backlog 1.0.0. Install it, then disable it. |
| 02-update | The 1.x client chooses 1.0.1 even with 2.0.0 listed first. |
| 03-reordered | Reversing the offers gives the same result. Install 1.0.1. |
| 04-permission | Decline the extra local storage requested by 1.0.2. Keep 1.0.1. |
| 05-advisory | 1.0.2 is withdrawn. The advisory warns about 1.0.1. |
| 06-revoked | A critical revocation blocks 1.0.1, including after a restart. |
| 07-recovery | Only 1.0.3 is offered for recovery. Keep prior data. |
| 08-full | Test all twenty official extensions and the sample contribution. |
| 09-rotation | The previous root authorizes the additional catalog key. The new index still verifies the original ZIPs. |

Each snapshot contains a complete `v1` directory. ZIPs are written and checked before the signed catalog is atomically replaced. The catalog expires 90 days after generation. The rotation keeps both keys for 730 days. The pilot is deliberately isolated from operations on any production repository.

## Hand a Studio project to a reviewer

1. Create a collection, badge, or panel in the visual editor. Save to a new community project folder. Check the exact ZIP with synthetic examples. In **Review ZIP**, enter public credits, license, compatibility, changes, and permission justification. Attach a clean preview, confirm the contents and export the review packet.
2. Pass the packet and a clean source folder to a separate reviewer. An optional source PR should identify the version, license, checksum, public contact, permissions and checks performed. Leave out private files. Review both files and the preview before taking a decision. The local tool only supports small Studio projects with the manifest, entry script and optional generated type and schema files.
3. Inspect the packet without executing JavaScript. The digest covers the entire packet, including the preview. Recheck the complete packet if the digest changes.

```sh
python3 scripts/addons/review.py extension.review.zip
python3 scripts/addons/review.py extension.review.zip --confirm "$PACKET_SHA256" \
  --reviewer "$REVIEWER" --decision approved --reason "$REASON" \
  --source "$CLEAN_PROJECT" --bin "$IRORI_BIN" --output decision.json
```

Use `--decision changes-requested` with a concrete reason to return feedback. This decision needs neither the binary nor the source arguments. Approval compares the files against the independently reviewed sources and runs the launcher's passive strict check. The unsigned receipt never grants trust or publishes a release. A maintainer must still verify authorship, licensing and review evidence before adding a version. A routine withdrawal removes an offer from the subsequent index. A critical issue also needs a signed revocation retained in subsequent snapshots, plus a separately reviewed newer replacement.

## Reproduce the installation test

Use the same terminal as the build above. Run the lifecycle alone because it initializes a fresh process-wide test profile. The rehearsal client expects absolute paths. Keep the helper next to the matching launcher. Use the workspace test layout for the debug helper.

```sh
export IRORI_PILOT_DIR="$(cd ../pilot && pwd -P)"
export IRORI_REHEARSAL_DIR="$IRORI_PILOT_DIR/02-update"
export IRORI_REHEARSAL_PILOT="$IRORI_PILOT_DIR"
cargo build --locked -p irori-ext-host
cp "${CARGO_TARGET_DIR:-target}/debug/irori-ext-host" "${CARGO_TARGET_DIR:-target}/debug/deps/irori-ext-host"
cargo test --locked -p irori-packs publisher_rehearsal -- --ignored --nocapture
cargo test --locked -p irori-extensions-ui --lib signed_backlog_lifecycle -- --ignored --nocapture
cargo test --locked -p irori-extensions-ui --lib studio_runs_every_pick -- --ignored --nocapture
```

For a local Linux kit, copy the two optimized executables and [launch-rehearsal.sh](launch-rehearsal.sh) to the same directory. Name the script `Testar-Irori.sh`. Copy the generated repository to `catalogo/`, add an empty `catalogo/offline/` directory and generate `SHA256SUMS` for the static files. The script starts with the full gallery by default. Arguments 1 through 9 share a different, disposable profile. Quit the app before changing stage. The client cannot accept an older sequence in the same profile. The wrapper starts Irori in offline mode. Simulated catalog reads use only the selected directory. The optional `verificar` argument checks the files and runs the twenty official ZIPs with synthetic inputs.

In an isolated rehearsal build, `irori ext catalog-check` checks the selected snapshot, root rotation, compatible offers and archive bytes. This command never executes the scripts, writes a grant or installs a package. It updates the trust watermark in the specified test profile. The wrapper's `verificar` mode runs this diagnostic in sequence on a fresh profile and then tests the twenty official ZIPs with the helper. It deletes only that temporary verification profile on exit.

For the migration test, use the public test root and helper as above. Optionally set `IRORI_R48_OFFICIAL` to the absolute path to `examples/extensions/official` from the R48 checkout. The original five local projects must remain local until explicit consent.

```sh
cargo test --locked -p irori-extensions-ui --lib local_gallery_migration_requires_review -- --ignored --nocapture
```

To exercise the deep link resolver before and after loading the authenticated cache, set `IRORI_REHEARSAL_DIR` to the absolute path of `02-update` and run the following test in its own process.

```sh
cargo test --locked -p irori-extensions-ui --lib deep_link_uses_authenticated_release_without_installing -- --ignored --nocapture
```


To offer a separate fictional library in a local Linux kit, run `python3 scripts/addons/demo.py "$KIT/demo"` before generating SHA256SUMS. Use `./Testar-Irori.sh demo` to initialize the profile once. It has no runnable games, accounts or grants. The other modes remain independent.
