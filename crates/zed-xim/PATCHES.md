# zed-xim, patched

reviewed: 2026-12-27

Copied from crates.io's `zed-xim` 0.4.0-zed (MIT, `LICENSE`; its `Cargo.lock`,
`examples/`, `benches/`, and their unused dev-dependencies left out so
`cargo test --locked -p zed-xim --lib` runs offline against the workspace
lockfile) and wired through `[patch.crates-io]` in the root `Cargo.toml`. It
stays out of the workspace, so Irori's fmt and clippy settings do not apply to
it.

When `zed-xim` moves to a new version, copy that version's crate here and
reapply the patches below, or drop this folder once upstream has the fix.

## Patches

### Replace `.expect(...)` panics on `COMPOUND_TEXT` decoding with warning and lossy fallback (`src/client.rs`)

Upstream `handle_request` called `xim_ctext::compound_text_to_utf8(...).expect(...)`
in `Request::ResetIcReply`, `Request::Commit` (`CommitData::Chars`), and
`Request::PreeditDraw`. Under release `panic = "abort"`, any `COMPOUND_TEXT`
decoding failure terminated the entire application.

Now:

- All three sites go through `decode_compound_text`, which calls
  `xim_ctext::compound_text_to_utf8` and, on error, logs `log::warn!` and falls
  back to `xim_ctext::compound_text_to_utf8_lossy` without panicking or
  disconnecting the XIM client.
- `Request::ResetIcReply` propagates the `Result` returned by
  `handler.handle_reset_ic` consistently with `handle_commit` and
  `handle_preedit_draw`.
- Unit tests cover `PreeditDraw`, `Commit` (`CommitData::Chars`, including
  synchronous `SyncReply`), and `ResetIcReply` for Latin-1 dead keys, mixed
  payloads, and malformed `COMPOUND_TEXT` sequences.

### Generate hash keys at startup instead of at compile time (`Cargo.toml`)

Upstream enables ahash's `compile-time-rng`, which embeds new random bytes in
every build, so building the same source twice gives different binaries.

`ahash` now uses `runtime-rng`. `packaging/test_reproducible_builds.py` checks
both manifests.
