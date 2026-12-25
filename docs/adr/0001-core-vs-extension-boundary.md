# ADR-0001: Core vs extension, crate, and vendored fork boundaries

Status: Accepted
Date: 2026-12-23

## Context

Irori's workspace has grown to 82 active crates plus 7 vendored crates excluded from `[workspace]` in `Cargo.toml`. Without explicit admission and exit criteria, new storefront integrations, helper crates, and third-party forks accumulate compile-time weight, supply-chain audit surface, and cross-layer coupling faster than maintainers can retire them.

## Decision

### 1. Core vs `irori-ext-host` extension vs opt-in feature flag

Place a store protocol or external integration in core (`crates/store-*` and `crates/irori/Cargo.toml` default features) only when all of the following hold:

- It requires native Rust download, archive, DRM, OS-integration, or binary protocol handling that cannot run safely inside the QuickJS worker (`crates/ext-host`).
- It has offline unit tests in its protocol crate (`crates/<protocol>`) that do not touch live networks, `$HOME`, or OS keyrings.
- It is gated behind a dedicated Cargo feature in `crates/irori/Cargo.toml` so minimal builds (`--no-default-features`) continue to compile without it.

Build an integration as an out-of-process `irori-ext-host` extension (see `docs/EXTENSIONS.md`) when it only needs HTTP metadata, catalog browsing, theme or layout packs, or third-party service glue that can live behind the `crates/helper-ipc` JSON protocol.

Keep niche or high-dependency integrations behind an opt-in Cargo feature (excluded from `default` in `crates/irori/Cargo.toml`) until adoption justifies paying their compile-time and binary-size cost on every release build.

### 2. Adding a new active workspace crate

Create a new crate beyond the existing 82 active crates only when it satisfies at least one measurable boundary:

- Compile-time decoupling: isolates a heavy dependency tree (such as GPUI, SQLite, or archive codecs) so downstream crates or fuzz targets under `fuzz/Cargo.toml` stop rebuilding it.
- Safety or FFI containment: isolates `unsafe` OS calls or untrusted parser code behind a dedicated crate root with `#![forbid(unsafe_code)]` or an audited FFI boundary (tracked in `.github/scripts/check_architecture.py` and `SECURITY.md`).
- Optional feature gating: allows `crates/irori/Cargo.toml` to compile out the subsystem via a Cargo feature without conditional compilation scatter across unrelated crates.

Do not split a crate purely for directory aesthetics when submodules inside an existing crate satisfy the 800-line file ceiling and 25,000-line crate ceiling.

### 3. Entry and exit criteria for vendored forks in `[workspace].exclude`

Vendor a third-party crate under `crates/` and `[workspace].exclude` only when an upstream release lacks a required correctness, security, or footprint fix and no non-invasive wrapper can work around it.

Every vendored crate must carry a `PATCHES.md` or `README.md` with:

- Exact upstream repository or crates.io version and commit SHA.
- License identifier matching `THIRD-PARTY-NOTICES.md`.
- Minimal patch list explaining why upstream cannot be used as-is.
- A `reviewed: YYYY-MM-DD` metadata line checked by `.github/scripts/check_vendored_and_advisories.py`.

Drop a vendored fork and return to the crates.io dependency as soon as an upstream release includes the required fixes (or Irori removes the code path that needed the patch) during any 90-day review cycle.

## Consequences

- New crates must be assigned to a DAG layer in `.github/scripts/check_architecture.py`, documented in `docs/ARCHITECTURE.md`, and matched by a non-fallback rule in `.github/CODEOWNERS`.
- Optional features in `crates/irori/Cargo.toml` are validated by `.github/scripts/check_feature_matrix.py` in CI so feature gates cannot silently rot.
- Vendored crates and `deny.toml` advisory ignores surface a CI warning after 90 days without an updated `reviewed: YYYY-MM-DD` date.
