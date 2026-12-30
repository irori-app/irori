"""Tests for check_agent_docs.py: python3 -m unittest discover -s .github/scripts -p "test_*.py"."""

from __future__ import annotations

import contextlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from check_agent_docs import (  # noqa: E402
    AGENTS_MAX_BYTES,
    AGENTS_MAX_LINES,
    DOCS_MAX_BYTES,
    LARGE_RS_BASELINE_REL,
    LARGE_RS_CEILING,
    POINTER_MAX_BYTES,
    POINTER_MAX_LINES,
    check_repo,
    main,
    scan_line_spans_and_links,
)

REPO_ROOT = SCRIPT_DIR.parents[1]


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8", newline="\n")


def _build_minimal_valid_repo(root: Path) -> None:
    """Create a minimal synthetic workspace passing every check in check_repo."""
    _write(
        root / "Cargo.toml",
        '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = ["crates/vendored"]\n',
    )
    _write(
        root / "crates/alpha/Cargo.toml",
        '[package]\nname = "irori-alpha"\nversion = "0.1.0"\nedition = "2024"\n',
    )
    _write(root / "crates/alpha/src/lib.rs", "//! Alpha crate.\n")
    _write(root / "crates/alpha/src/settings.rs", "//! Settings facade.\n")
    _write(root / "crates/alpha/src/window.rs", "pub fn helper() {}\n")
    _write(root / "crates/alpha/src/view/editor/mod.rs", "//! Editor module.\n")
    _write(root / "crates/alpha/locales/en.json", '{"alpha.ok": "OK"}\n')

    _write(
        root / "crates/vendored/Cargo.toml",
        '[package]\nname = "vendored-patch"\nversion = "0.1.0"\nedition = "2024"\n',
    )
    _write(root / "crates/vendored/src/lib.rs", "//! Excluded patch crate.\n")

    _write(
        root / ".github/scripts/check_agent_docs.py",
        "# placeholder script for path check\n",
    )
    _write(
        root / "CLAUDE.md",
        "@AGENTS.md\n\nRead and obey `AGENTS.md` before modifying code.\n",
    )
    _write(
        root / ".github/copilot-instructions.md",
        "Read and obey [AGENTS.md](../AGENTS.md) before modifying code.\nEvery engineering guardrail lives in `AGENTS.md`.\n",
    )
    _write(
        root / ".github/PULL_REQUEST_TEMPLATE.md",
        "## Plain-language summary\n\n## Technical details\n\nCheck `crates/alpha/locales/*.json`.\n",
    )
    _write(
        root / "CONTRIBUTING.md",
        "# Contributing\n\nFollow [AGENTS.md](AGENTS.md) and `crates/alpha/locales/*.json`.\n",
    )
    _write(
        root / "SECURITY.md",
        "# Security\n\nSee [`crates/alpha`](crates/alpha/src/lib.rs).\n",
    )
    _write(
        root / "THIRD-PARTY-NOTICES.md",
        "# Third-Party Notices\n\nVendored `crates/vendored`.\n",
    )
    agents_header = [
        "# AGENTS.md",
        "",
        "- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)",
        "- [SECURITY.md](SECURITY.md)",
        "",
        "Uses `irori-alpha/src/lib.rs`, `view/editor/mod.rs`, and `[ignored](not-a-link.md)`.",
        "Run `python3 .github/scripts/check_agent_docs.py --head docs/sample-branch`.",
    ]
    _write(root / "AGENTS.md", "\n".join(agents_header) + "\n")

    two_graphs = "\n\n".join(
        [
            '```mermaid\nflowchart TD\n    subgraph Layer["Core (workspace)"]\n        A["irori-alpha (crates/alpha)"]\n    end\n```',
            "```mermaid\nsequenceDiagram\n    participant UI as View\n    participant B as Backend\n    alt Ready\n        UI->>B: run\n    end\n```",
        ]
    )
    _write(
        root / "docs/ARCHITECTURE.md",
        "\n".join(
            [
                "# Architecture",
                "",
                "| Directory | Package | Role |",
                "| --- | --- | --- |",
                "| `crates/alpha` | `irori-alpha` | Alpha crate |",
                "",
                "### Excluded `[patch.crates-io]` Crates",
                "",
                "| Path | Package | Purpose |",
                "| --- | --- | --- |",
                "| `crates/vendored` | `vendored-patch` | Excluded patch crate |",
                "",
                "Core files: `crates/alpha/src/{lib,settings}.rs` and `crates/alpha/src/window.rs::helper`.",
                "Branch example: `docs/agents-md`. Feature example: `irori-alpha/test-server`.",
                "",
                two_graphs,
            ]
        )
        + "\n",
    )
    _write(
        root / "docs/EXTENSIONS.md",
        "# Extensions\n\nSee [Architecture](ARCHITECTURE.md) and `crates/alpha/src/lib.rs`.\n",
    )
    _write(
        root / "docs/FEATURE_MAP.md",
        "# Feature Map\n\nSee [Architecture](ARCHITECTURE.md) and `crates/alpha/src/lib.rs`.\n",
    )
    _write(
        root / "docs/RELEASING.md",
        "# Releasing\n\nSee [Architecture](ARCHITECTURE.md#architecture) and `crates/alpha/src/settings.rs`.\n",
    )
    _write(
        root / "docs/BENCHMARKS.md",
        "# Benchmarks\n\nSee [Benchmarks](#benchmarks).\n",
    )
    _write(
        root / "docs/UI_REVAMP.md",
        "# UI Revamp\n\nSee [Architecture](ARCHITECTURE.md) and `crates/alpha/src/lib.rs`.\n",
    )


class CheckAgentDocsTests(unittest.TestCase):
    def test_live_repository_passes(self) -> None:
        problems = check_repo(REPO_ROOT)
        self.assertEqual(problems, [], "\n".join(problems))

    def test_minimal_synthetic_repo_passes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            self.assertEqual(check_repo(root), [])

    def test_cli_main_exit_codes_and_github_annotations(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                rc = main(["--root", str(root)])
            self.assertEqual(rc, 0)
            self.assertIn("OK:", out.getvalue())

            (root / "docs/ARCHITECTURE.md").unlink()
            err_out = io.StringIO()
            with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}):
                with contextlib.redirect_stdout(err_out):
                    rc_fail = main(["--root", str(root)])
            self.assertEqual(rc_fail, 1)
            self.assertIn("::error::docs/ARCHITECTURE.md", err_out.getvalue())

    def test_enforces_agents_line_and_byte_budgets_and_thin_pointers(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            agents = root / "AGENTS.md"
            base = agents.read_text(encoding="utf-8")
            _write(agents, base + ("a" * (AGENTS_MAX_BYTES - len(base.encode("utf-8")))))
            self.assertEqual(check_repo(root), [])

            _write(agents, agents.read_text(encoding="utf-8") + "x")
            problems = check_repo(root)
            self.assertTrue(any("AGENTS.md:" in p and "budget" in p for p in problems), problems)

            _write(agents, base + ("\nline" * AGENTS_MAX_LINES))
            problems = check_repo(root)
            self.assertTrue(any("AGENTS.md:" in p and "line" in p for p in problems), problems)

            _write(agents, base)
            copilot = root / ".github/copilot-instructions.md"
            _write(copilot, "Read AGENTS.md\n" + ("c" * POINTER_MAX_BYTES))
            problems = check_repo(root)
            self.assertTrue(
                any("copilot-instructions.md" in p and "thin-pointer budget" in p for p in problems),
                problems,
            )

            _write(copilot, "\n".join(["Read AGENTS.md"] * (POINTER_MAX_LINES + 1)) + "\n")
            problems = check_repo(root)
            self.assertTrue(
                any("copilot-instructions.md" in p and "thin-pointer contract" in p for p in problems),
                problems,
            )

            _write(copilot, "Read AGENTS.md\n")
            problems = check_repo(root)
            self.assertTrue(
                any("copilot-instructions.md" in p and "thin-pointer contract" in p for p in problems),
                problems,
            )

            _write(copilot, "No canonical reference here.\nStill no reference.\n")
            problems = check_repo(root)
            self.assertTrue(
                any("copilot-instructions.md" in p and "must reference `AGENTS.md`" in p for p in problems),
                problems,
            )

            _build_minimal_valid_repo(root)
            _write(root / "CLAUDE.md", "Read AGENTS.md\nObey AGENTS.md.\n")
            problems = check_repo(root)
            self.assertTrue(
                any("CLAUDE.md: must include `@AGENTS.md` directive" in p for p in problems),
                problems,
            )

    def test_rejects_symlinks_on_thin_pointers(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            claude = root / "CLAUDE.md"
            claude.unlink()
            claude.symlink_to("AGENTS.md")
            problems = check_repo(root)
            self.assertTrue(
                any("CLAUDE.md: must be a regular file, never a symlink" in p for p in problems),
                problems,
            )

    def test_validates_structured_agent_skills(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            # Unindexed skill without frontmatter must fail.
            skill = root / ".agents/skills/sample-skill/SKILL.md"
            _write(skill, "# Sample\n")
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("missing YAML frontmatter", joined)
            self.assertIn("skill must be indexed from AGENTS.md", joined)

            # Valid frontmatter + indexed in AGENTS.md passes.
            _write(
                skill,
                "---\nname: sample-skill\ndescription: Sample skill.\n---\n\n# Sample\n\nUses `crates/alpha/src/lib.rs`.\n",
            )
            agents = root / "AGENTS.md"
            agents.write_text(
                agents.read_text(encoding="utf-8")
                + "- [sample](.agents/skills/sample-skill/SKILL.md)\n",
                encoding="utf-8",
            )
            self.assertEqual(check_repo(root), [])

            # Stray markdown file under .agents/skills/ must fail.
            _write(root / ".agents/skills/sample-skill/notes.md", "# Stray\n")
            problems = check_repo(root)
            self.assertTrue(
                any("skill files must use '.agents/skills/<kebab-slug>/SKILL.md' layout" in p for p in problems),
                problems,
            )

    def test_enforces_feature_map_route_parity(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(
                root / "crates/ui/src/nav.rs",
                "pub enum Route {\n    /// Home\n    Library,\n    Game(u32),\n    Settings { id: u8 },\n}\n",
            )
            _write(
                root / "docs/FEATURE_MAP.md",
                "# Feature Map\n\n- `Route::Library`\n- `Route::Game`\n- `Route::Settings`\n",
            )
            self.assertEqual(check_repo(root), [])

            _write(
                root / "docs/FEATURE_MAP.md",
                "# Feature Map\n\n- `Route::Library`\n- `Route::Ghost`\n",
            )
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("missing Route::Game", joined)
            self.assertIn("missing Route::Settings", joined)
            self.assertIn("documents unknown Route::Ghost", joined)

    def test_detects_stale_path_in_inline_fenced_and_relative_rs(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            (root / "crates/alpha/src/settings.rs").unlink()
            _write(root / "crates/alpha/src/settings/mod.rs", "//! Moved to mod.rs.\n")
            _write(
                root / "docs/BENCHMARKS.md",
                "# Benchmarks\n\nStale bare subpath `view/editor.rs`.\n",
            )

            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("docs/ARCHITECTURE.md", joined)
            self.assertIn("docs/RELEASING.md", joined)
            self.assertIn("relative Rust module path `view/editor.rs`", joined)

    def test_facade_submodule_splits_and_removed_crates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            _write(root / "crates/alpha/src/settings.rs", "mod app;\npub use app::*;\n")
            _write(root / "crates/alpha/src/settings/app.rs", "pub struct AppSettings;\n")
            self.assertEqual(check_repo(root), [])

            _write(
                root / "docs/BENCHMARKS.md",
                "# Benchmarks\n\nLegacy reference to `crates/webview`.\n",
            )
            problems = check_repo(root)
            self.assertEqual(len(problems), 1, problems)
            self.assertIn("crates/webview", problems[0])

    def test_bidirectional_workspace_crate_table_and_graph1_parity(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            arch = root / "docs/ARCHITECTURE.md"
            no_table = "\n".join(
                line for line in arch.read_text(encoding="utf-8").splitlines()
                if not line.startswith("| `crates/alpha`")
            ) + "\n"
            _write(arch, no_table)
            problems = check_repo(root)
            self.assertTrue(
                any("missing from the crate map table" in p for p in problems),
                problems,
            )

            _build_minimal_valid_repo(root)
            bad_active_table = arch.read_text(encoding="utf-8").replace(
                "| `crates/alpha` | `irori-alpha` | Alpha crate |",
                "| `crates/alpha` | `irori-alpha` | Alpha crate |\n| `crates/vendored` | `vendored-patch` | Misplaced excluded crate |",
            )
            _write(arch, bad_active_table)
            problems = check_repo(root)
            self.assertTrue(
                any("active crate table lists `crates/vendored`, which is excluded" in p for p in problems),
                problems,
            )

            _build_minimal_valid_repo(root)
            missing_excluded = "\n".join(
                line for line in arch.read_text(encoding="utf-8").splitlines()
                if not line.startswith("| `crates/vendored`")
            ) + "\n"
            _write(arch, missing_excluded)
            problems = check_repo(root)
            self.assertTrue(
                any("excluded crate `vendored-patch` (`crates/vendored`) is missing" in p for p in problems),
                problems,
            )

            _build_minimal_valid_repo(root)
            bad_graph = arch.read_text(encoding="utf-8").replace(
                'A["irori-alpha (crates/alpha)"]',
                'V["vendored-patch (crates/vendored)"]',
            )
            _write(arch, bad_graph)
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("`irori-alpha` (`crates/alpha`) is missing from Graph 1", joined)
            self.assertIn("`crates/vendored` in Graph 1 is not an active `[workspace]` crate", joined)

    def test_validates_fuzz_paths_prose_style_and_lowercase_pr_template_collision(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(root / "fuzz/fuzz_targets/pe_parse.rs", "//! Harness.\n")
            _write(
                root / "fuzz/README.md",
                "# Fuzz\n\nValid `fuzz/fuzz_targets/pe_parse.rs`.\n",
            )
            self.assertEqual(check_repo(root), [])

            _write(root / "fuzz/README.md", "# Fuzz\n\nTarget `fuzz/missing_manifest.toml`.\n")
            _write(root / ".github/pull_request_template.md", "## Plain-language summary\n")
            if "pull_request_template.md" not in os.listdir(root / ".github"):
                (root / ".github/PULL_REQUEST_TEMPLATE.md").unlink()
                _write(root / ".github/pull_request_template.md", "## Plain-language summary\n")
            _write(
                root / "CONTRIBUTING.md",
                "# Contributing\n\nFollow [AGENTS.md](AGENTS.md) \u2014 always.\n- **Rule:** no bold headers\n",
            )
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("fuzz/missing_manifest.toml", joined)
            self.assertIn(".github/pull_request_template.md: legacy lowercase PR template", joined)
            self.assertIn("em/en dashes", joined)
            self.assertIn("bold inline list headers", joined)

    def test_detects_new_workspace_crate_missing_from_architecture_table_and_graph(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            _write(
                root / "crates/beta/Cargo.toml",
                '[package]\nname = "irori-beta"\nversion = "0.1.0"\nedition = "2024"\n',
            )
            _write(root / "crates/beta/src/lib.rs", "//! Beta crate.\n")

            problems = check_repo(root)
            self.assertEqual(len(problems), 2, problems)
            self.assertTrue(any("missing from the crate map table" in p for p in problems), problems)
            self.assertTrue(any("missing from Graph 1" in p for p in problems), problems)

    def test_relative_links_anchors_package_aliases_and_commonmark_backticks(self) -> None:
        spans, links = scan_line_spans_and_links(
            "Check `` `crates/alpha/src/lib.rs` `` and `a `` b` plus [`irori-alpha/src/window.rs`](ARCHITECTURE.md#architecture)."
        )
        self.assertEqual(
            spans,
            ["`crates/alpha/src/lib.rs`", "a `` b", "irori-alpha/src/window.rs"],
        )
        self.assertEqual(links, ["ARCHITECTURE.md#architecture"])

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            _write(
                root / "docs/BENCHMARKS.md",
                "\n".join(
                    [
                        "# Benchmarks",
                        "",
                        "- Broken doc: [Missing](DOES_NOT_EXIST.md)",
                        "- Broken local anchor: [BadSelf](#no-such-heading)",
                        "- Broken remote anchor: [BadCross](ARCHITECTURE.md#no-such-section)",
                        "- Local URI: [Local](file:///tmp/notes.md)",
                        "- Escapes root: [Escape](../../outside.md)",
                        "- Broken alias: `irori-alpha/src/missing.rs`",
                        "- Broken template dir: `crates/ghost/locales/*.json`",
                        "- Broken docs file: `docs/missing-guide.md`",
                    ]
                )
                + "\n",
            )
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("broken relative link 'DOES_NOT_EXIST.md'", joined)
            self.assertIn("broken heading anchor '#no-such-heading'", joined)
            self.assertIn("broken heading anchor '#no-such-section'", joined)
            self.assertIn("file://", joined)
            self.assertIn("escapes repository root", joined)
            self.assertIn("crates/alpha/src/missing.rs", joined)
            self.assertIn("crates/ghost/locales", joined)
            self.assertIn("docs/missing-guide.md", joined)

    def test_mermaid_validation_catches_syntax_and_dompurify_errors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            _write(
                root / "docs/BENCHMARKS.md",
                "\n".join(
                    [
                        "# Benchmarks",
                        "",
                        "```mermaid",
                        "flowchart TD",
                        "    subgraph Unclosed",
                        "        Bad[Backend (Tokio)]",
                        "        Round(Worker (io))",
                        '        Html["crates/<crate>/src/<area>.rs"]',
                        '        Hash["tests.rs (#[cfg(test)] unit tests)"]',
                        "```",
                        "",
                        "```mermaid",
                        "pie title InvalidHeader",
                        '    "A" : 10',
                        "```",
                    ]
                )
                + "\n",
            )
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("unquoted parentheses inside Mermaid label `[Backend (Tokio)]`", joined)
            self.assertIn("unquoted parentheses inside Mermaid rounded node `(Worker (io))`", joined)
            self.assertIn("raw angle-bracket tag `<crate>`", joined)
            self.assertIn("unescaped `#` inside Mermaid label", joined)
            self.assertIn("unclosed subgraph", joined)
            self.assertIn("unsupported or invalid Mermaid diagram header", joined)

    def test_enforces_docs_byte_budget(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            huge = "# Benchmarks\n\n" + ("x" * (DOCS_MAX_BYTES + 10)) + "\n"
            _write(root / "docs/BENCHMARKS.md", huge)
            problems = check_repo(root)
            self.assertTrue(
                any("docs/BENCHMARKS.md:" in p and "doc budget" in p for p in problems),
                problems,
            )

    def test_large_rs_ratchet_blocks_new_and_growing_monoliths(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            legacy_path = "crates/alpha/src/legacy.rs"
            _write(root / legacy_path, "// line\n" * (LARGE_RS_CEILING + 50))
            _write(
                root / LARGE_RS_BASELINE_REL,
                f'{{\n  "{legacy_path}": {LARGE_RS_CEILING + 50}\n}}\n',
            )
            _write(root / "crates/vendored/src/big.rs", "// v\n" * (LARGE_RS_CEILING + 200))
            _write(root / "crates/alpha/src/ui_tests.rs", "// t\n" * (LARGE_RS_CEILING + 200))
            self.assertEqual(check_repo(root), [])

            _write(root / legacy_path, "// line\n" * (LARGE_RS_CEILING + 51))
            problems = check_repo(root)
            self.assertTrue(any("exceeds legacy ratchet baseline" in p for p in problems), problems)

            _write(root / legacy_path, "// line\n" * (LARGE_RS_CEILING + 50))
            _write(root / "crates/alpha/src/new_big.rs", "// n\n" * (LARGE_RS_CEILING + 1))
            problems = check_repo(root)
            self.assertTrue(any("new_big.rs" in p and "ceiling for new Rust modules" in p for p in problems), problems)

            (root / "crates/alpha/src/new_big.rs").unlink()
            _write(root / legacy_path, "// line\n" * LARGE_RS_CEILING)
            problems = check_repo(root)
            self.assertTrue(any("remove it from the baseline" in p for p in problems), problems)

    def test_rejects_recreated_bloat_and_unapproved_docs_files(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            _write(root / "DESIGN.md", "# Design\n")
            _write(root / "MAINTAINERS.md", "# Maintainers\n")
            _write(root / "tests/postman/simulations/runtime-releases.context.md", "# Context\n")
            _write(root / "docs/GRAPHS.md", "# Graphs\n")
            _write(root / "docs/design/engines.md", "# Engines\n")

            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("DESIGN.md: deleted bloat doc must not be recreated", joined)
            self.assertIn("MAINTAINERS.md: deleted bloat doc must not be recreated", joined)
            self.assertIn(
                "tests/postman/simulations/runtime-releases.context.md: deleted bloat doc must not be recreated",
                joined,
            )
            self.assertIn("docs/GRAPHS.md: unapproved Markdown file under docs/", joined)
            self.assertIn("docs/design/engines.md: unapproved Markdown file under docs/", joined)

    def test_graph1_edge_parity_catches_missing_phantom_and_dotted_compile_edges(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(
                root / "crates/beta/Cargo.toml",
                '[package]\nname = "irori-beta"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\nirori-alpha = { path = "../alpha" }\n',
            )
            _write(root / "crates/beta/src/lib.rs", "//! Beta crate.\n")
            _write(
                root / "crates/gamma/Cargo.toml",
                '[package]\nname = "irori-gamma"\nversion = "0.1.0"\nedition = "2024"\n',
            )
            _write(root / "crates/gamma/src/lib.rs", "//! Gamma crate.\n")

            def write_arch_with_edges(edge_block: str) -> None:
                graph1 = "\n".join(
                    [
                        "```mermaid",
                        "flowchart TD",
                        '    subgraph Layer["Core (workspace)"]',
                        '        A["irori-alpha (crates/alpha)"]',
                        '        B["irori-beta (crates/beta)"]',
                        '        G["irori-gamma (crates/gamma)"]',
                        "    end",
                        edge_block,
                        "```",
                    ]
                )
                graph2 = "```mermaid\nsequenceDiagram\n    participant UI as View\n    participant B as Backend\n    UI->>B: run\n```"
                _write(
                    root / "docs/ARCHITECTURE.md",
                    "\n".join(
                        [
                            "# Architecture",
                            "",
                            "| Directory | Package | Role |",
                            "| --- | --- | --- |",
                            "| `crates/alpha` | `irori-alpha` | Alpha crate |",
                            "| `crates/beta` | `irori-beta` | Beta crate |",
                            "| `crates/gamma` | `irori-gamma` | Gamma crate |",
                            "",
                            "### Excluded `[patch.crates-io]` Crates",
                            "",
                            "| Path | Package | Purpose |",
                            "| --- | --- | --- |",
                            "| `crates/vendored` | `vendored-patch` | Excluded patch crate |",
                            "",
                            "Core files: `crates/alpha/src/{lib,settings}.rs` and `crates/alpha/src/window.rs::helper`.",
                            "",
                            graph1,
                            "",
                            graph2,
                        ]
                    )
                    + "\n",
                )

            # 1. Missing compile-time edge irori-alpha -> irori-beta
            write_arch_with_edges("    B -.-> G")
            problems = check_repo(root)
            self.assertEqual(len(problems), 1, problems)
            self.assertIn("`irori-alpha -> irori-beta` is missing from Graph 1", problems[0])

            # 2. Dotted arrow used on compile-time Cargo.toml edge
            write_arch_with_edges("    A -.-> B")
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("dotted arrow `A -.-> B` in Graph 1 covers compile-time Cargo.toml dependency", joined)

            # 3. Phantom solid arrow with zero Cargo.toml dependency
            write_arch_with_edges("    A --> B\n    B --> G")
            problems = check_repo(root)
            self.assertEqual(len(problems), 1, problems)
            self.assertIn("solid arrow `B --> G` in Graph 1 matches zero compile-time Cargo.toml dependencies", problems[0])

            # 4. Exact solid compile-time arrow + runtime-only dotted arrow passes
            write_arch_with_edges('    A --> B\n    B -. "runtime trait object" .-> G')
            self.assertEqual(check_repo(root), [])

    def test_enforces_prose_hygiene_across_issue_templates_and_all_readmes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            (root / "packaging/flatpak").mkdir(parents=True)
            _write(
                root / "docs/RELEASING.md",
                "# Releasing\n\nGenerate `packaging/flatpak/cargo-sources.json` first.\n",
            )
            _write(
                root / ".github/ISSUE_TEMPLATE/bug_report.yml",
                "# Comment with \u2014 allowed\nname: Bug\ndescription: |\n  ```text\n  fenced \u2014 ok\n  ```\n",
            )
            self.assertEqual(check_repo(root), [])

            _write(
                root / ".github/ISSUE_TEMPLATE/bug_report.yml",
                'name: Bug \u2014 report\noptions:\n  - "**Label:** bad"\ndescription: |\n  ## Heading \u2014 inside block scalar\n  Stale `docs/PLATFORMS.md`.\n',
            )
            _write(root / "README.md", "# Irori\n\nFast \u2013 native.\n")
            _write(root / "fuzz/README.md", "# Fuzz\n\n- **Target:** pe_parse\n")
            _write(root / "tests/postman/README.md", "# Postman\n\nMock \u2014 suite.\n")
            _write(root / "website/README.md", "# Website\n\n- **Stack:** Astro\n")

            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn(".github/ISSUE_TEMPLATE/bug_report.yml:1: em/en dashes", joined)
            self.assertIn(".github/ISSUE_TEMPLATE/bug_report.yml:3: `- **Label:**`", joined)
            self.assertIn(".github/ISSUE_TEMPLATE/bug_report.yml:5: em/en dashes", joined)
            self.assertIn(".github/ISSUE_TEMPLATE/bug_report.yml:6: referenced path `docs/PLATFORMS.md`", joined)
            self.assertIn("README.md:3: em/en dashes", joined)
            self.assertIn("fuzz/README.md:3: `- **Label:**`", joined)
            self.assertIn("tests/postman/README.md:3: em/en dashes", joined)
            self.assertIn("website/README.md:3: `- **Label:**`", joined)

    def test_enforces_security_memory_safety_crate_parity(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(
                root / "Cargo.toml",
                '\n'.join(
                    [
                        '[workspace]',
                        'resolver = "2"',
                        'members = ["crates/*"]',
                        'exclude = ["crates/vendored"]',
                        '',
                        '[workspace.lints.rust]',
                        'unsafe_code = "forbid"',
                    ]
                )
                + '\n',
            )
            _write(
                root / "crates/alpha/Cargo.toml",
                '[package]\nname = "irori-alpha"\nversion = "0.1.0"\nedition = "2024"\n\n[lints]\nworkspace = true\n',
            )
            _write(
                root / "crates/ffi/Cargo.toml",
                '[package]\nname = "irori-ffi"\nversion = "0.1.0"\nedition = "2024"\n\n[lints.rust]\nunsafe_code = "allow"\n',
            )
            _write(root / "crates/ffi/src/lib.rs", "//! FFI crate.\n")
            _write(
                root / "docs/ARCHITECTURE.md",
                '\n'.join(
                    [
                        "# Architecture",
                        "",
                        "| Directory | Package | Role |",
                        "| --- | --- | --- |",
                        "| `crates/alpha` | `irori-alpha` | Alpha crate |",
                        "| `crates/ffi` | `irori-ffi` | FFI crate |",
                        "",
                        "### Excluded `[patch.crates-io]` Crates",
                        "",
                        "| Path | Package | Purpose |",
                        "| --- | --- | --- |",
                        "| `crates/vendored` | `vendored-patch` | Excluded patch |",
                        "",
                        "```mermaid",
                        "flowchart TD",
                        '    subgraph Layer["Core"]',
                        '        A["irori-alpha (crates/alpha)"]',
                        '        F["irori-ffi (crates/ffi)"]',
                        "    end",
                        "```",
                        "",
                        "```mermaid",
                        "sequenceDiagram",
                        "    UI->>B: run",
                        "```",
                    ]
                )
                + "\n",
            )

            # Missing section fails
            problems = check_repo(root)
            self.assertTrue(any("missing `## Memory Safety Guarantees`" in p for p in problems), problems)

            # Exact match passes
            _write(
                root / "SECURITY.md",
                "# Security\n\n## Memory Safety Guarantees\n\n- `crates/alpha` (`crates/alpha/src/lib.rs`)\n",
            )
            self.assertEqual(check_repo(root), [])

            # Missing forbid crate or listing FFI crate both fail
            _write(
                root / "SECURITY.md",
                "# Security\n\n## Memory Safety Guarantees\n\n- `crates/ffi` (`crates/ffi/src/lib.rs`)\n",
            )
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("active crate `crates/alpha` enforces `unsafe_code = \"forbid\"`", joined)
            self.assertIn("`crates/ffi` in `## Memory Safety Guarantees` does not enforce `unsafe_code = \"forbid\"`", joined)

    def test_enforces_crate_entrypoint_module_docs(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)

            # Long license header plus multi-line crate attribute above `//!` still passes.
            license_header = "".join(f"// License line {i}\n" for i in range(1, 26))
            _write(
                root / "crates/alpha/src/lib.rs",
                license_header
                + "#![allow(\n    clippy::too_many_arguments,\n)]\n#![forbid(unsafe_code)]\n\n//! Alpha crate invariants.\n",
            )
            self.assertEqual(check_repo(root), [])

            # `//!` placed after a code item does not count as a crate overview.
            _write(root / "crates/alpha/src/lib.rs", "pub mod settings;\n//! Too late.\n")
            problems = check_repo(root)
            self.assertTrue(
                any("crates/alpha/src/lib.rs: missing crate-level `//!` overview" in p for p in problems),
                problems,
            )

            # Missing `//!` on lib.rs fails.
            _write(root / "crates/alpha/src/lib.rs", "pub mod settings;\n")
            problems = check_repo(root)
            self.assertTrue(
                any("crates/alpha/src/lib.rs: missing crate-level `//!` overview" in p for p in problems),
                problems,
            )

            # Binary-only entrypoint (main.rs) also requires `//!`.
            (root / "crates/alpha/src/lib.rs").unlink()
            _write(root / "crates/alpha/src/main.rs", "fn main() {}\n")
            problems = check_repo(root)
            self.assertTrue(
                any("crates/alpha/src/main.rs: missing crate-level `//!` overview" in p for p in problems),
                problems,
            )

            _write(root / "crates/alpha/src/main.rs", "//! Alpha binary entrypoint.\nfn main() {}\n")
            # Restore lib.rs referenced by SECURITY.md and AGENTS.md in the synthetic fixture.
            _write(root / "crates/alpha/src/lib.rs", "//! Alpha crate.\n")
            self.assertEqual(check_repo(root), [])

    def test_enforces_fuzz_manifest_parity_with_root_workspace(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(
                root / "Cargo.toml",
                '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = ["crates/vendored", "fuzz"]\n\n'
                '[workspace.package]\nedition = "2024"\n\n'
                '[workspace.dependencies]\ngpui-kit = "0.8.0"\n\n'
                '[patch.crates-io]\ngpui-pre = { path = "crates/vendored" }\n',
            )
            _write(root / "fuzz/fuzz_targets/parse_pe.rs", "#![no_main]\n")
            _write(
                root / "fuzz/Cargo.toml",
                '[workspace]\n\n[package]\nname = "irori-fuzz"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n'
                '[dependencies]\ngpui-kit = "=0.8.0"\nirori-ui = { path = "../crates/alpha" }\n\n'
                '[[bin]]\nname = "parse_pe"\npath = "fuzz_targets/parse_pe.rs"\n\n'
                '[patch.crates-io]\ngpui-pre = { path = "../crates/vendored" }\n',
            )
            self.assertEqual(check_repo(root), [])

            # Drift in edition, unpinned/stale gpui-kit, missing/stale gpui-* patches, and bin mismatches must fail.
            _write(root / "fuzz/fuzz_targets/unlisted.rs", "#![no_main]\n")
            _write(
                root / "fuzz/Cargo.toml",
                '[workspace]\n\n[package]\nname = "irori-fuzz"\nversion = "0.0.0"\nedition = "2021"\npublish = false\n\n'
                '[dependencies]\ngpui-kit = "0.8.0"\nirori-ui = { path = "../crates/alpha" }\n\n'
                '[[bin]]\nname = "parse_pe"\npath = "fuzz_targets/parse_pe.rs"\n\n'
                '[[bin]]\nname = "ghost"\npath = "fuzz_targets/ghost.rs"\n\n'
                '[patch.crates-io]\ngpui-extra = { path = "../crates/vendored" }\n',
            )
            problems = check_repo(root)
            joined = "\n".join(problems)
            self.assertIn("fuzz/Cargo.toml: [package].edition is '2021', expected '2024'", joined)
            self.assertIn("fuzz/Cargo.toml: [dependencies].gpui-kit is '0.8.0', expected exact pin '=0.8.0'", joined)
            self.assertIn("fuzz/Cargo.toml: [patch.crates-io].gpui-pre path is None, expected '../crates/vendored'", joined)
            self.assertIn("fuzz/Cargo.toml: [patch.crates-io].gpui-extra is not present in root Cargo.toml", joined)
            self.assertIn("fuzz/Cargo.toml: [[bin]] 'ghost' references missing file 'fuzz/fuzz_targets/ghost.rs'", joined)
            self.assertIn("fuzz/Cargo.toml: fuzz target 'fuzz/fuzz_targets/unlisted.rs' is not registered as a [[bin]] entry", joined)

    def test_allows_numbered_adrs_and_enforces_prose_hygiene(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(
                root / "docs/adr/0001-sample-decision.md",
                "# ADR-0001: Sample\n\nUses `crates/alpha/src/lib.rs`.\n",
            )
            self.assertEqual(check_repo(root), [])

            _write(
                root / "docs/adr/bad-name.md",
                "# Unnumbered ADR\n",
            )
            _write(
                root / "docs/adr/0002-bad-prose.md",
                "# ADR-0002: Bad prose\n\nUses em dash \u2014 disallowed.\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("docs/adr/bad-name.md: unapproved Markdown file under docs/", joined)
            self.assertIn("docs/adr/0002-bad-prose.md:3: em/en dashes", joined)

    def test_allows_gpui_free_fuzz_manifest_and_rejects_stale_gpui_patches(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(
                root / "Cargo.toml",
                '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = ["crates/vendored", "fuzz"]\n\n'
                '[workspace.package]\nedition = "2024"\n\n'
                '[workspace.dependencies]\ngpui-kit = "0.8.0"\n\n'
                '[patch.crates-io]\ngpui-pre = { path = "crates/vendored" }\n',
            )
            _write(root / "fuzz/fuzz_targets/rich_text_html.rs", "#![no_main]\n")
            _write(
                root / "fuzz/Cargo.toml",
                '[workspace]\n\n[package]\nname = "irori-fuzz"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n'
                '[dependencies]\nirori-rich-text = { path = "../crates/alpha" }\n\n'
                '[[bin]]\nname = "rich_text_html"\npath = "fuzz_targets/rich_text_html.rs"\n',
            )
            self.assertEqual(check_repo(root), [])

            _write(
                root / "fuzz/Cargo.toml",
                '[workspace]\n\n[package]\nname = "irori-fuzz"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n'
                '[dependencies]\nirori-rich-text = { path = "../crates/alpha" }\n\n'
                '[[bin]]\nname = "rich_text_html"\npath = "fuzz_targets/rich_text_html.rs"\n\n'
                '[patch.crates-io]\ngpui-pre = { path = "../crates/vendored" }\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn(
                "fuzz/Cargo.toml: [patch.crates-io].gpui-pre is stale because fuzz/Cargo.toml does not depend on irori-ui or gpui-kit",
                joined,
            )

    def test_o1_architecture_budget_and_generated_crate_index_parity(self) -> None:
        import catalog

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_minimal_valid_repo(root)
            _write(root / ".github/scripts/catalog.py", "# placeholder\n")
            _write(root / "docs/CRATE_INDEX.md", catalog.render_crate_index(root))
            compact_arch = "\n".join(
                [
                    "# Architecture",
                    "",
                    "See [Crate Index](CRATE_INDEX.md) or run `.github/scripts/catalog.py`.",
                    "",
                    "```mermaid",
                    "flowchart TD",
                    '    L1["Layer 1 (foundation)"] --> L2["Layer 2 (leaf)"]',
                    "```",
                    "",
                    "```mermaid",
                    "sequenceDiagram",
                    "    participant UI as View",
                    "    participant B as Backend",
                    "    UI->>B: run",
                    "```",
                ]
            ) + "\n"
            _write(root / "docs/ARCHITECTURE.md", compact_arch)
            self.assertEqual(check_repo(root), [])

            # Exceeding the 20 KB O(1) architecture budget fails.
            _write(root / "docs/ARCHITECTURE.md", compact_arch + ("x" * 20_500) + "\n")
            joined = "\n".join(check_repo(root))
            self.assertIn("exceeds 20000-byte O(1) architecture budget", joined)

            # Stale CRATE_INDEX.md fails.
            _write(root / "docs/ARCHITECTURE.md", compact_arch)
            _write(root / "crates/beta/Cargo.toml", '[package]\nname = "irori-beta"\nversion = "0.1.0"\nedition = "2024"\n')
            _write(root / "crates/beta/src/lib.rs", "//! Beta crate.\n")
            joined = "\n".join(check_repo(root))
            self.assertIn("docs/CRATE_INDEX.md: out of sync", joined)


if __name__ == "__main__":
    unittest.main()
