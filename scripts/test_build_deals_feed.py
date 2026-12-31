#!/usr/bin/env python3
"""Unit tests for scripts/build_deals_feed.py."""

from __future__ import annotations

from datetime import datetime, timezone
from pathlib import Path
import tempfile
import unittest

import build_deals_feed as bdf


class BuildDealsFeedTests(unittest.TestCase):
    def setUp(self) -> None:
        self.now = datetime(2026, 12, 14, 18, 0, 0, tzinfo=timezone.utc)

    def test_preserves_affiliate_url_and_parses_voucher_and_historical_low(self) -> None:
        raw = {
            "shop": {"id": 36, "name": "GreenManGaming"},
            "price": {"amount": 99.9, "amountInt": 9990, "currency": "BRL"},
            "regular": {"amount": 249.9, "amountInt": 24990, "currency": "BRL"},
            "cut": 60,
            "voucher": "CYBER10",
            "flag": "H",
            "drm": [{"id": 61, "name": "Steam"}],
            "url": "https://itad.link/track/abc123?aff=irori&keep=1",
        }
        offer = bdf.normalize_offer(raw, "BRL", is_dlc=False, history_low_cents=9990)
        self.assertIsNotNone(offer)
        assert offer is not None
        self.assertEqual(offer["store_key"], "gmg")
        self.assertEqual(offer["price_cents"], 9990)
        self.assertEqual(offer["base_cents"], 24990)
        self.assertEqual(offer["voucher"], "CYBER10")
        self.assertEqual(offer["drm"], "Steam Key")
        self.assertTrue(offer["is_historical_low"])
        self.assertEqual(offer["url"], "https://itad.link/track/abc123?aff=irori&keep=1")

    def test_rejects_non_https_urls(self) -> None:
        raw = {
            "shop": {"id": 61, "name": "Steam"},
            "price": {"amountInt": 1999, "currency": "USD"},
            "regular": {"amountInt": 3999, "currency": "USD"},
            "cut": 50,
            "url": "http://store.steampowered.com/app/620",
        }
        self.assertIsNone(bdf.normalize_offer(raw, "USD", is_dlc=False))

    def test_aggregates_12_month_history_taking_monthly_low_in_target_currency(self) -> None:
        raw = [
            {"timestamp": "2026-01-10T00:00:00Z", "deal": {"price": {"amountInt": 19990, "currency": "BRL"}}},
            {"timestamp": "2026-01-22T00:00:00Z", "deal": {"price": {"amountInt": 14990, "currency": "BRL"}}},
            # USD storefront entry must not corrupt BRL history
            {"timestamp": "2026-01-25T00:00:00Z", "deal": {"price": {"amountInt": 3599, "currency": "USD"}}},
            {"timestamp": "2026-06-15T00:00:00Z", "deal": {"price": {"amountInt": 11990, "currency": "BRL"}}},
            {"timestamp": "2026-12-10T00:00:00Z", "deal": {"price": {"amountInt": 9990, "currency": "BRL"}}},
        ]
        pts = bdf.aggregate_monthly_history(
            raw, self.now, current_price_cents=9990, target_currency="BRL"
        )
        self.assertEqual(len(pts), 12)
        self.assertEqual(pts[0], {"month": "Jan", "year": 2026, "price_cents": 14990})
        self.assertEqual(pts[5], {"month": "Jun", "year": 2026, "price_cents": 11990})
        self.assertEqual(pts[-1], {"month": "Dec", "year": 2026, "price_cents": 9990})

    def test_filters_only_active_giveaways_including_prime_gaming_and_drops_upcoming(self) -> None:
        raw = [
            {
                "id": "1",
                "title": "BioShock Infinite (Prime Gaming)",
                "url": "https://gaming.amazon.com/bioshock",
                "publish": "2026-12-01T00:00:00Z",
                "expiry": "2026-12-22T16:00:00Z",
                "count": 1,
            },
            {
                "id": "2",
                "title": "Mystery Game 2 - Holiday Sale",
                "url": "https://store.epicgames.com/en-US/free-games",
                "publish": "2026-12-17T16:00:00Z",
                "expiry": "2026-12-18T16:00:00Z",
            },
            {
                "id": "3",
                "title": "Expired Freebie (Steam)",
                "url": "https://store.steampowered.com/app/10",
                "publish": "2026-11-01T00:00:00Z",
                "expiry": "2026-12-01T00:00:00Z",
            },
            {
                "id": "4",
                "title": "Future Drop (GOG)",
                "url": "https://www.gog.com/en/game/foo",
                "publish": "2026-12-20T00:00:00Z",
                "expiry": "2026-12-27T00:00:00Z",
            },
            {
                "id": "5",
                "title": "HORN free on MOBILE from EGS",
                "url": "https://store.epicgames.com/purchase?offers=1",
                "publish": "2026-12-10T00:00:00Z",
                "expiry": "2026-12-20T00:00:00Z",
            },
            {
                "id": "6",
                "title": "My Darkest Witch - FREE on IndieGala",
                "url": "https://freebies.indiegala.com/my-darkest-witch",
                "publish": "2026-12-10T00:00:00Z",
                "expiry": "2026-12-20T00:00:00Z",
            },
        ]
        active = bdf.filter_active_giveaways(raw, self.now)
        self.assertEqual(len(active), 1)
        self.assertEqual(active[0]["store"], "prime")
        self.assertEqual(active[0]["claim_url"], "https://gaming.amazon.com/bioshock")

    def test_normalizes_active_bundles_and_drops_expired(self) -> None:
        raw = [
            {
                "id": "b1",
                "title": "Humble Sci-Fi Pack",
                "url": "https://www.humblebundle.com/games/scifi",
                "page": {"name": "Humble Bundle"},
                "expiry": "2026-12-25T00:00:00Z",
                "tiers": [
                    {
                        "price": {"amountInt": 1000, "currency": "USD"},
                        "games": [{"title": "Prey"}, {"title": "Signalis"}],
                    },
                    {
                        "price": {"amountInt": 1800, "currency": "USD"},
                        "games": [{"title": "Mass Effect Legendary"}],
                    },
                ],
            },
            {
                "id": "b2",
                "title": "Old Bundle",
                "url": "https://www.fanatical.com/en/bundle/old",
                "expiry": "2026-12-01T00:00:00Z",
                "tiers": [],
            },
        ]
        bundles = bdf.normalize_bundles(raw, self.now)
        self.assertEqual(len(bundles), 1)
        self.assertEqual(bundles[0]["min_price_cents"], 1000)
        self.assertEqual(bundles[0]["games"], ["Prey", "Signalis", "Mass Effect Legendary"])

    def test_copy_fallback_preserves_previous_feed(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            prev = Path(td) / "prev"
            out = Path(td) / "out"
            prev.mkdir()
            (prev / "deals-BR.v1.json").write_text('{"schema":1}', encoding="utf-8")
            self.assertTrue(bdf.copy_fallback(prev, out, "deals-BR.v1.json"))
            self.assertEqual((out / "deals-BR.v1.json").read_text(encoding="utf-8"), '{"schema":1}')

    def test_cleans_giveaway_titles_dedupes_punctuation_and_populates_images(self) -> None:
        raw = [
            {
                "id": "10",
                "title": "Wondering Heart free on EGS",
                "url": "https://store.epicgames.com/p/wondering-heart",
                "expiry": "2027-01-09T02:27:00+01:00",
            },
            {
                "id": "11",
                "title": "Skull and Bones: Deluxe Edition",
                "url": "https://store.epicgames.com/p/skull-and-bones",
                "expiry": "2026-12-17T17:00:00+01:00",
            },
            {
                "id": "12",
                "title": "Skull and Bones Deluxe Edition free on EGS",
                "url": "https://store.epicgames.com/p/skull-and-bones-2",
                "expiry": "2026-12-17T17:00:00+01:00",
            },
            {
                "id": "13",
                "title": "Ruins To Fortress - FREE on Steam",
                "url": "https://store.steampowered.com/app/2585860/Ruins_To_Fortress/",
                "expiry": "2026-12-18T17:00:00+01:00",
            },
            {
                "id": "14",
                "title": "Chicken Shoot: Xmas Edition - FREE on GOG",
                "url": "https://www.gog.com/en/game/chicken_shoot_xmas_edition",
            },
        ]
        resolved = bdf.filter_active_giveaways(
            raw,
            self.now,
            image_resolver=lambda t: f"https://assets.isthereanydeal.com/{bdf.alnum_key(t)}/banner400.jpg",
        )
        self.assertEqual(len(resolved), 4)
        self.assertEqual(resolved[0]["title"], "Wondering Heart")
        self.assertEqual(
            resolved[0]["image_url"],
            "https://assets.isthereanydeal.com/wonderingheart/banner400.jpg",
        )
        self.assertEqual(resolved[1]["title"], "Skull and Bones: Deluxe Edition")
        self.assertEqual(resolved[2]["title"], "Ruins To Fortress")
        self.assertEqual(
            resolved[2]["image_url"],
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/2585860/header.jpg",
        )
        self.assertEqual(resolved[3]["title"], "Chicken Shoot: Xmas Edition")

    def test_reuses_fresh_previous_history_and_updates_current_month_low(self) -> None:
        prev_pts = [
            {"month": "Nov", "year": 2026, "price_cents": 19990},
            {"month": "Dec", "year": 2026, "price_cents": 14990},
        ]
        reused, fresh = bdf.reuse_or_refresh_series(
            prev_pts,
            "2026-12-14T10:00:00Z",
            self.now,
            current_price_cents=12990,
        )
        self.assertTrue(fresh)
        assert reused is not None
        self.assertEqual(reused[-1]["price_cents"], 12990)

        reused_stale, fresh_stale = bdf.reuse_or_refresh_series(
            prev_pts,
            "2026-12-12T10:00:00Z",
            self.now,
            current_price_cents=15990,
        )
        self.assertFalse(fresh_stale)
        assert reused_stale is not None
        self.assertEqual(reused_stale[-1]["price_cents"], 14990)

    def test_bundles_keep_all_games_beyond_sixteen(self) -> None:
        raw = [
            {
                "id": "b-big",
                "title": "Mega Charity Bundle",
                "url": "https://www.humblebundle.com/games/mega",
                "page": {"name": "Humble Bundle"},
                "expiry": "2026-12-30T00:00:00Z",
                "tiers": [
                    {
                        "price": {"amountInt": 1500, "currency": "USD"},
                        "games": [{"title": f"Game {i}"} for i in range(24)],
                    }
                ],
            }
        ]
        bundles = bdf.normalize_bundles(raw, self.now)
        self.assertEqual(len(bundles), 1)
        self.assertEqual(len(bundles[0]["games"]), 24)
        self.assertEqual(bundles[0]["games"][-1], "Game 23")

    def test_drops_dlc_giveaways_by_title_and_steam_item_type(self) -> None:
        raw = [
            {
                "id": "d1",
                "title": "Hero Costume Pack DLC - FREE on Steam",
                "url": "https://store.steampowered.com/app/1001",
                "expiry": "2026-12-20T00:00:00Z",
            },
            {
                "id": "d2",
                "title": "Silent Addon Without Keyword - FREE on Steam",
                "url": "https://store.steampowered.com/app/1002",
                "expiry": "2026-12-20T00:00:00Z",
            },
            {
                "id": "d3",
                "title": "Full Base Game - FREE on Steam",
                "url": "https://store.steampowered.com/app/1003",
                "expiry": "2026-12-20T00:00:00Z",
            },
        ]
        active = bdf.filter_active_giveaways(
            raw,
            self.now,
            steam_types={"1002": 4, "1003": 0},
        )
        self.assertEqual([g["title"] for g in active], ["Full Base Game"])

    def test_fetch_deals_paginates_with_next_offset(self) -> None:
        client = bdf.ItadClient("test-key")
        calls: list[dict[str, object]] = []

        def fake_request(path: str, params=None, body=None):
            calls.append(dict(params or {}))
            offset = int((params or {}).get("offset", 0))
            if offset == 0:
                return {"nextOffset": 200, "hasMore": True, "list": [{"id": f"g{i}"} for i in range(200)]}
            if offset == 200:
                return {"nextOffset": 350, "hasMore": False, "list": [{"id": f"g{i}"} for i in range(200, 350)]}
            return {"nextOffset": offset, "hasMore": False, "list": []}

        client._request_json = fake_request  # type: ignore[method-assign]
        items = client.fetch_deals("BR", limit=400, sort="-hot")
        self.assertEqual(len(items), 350)
        self.assertEqual([c["offset"] for c in calls], [0, 200])
        self.assertEqual([c["limit"] for c in calls], [200, 200])

    def test_build_region_snapshot_drops_items_without_image_or_steam_id(self) -> None:
        class FakeClient:
            def fetch_deals(self, country: str, limit: int = 400, sort: str = "-hot"):
                if sort == "-hot":
                    return [
                        {
                            "id": "no-art",
                            "title": "Obscure Pack",
                            "assets": {},
                            "deal": {
                                "shop": {"id": 61, "name": "Steam"},
                                "price": {"amountInt": 500, "currency": "BRL"},
                                "regular": {"amountInt": 5000, "currency": "BRL"},
                                "cut": 90,
                                "url": "https://example.com/1",
                            },
                        },
                        {
                            "id": "with-art",
                            "title": "Real Game",
                            "assets": {"banner300": "https://example.com/b.jpg"},
                            "deal": {
                                "shop": {"id": 35, "name": "GOG"},
                                "price": {"amountInt": 1500, "currency": "BRL"},
                                "regular": {"amountInt": 3000, "currency": "BRL"},
                                "cut": 50,
                                "url": "https://example.com/2",
                            },
                        },
                    ]
                return []

            def fetch_prices(self, ids, country):
                return []

            def fetch_steam_app_ids(self, ids):
                return {gid: None for gid in ids}

            def fetch_history(self, game_id, country, since_iso):
                return []

        deals_doc, _ = bdf.build_region_snapshot(
            FakeClient(),  # type: ignore[arg-type]
            bdf.RegionSpec("BR", "BR", "BRL"),
            self.now,
            deal_limit=10,
            history_refresh_budget=0,
            steam_id_cache={},
            review_cache={},
        )
        self.assertEqual([d["id"] for d in deals_doc["deals"]], ["with-art"])

    def test_fetch_prices_requests_full_price_offers_and_unlimited_capacity(self) -> None:
        client = bdf.ItadClient("test-key")
        captured: list[tuple[str, dict[str, object], object]] = []

        def fake_request(path: str, params=None, body=None):
            captured.append((path, dict(params or {}), body))
            return []

        client._request_json = fake_request  # type: ignore[method-assign]
        client.fetch_prices(["game-1", "game-2"], "US")
        self.assertEqual(len(captured), 1)
        path, params, body = captured[0]
        self.assertEqual(path, "/games/prices/v3")
        self.assertEqual(params["country"], "US")
        self.assertEqual(params["deals"], "false")
        self.assertEqual(params["vouchers"], "true")
        self.assertEqual(params["capacity"], 0)
        self.assertEqual(
            params["shops"],
            ",".join(str(sid) for sid in bdf.OFFICIAL_SHOPS),
        )
        self.assertEqual(body, ["game-1", "game-2"])

    def test_map_shop_strictly_rejects_non_official_shops(self) -> None:
        self.assertEqual(bdf.map_shop({"id": 61, "name": "Steam"}), (61, "steam", "Steam"))
        self.assertIsNone(bdf.map_shop({"id": 9999, "name": "Keyshop"}))
        self.assertIsNone(
            bdf.normalize_offer(
                {
                    "shop": {"id": 9999, "name": "Keyshop"},
                    "price": {"amountInt": 500, "currency": "USD"},
                    "regular": {"amountInt": 2000, "currency": "USD"},
                    "cut": 75,
                    "url": "https://example.com/keyshop",
                },
                "USD",
                is_dlc=False,
            )
        )

    def test_full_price_offer_never_sets_historical_low(self) -> None:
        raw = {
            "shop": {"id": 61, "name": "Steam"},
            "price": {"amountInt": 2999, "currency": "USD"},
            "regular": {"amountInt": 2999, "currency": "USD"},
            "cut": 0,
            "flag": "H",
            "url": "https://store.steampowered.com/app/123/",
        }
        offer = bdf.normalize_offer(raw, "USD", is_dlc=False, history_low_cents=2999)
        self.assertIsNotNone(offer)
        assert offer is not None
        self.assertEqual(offer["cut"], 0)
        self.assertFalse(offer["is_historical_low"])

    def test_build_region_snapshot_keeps_full_price_offers_picks_best_per_shop_and_drops_expired(self) -> None:
        class FakeClient:
            def fetch_deals(self, country: str, limit: int = 400, sort: str = "-hot"):
                if sort != "-hot":
                    return []
                return [
                    {
                        "id": "active-game",
                        "title": "Active Game",
                        "assets": {"banner300": "https://example.com/active.jpg"},
                    },
                    {
                        "id": "expired-game",
                        "title": "Expired Game",
                        "assets": {"banner300": "https://example.com/expired.jpg"},
                    },
                ]

            def fetch_prices(self, ids, country):
                return [
                    {
                        "id": "active-game",
                        "historyLow": {"all": {"amountInt": 1499, "currency": "USD"}},
                        "deals": [
                            # Higher-priced Steam listing before cheaper Steam listing.
                            {
                                "shop": {"id": 61, "name": "Steam"},
                                "price": {"amountInt": 2999, "currency": "USD"},
                                "regular": {"amountInt": 2999, "currency": "USD"},
                                "cut": 0,
                                "url": "https://store.steampowered.com/app/100/",
                            },
                            {
                                "shop": {"id": 36, "name": "GMG"},
                                "price": {"amountInt": 1999, "currency": "USD"},
                                "regular": {"amountInt": 2999, "currency": "USD"},
                                "cut": 33,
                                "url": "https://www.greenmangaming.com/games/active/",
                            },
                            {
                                "shop": {"id": 36, "name": "GMG"},
                                "price": {"amountInt": 1499, "currency": "USD"},
                                "regular": {"amountInt": 2999, "currency": "USD"},
                                "cut": 50,
                                "url": "https://www.greenmangaming.com/games/active-voucher/",
                            },
                            {
                                "shop": {"id": 35, "name": "GOG"},
                                "price": {"amountInt": 2999, "currency": "USD"},
                                "regular": {"amountInt": 2999, "currency": "USD"},
                                "cut": 0,
                                "url": "https://www.gog.com/en/game/active",
                            },
                            {
                                "shop": {"id": 9999, "name": "Unofficial"},
                                "price": {"amountInt": 100, "currency": "USD"},
                                "regular": {"amountInt": 2999, "currency": "USD"},
                                "cut": 97,
                                "url": "https://example.com/unofficial",
                            },
                        ],
                    },
                    {
                        "id": "expired-game",
                        "deals": [
                            {
                                "shop": {"id": 61, "name": "Steam"},
                                "price": {"amountInt": 1999, "currency": "USD"},
                                "regular": {"amountInt": 1999, "currency": "USD"},
                                "cut": 0,
                                "url": "https://store.steampowered.com/app/200/",
                            },
                        ],
                    },
                ]

            def fetch_steam_app_ids(self, ids):
                return {gid: None for gid in ids}

            def fetch_history(self, game_id, country, since_iso):
                return []

        deals_doc, _ = bdf.build_region_snapshot(
            FakeClient(),  # type: ignore[arg-type]
            bdf.RegionSpec("US", "US", "USD"),
            self.now,
            deal_limit=10,
            history_refresh_budget=0,
            steam_id_cache={},
            review_cache={},
        )
        self.assertEqual([d["id"] for d in deals_doc["deals"]], ["active-game"])
        offers = deals_doc["deals"][0]["offers"]
        self.assertEqual(
            [(o["store_key"], o["price_cents"], o["cut"], o["is_historical_low"]) for o in offers],
            [
                ("gmg", 1499, 50, True),
                ("steam", 2999, 0, False),
                ("gog", 2999, 0, False),
            ],
        )

    def test_official_shops_parity_across_python_itad_rs_and_query_rs(self) -> None:
        import re

        repo_root = Path(__file__).resolve().parent.parent
        itad_rs = (repo_root / "crates/extras/src/discounts/itad.rs").read_text(encoding="utf-8")
        query_rs = (repo_root / "crates/feature-discover/src/deals/query.rs").read_text(encoding="utf-8")

        csv_match = re.search(r'const OFFICIAL_SHOP_IDS_CSV: &str = "([^"]+)";', itad_rs)
        self.assertIsNotNone(csv_match, "OFFICIAL_SHOP_IDS_CSV must exist in itad.rs")
        assert csv_match is not None
        expected_csv = ",".join(str(sid) for sid in bdf.OFFICIAL_SHOPS)
        self.assertEqual(csv_match.group(1), expected_csv)

        rust_pairs = [
            (int(sid), key)
            for sid, key in re.findall(
                r'OfficialDealStore\s*\{\s*shop_id:\s*(\d+),\s*key:\s*"([^"]+)"',
                query_rs,
            )
        ]
        py_pairs = [(sid, key) for sid, (key, _) in bdf.OFFICIAL_SHOPS.items()]
        self.assertEqual(rust_pairs, py_pairs)


if __name__ == "__main__":
    unittest.main()
