# Contributing to Irori

Bug reports, translations, documentation fixes, and code contributions are welcome. Everyone participating in the project follows the [Code of Conduct](CODE_OF_CONDUCT.md). Report security vulnerabilities privately through [SECURITY.md](SECURITY.md), never in public issues.

## Canonical Engineering Rulebook

[AGENTS.md](AGENTS.md) is the single source of truth for both human contributors and AI coding tools. Read and follow `AGENTS.md` before writing code: it defines crate boundaries, runtime footprint rules, responsive UI constraints across Steam Deck (`1280x800` `16:10`), `16:9`, and `21:9`, 19-language localization parity, branch/PR naming, and every pre-PR verification command. Structural crate maps and Mermaid diagrams live in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Scope and Non-Goals

Irori is a lightweight native Rust and GPUI desktop and Big Picture game launcher for Linux, macOS, and Windows built around 1-click play, automatic safe defaults, progressive disclosure for advanced settings, and explicit user confirmation for destructive actions, heavy downloads, and community scripts.

Out of scope for Irori:

- Parallel UI toolkits or rewrites (Electron, Qt, Kirigami, or embedded web engines inside the main window).
- Unofficial downloaders, DRM bypasses, or piracy sources.
- General-purpose third-party plugin runtimes.
- Telemetry, analytics SDKs, or automatic crash uploaders.

Discuss major new features in [GitHub Discussions](https://github.com/irori-app/irori/discussions) before opening a pull request.

## Maintainers and Review Policy

All changes land on `main` via squash-merged pull requests that pass CI, `pr_rules.py`, and review by an active maintainer other than the author. Contributors remain accountable for every line in their diff (including AI-assisted patches), must verify behavior on real hardware or disclose unverified platforms in the PR body, and must update all 19 `<lang>.json` locale files when adding, editing, or removing UI strings.

| Maintainer | Role | Focus areas |
| --- | --- | --- |
| `@countradooku` | Project creator and maintainer | Core architecture, store protocols, runtime management, releases, packaging |
| `@EdwardTheBanker` | Maintainer | UI and UX, account and sign-in flows, governance, documentation, issue triage |

## License

Irori is licensed under the [GNU General Public License v3.0 or later](LICENSE) (`GPL-3.0-or-later`). By contributing, you agree that your contribution is licensed under `GPL-3.0-or-later`.
