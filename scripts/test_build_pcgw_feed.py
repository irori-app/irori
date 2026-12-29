"""Offline fixtures for the PCGamingWiki fallback feed."""

import json
import tempfile
import unittest
from pathlib import Path

from build_pcgw_feed import TABLES, collect, write_buckets


class FeedTest(unittest.TestCase):
    def test_keys_and_facts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in TABLES:
                (root / f"{name}.csv").write_text("page_id\n")
            (root / "games.csv").write_text(
                "page_id,page_name,released_windows,released_linux,released_os_x\n"
                "1,Crimson Desert,2026-03-19,,\n2,Duplicate,,,\n3,Duplicate!,,,\n"
            )
            (root / "games__steam_appid.csv").write_text(
                "page_id,position,value\n1,1,3321460\n1,2,4024620\n"
            )
            (root / "games__gogcom_id.csv").write_text("page_id,position,value\n1,1,12\n")
            (root / "video.csv").write_text(
                "page_id,hdr,ultrawidescreen,120_fps,4k_ultra_hd\n1,true,hackable,limited,unknown\n"
            )
            (root / "input.csv").write_text(
                "page_id,controller_support,full_controller_support\n1,true,false\n"
            )
            (root / "multiplayer.csv").write_text("page_id,online,local,lan\n1,true,false,false\n")
            (root / "multiplayer__online_modes.csv").write_text("page_id,value\n1,Co-op\n")
            games = collect(root)
            self.assertEqual(set(games), {"title:crimsondesert", "steam:3321460", "gog:12"})
            game = games["gog:12"]
            self.assertEqual(game["page_name"], "Crimson Desert")
            self.assertEqual(game["release_dates"], ["Windows: 2026-03-19"])
            self.assertEqual(game["game_modes"], ["coop", "online"])
            self.assertEqual(game["pc"], {
                "hdr": "full", "ultrawide": "with_fix", "high_fps": "limited", "controller": "limited"
            })
            write_buckets(games, root / "v1")
            bucket = json.loads((root / "v1/826.json").read_text())
            self.assertEqual(bucket["82658f23c037f3867225fa6a1e5525fb2135d5c78d0ebec35737518d05c8346a"], game)

    def test_reject_oversized_bucket(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                write_buckets({"title:big": {"value": "x" * 262144}}, Path(tmp))
