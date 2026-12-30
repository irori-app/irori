# Fuzzing Untrusted Parsers (`cargo-fuzz`)

This isolated Cargo workspace (excluded from the root workspace in `Cargo.toml`) holds `libFuzzer` targets for Irori's parsers that consume untrusted external input.

## Targets

| Target | Entrypoint under test | Security / stability invariant |
| --- | --- | --- |
| `pe_parse` | `irori_troubleshoot::pe::parse` | Malformed Windows PE/COFF headers never panic or allocate unboundedly |
| `torrent_meta` | `irori_web_downloads::torrent_meta::{parse_torrent, classify_source}` | Arbitrary bencoded `.torrent` payloads and magnet URIs never panic or escape path guards |
| `scripts_parse` | `irori_scripts::Script::parse` | Arbitrary YAML/JSON community install scripts never panic |
| `rich_text_html` | `irori_rich_text::{prepare_markdown, prepare_html_news}` | Arbitrary store HTML/BBCode/Markdown announcements never panic |
| `archive_guard` | `irori_core_io::archive_guard::relative_entry_path` | Arbitrary archive entry paths never panic and never return absolute or `..` segments |
| `playnite_litedb` | `irori_extras::playnite::litedb::LiteDb::from_bytes` | Corrupted or cyclic LiteDB 4 files never panic or loop infinitely |
| `helper_ipc` | `irori_helper_ipc::{ndjson::parse_ndjson_frame, content_length_rpc::parse_content_length_frame}` | Malformed or oversized NDJSON and Content-Length JSON-RPC 2.0 frames never panic or allocate unboundedly |
| `pack_svg_guard` | `irori_packs::svg_guard::{validate_svg_bytes, validate_raster_icon_bytes}` | Untrusted SVG and raster icon payloads never panic, hang on `<use>` expansion bombs, or bypass static tag and size caps |
| `pack_archive` | `irori_packs::{archive::inspect_pack_archive_bytes, manifest::PackManifest::parse_bytes}` | Untrusted `.irori-pack.zip` archives and `manifest.json` payloads never panic or bypass path, duplicate, and ratio checks |
| `pack_wav_font` | `irori_packs::{wav_guard::validate_wav_bytes, font_guard::validate_font_bytes}` | Malformed WAV audio headers and TrueType/OpenType font tables never panic or bypass PCM, duration, and reserved-name checks |
| `addons_envelope` | `irori_packs::{catalog::{parse_root_envelope_bytes, parse_catalog_envelope_bytes, evaluate_revocations}, crypto::verify_ed25519}` | Untrusted `root.json` and `catalog.json` envelopes, Ed25519 keys/signatures, and revocation rules never panic or bypass domain separation |
| `steam_controller_report` | `irori_steam_controller::{decode_input_report, decode_ble_report}` | Arbitrary wired, wireless dongle, and BLE Valve Steam Controller HID packets never panic or slice out of bounds |

## Running locally

Requires a nightly Rust toolchain and `cargo-fuzz`:

```bash
cargo install cargo-fuzz
cargo +nightly fuzz list
cargo +nightly fuzz run pe_parse -- -max_total_time=60
```

Run from the repository root (`cargo-fuzz` automatically locates `fuzz/Cargo.toml`).
