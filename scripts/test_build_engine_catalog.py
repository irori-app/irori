"""Offline unit tests for scripts/build_engine_catalog.py."""

from __future__ import annotations

import json
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPTS_DIR.parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import build_engine_catalog as catalog


class BuildEngineCatalogTests(unittest.TestCase):
    def test_validates_all_repo_manifests(self) -> None:
        manifests = catalog.load_manifests(REPO_ROOT / "assets" / "engines")
        self.assertGreaterEqual(len(manifests), 30)
        ids = {m["id"] for m in manifests}
        self.assertIn("dolphin", ids)
        self.assertIn("pcsx2", ids)
        self.assertIn("flycast", ids)

    def test_validation_rejects_bad_urls_regexes_and_portable_paths(self) -> None:
        bad_cases = [
            {
                "id": "Bad_Id",
                "name": "Bad",
                "license": "MIT",
                "systems": ["nes"],
                "sources": [],
            },
            {
                "id": "bad-http",
                "name": "Bad",
                "license": "MIT",
                "systems": ["nes"],
                "sources": [{"type": "gitlab", "host": "http://gitlab.com", "project": "a/b", "assets": {}}],
            },
            {
                "id": "bad-tag",
                "name": "Bad",
                "license": "MIT",
                "systems": ["nes"],
                "sources": [{"type": "forgejo", "repo": "a/b", "tagPattern": "[unclosed", "assets": {}}],
            },
            {
                "id": "bad-portable",
                "name": "Bad",
                "license": "MIT",
                "systems": ["nes"],
                "sources": [],
                "portableLayout": {"kind": "markerAndLink", "marker": "../escape", "linkDirs": ["saves"]},
            },
        ]
        for doc in bad_cases:
            with self.assertRaises(ValueError):
                catalog.validate_manifest(doc)

    def test_github_gitlab_forgejo_buildbot_and_page_parsers(self) -> None:
        digest = "sha256:" + "a" * 64
        gh = json.dumps(
            [
                {
                    "tag_name": "v2.0.0-rc1",
                    "prerelease": True,
                    "published_at": "2026-07-02T00:00:00Z",
                    "assets": [
                        {
                            "name": "emu-linux.AppImage",
                            "browser_download_url": "https://example.org/pre",
                            "size": 100,
                            "digest": digest,
                        }
                    ],
                },
                {
                    "tag_name": "v1.5.0",
                    "prerelease": False,
                    "published_at": "2026-07-01T00:00:00Z",
                    "assets": [
                        {
                            "name": "emu-linux.AppImage",
                            "browser_download_url": "https://example.org/stable",
                            "size": 90,
                            "digest": digest,
                        }
                    ],
                },
            ]
        )
        stable = catalog.parse_github_releases(gh, r"^emu-linux\.AppImage$", [], None, "stable", None)
        self.assertEqual([r["version"] for r in stable], ["1.5.0"])
        self.assertEqual(stable[0]["sha256"], "a" * 64)

        pre = catalog.parse_github_releases(gh, r"^emu-linux\.AppImage$", [], None, "prerelease", r"^v\d+")
        self.assertEqual([r["version"] for r in pre], ["2.0.0-rc1", "1.5.0"])

        gl = json.dumps(
            [
                {
                    "tag_name": "v3.0.0",
                    "released_at": "2026-06-01T00:00:00Z",
                    "assets": {
                        "links": [
                            {
                                "name": "gl-linux.AppImage",
                                "url": "https://gitlab.com/a/b/p",
                                "direct_asset_url": "https://gitlab.com/a/b/dl/gl-linux.AppImage",
                            }
                        ]
                    },
                }
            ]
        )
        gl_res = catalog.parse_gitlab_releases(gl, r"gl-linux\.AppImage$", None, "stable", None)
        self.assertEqual(gl_res[0]["version"], "3.0.0")
        self.assertEqual(gl_res[0]["fileName"], "gl-linux.AppImage")

        fj = json.dumps(
            [
                {
                    "tag_name": "v0.4.0",
                    "published_at": "2026-06-15T00:00:00Z",
                    "assets": [
                        {
                            "name": "fj-linux.tar.gz",
                            "browser_download_url": "https://codeberg.org/a/b/fj-linux.tar.gz",
                            "size": 55,
                        }
                    ],
                }
            ]
        )
        fj_res = catalog.parse_forgejo_releases(fj, r"fj-linux\.tar\.gz$", None, "stable", None)
        self.assertEqual(fj_res[0]["version"], "0.4.0")
        self.assertEqual(fj_res[0]["size"], 55)

        bb = catalog.parse_buildbot_index(
            '<a href="/stable/1.21.0/">1.21.0/</a>',
            "https://buildbot.libretro.com/stable/",
            r"^(\d+\.\d+\.\d+)/$",
            "{version}/linux/x86_64/RetroArch.7z",
        )
        self.assertEqual(bb[0]["version"], "1.21.0")

        pg = catalog.parse_page_releases(
            r"<a href='releases\dreamm-4.0-linux-x64.tgz'>Linux</a>",
            r"releases[/\\]dreamm-(?P<version>[\d.]+)-linux-x64\.tgz",
            "https://aarongiles.com/dreamm/",
        )
        self.assertEqual(pg[0]["version"], "4.0")

    def test_build_catalog_writes_both_v2_files_and_keeps_previous_on_error(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            assets = root / "assets"
            out = root / "out"
            assets.mkdir()
            (assets / "ok-emu.json").write_text(
                json.dumps(
                    {
                        "id": "ok-emu",
                        "name": "Ok Emu",
                        "license": "MIT",
                        "systems": ["nes"],
                        "sources": [
                            {
                                "type": "github",
                                "repo": "org/ok-emu",
                                "assets": {"linux-x86_64": r"^ok\.AppImage$"},
                            }
                        ],
                    }
                ),
                encoding="utf-8",
            )
            (assets / "flaky-emu.json").write_text(
                json.dumps(
                    {
                        "id": "flaky-emu",
                        "name": "Flaky Emu",
                        "license": "MIT",
                        "systems": ["nes"],
                        "sources": [
                            {
                                "type": "forgejo",
                                "host": "codeberg.org",
                                "repo": "org/flaky",
                                "assets": {"linux-x86_64": r"^flaky\.tar\.gz$"},
                            }
                        ],
                    }
                ),
                encoding="utf-8",
            )

            seen_auth: dict[str, str | None] = {}

            def fake_fetch(url: str, headers: dict[str, str]) -> tuple[int, str]:
                seen_auth[url] = headers.get("Authorization")
                if "api.github.com" in url:
                    return (
                        200,
                        json.dumps(
                            [
                                {
                                    "tag_name": "v1.2.3",
                                    "assets": [
                                        {
                                            "name": "ok.AppImage",
                                            "browser_download_url": "https://github.com/org/ok-emu/ok.AppImage",
                                            "size": 1024,
                                            "digest": "sha256:" + "b" * 64,
                                        }
                                    ],
                                }
                            ]
                        ),
                    )
                return (503, "unavailable")

            prev_index = {
                "schemaVersion": 2,
                "engines": {
                    "flaky-emu": {
                        "linux-x86_64": [
                            {
                                "version": "0.9.0",
                                "url": "https://codeberg.org/org/flaky/flaky.tar.gz",
                                "fileName": "flaky.tar.gz",
                            }
                        ]
                    }
                },
            }
            cat, idx, warnings = catalog.build_catalog(
                assets,
                out,
                fetch=fake_fetch,
                github_token="secret-tok",
                previous_index=prev_index,
            )
            self.assertEqual(cat["schemaVersion"], 2)
            self.assertEqual(len(cat["engines"]), 2)
            self.assertEqual(idx["engines"]["ok-emu"]["linux-x86_64"][0]["sha256"], "b" * 64)
            # Flaky engine preserves previous index entry and emits a warning.
            self.assertEqual(idx["engines"]["flaky-emu"]["linux-x86_64"][0]["version"], "0.9.0")
            self.assertEqual(len(warnings), 1)
            # GITHUB_TOKEN must only be sent to api.github.com.
            for url, auth in seen_auth.items():
                if "api.github.com" in url:
                    self.assertEqual(auth, "Bearer secret-tok")
                else:
                    self.assertIsNone(auth)
            self.assertTrue((out / "engines-catalog.v2.json").is_file())
            self.assertTrue((out / "releases-index.v2.json").is_file())


if __name__ == "__main__":
    unittest.main()
