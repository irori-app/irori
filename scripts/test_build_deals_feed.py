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


if __name__ == "__main__":
    unittest.main()
