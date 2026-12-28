# xim-ctext, patched

reviewed: 2026-12-27

Copied from crates.io's `xim-ctext` 0.3.0 (MIT, `LICENSE` from upstream
`Riey/xim-rs`; its `Cargo.lock` left out) and wired through `[patch.crates-io]`
in the root `Cargo.toml`. It stays out of the workspace, so Irori's fmt and
clippy settings do not apply to it.

When `xim-ctext` moves to a new version, copy that version's crate here and
reapply the patches below, or drop this folder once upstream has the fix.

## Patches

### Spec-compliant X11 `COMPOUND_TEXT` decoding and panic-free bounds checks (`src/lib.rs`)

Upstream `compound_text_to_utf8` decoded unescaped strings with strict
`String::from_utf8`, only checked `0x1B` at byte 0, panicked via underflow on
`left.split_at(left.len() - 3)` when an `ESC % G` segment had fewer than 3
bytes or lacked `ESC % @`, ignored the `read` byte count in `encoding_rs`
decoding loops, and lacked standard GL/GR escape designations. On Linux X11,
dead keys (such as `'` sending `[0xB4]` / `180` = `´` in `XIM_PREEDIT_DRAW`)
and Latin-1 commits crashed Irori.

Now:

- Default unescaped state decodes GL (`0x20..=0x7F`) as ASCII and GR
  (`0xA0..=0xFF`) as ISO-8859-1 (Latin-1), so bytes like `[0xB4]`, `[0xE9]`,
  and `[0xE7]` decode to `"´"`, `"é"`, and `"ç"`.
- Multiple mixed segments and mid-string escapes are decoded in a single
  forward pass: `ESC % G ... ESC % @` (UTF-8, using safe subslice search
  without `len - 3` underflow and safely handling EOF without `ESC % @`),
  `ESC ( B` (ASCII GL), `ESC ( J` (JIS X0201 Roman GL), `ESC ) I` (JIS X0201
  Katakana GR), `ESC - A` (ISO-8859-1 GR), `ESC - B..f` (other ISO-8859 sets
  supported by `encoding_rs`), `ESC $ ( B` / `ESC $ B` (ISO-2022-JP), and
  `ESC % /` extended segments.
- `decode_with_decoder` advances the input slice by `read` bytes on each
  iteration so `encoding_rs::CoderResult::OutputFull` never loops or duplicates
  input.
- Truncated, malformed, or unknown escape sequences return `DecodeError`
  without panicking, and `compound_text_to_utf8_lossy` provides an infallible
  lossy fallback for callers such as `zed-xim`.
