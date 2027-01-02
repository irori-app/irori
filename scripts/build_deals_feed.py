#!/usr/bin/env python3
"""Generate static regional Deals, History, Bundles, and Giveaways feeds from
IsThereAnyDeal API v2 for the Irori desktop launcher.

Complies with ITAD API Terms of Service:
- Never modifies or strips affiliate/tracking parameters from ITAD URLs.
- Only queries official authorized storefronts (zero grey-market keyshops).
- Reads ITAD_API_KEY from the environment and never prints or writes it.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from datetime import datetime, timedelta, timezone
import json
import os
from pathlib import Path
import re
import shutil
import sys
import time
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen

ITAD_BASE = "https://api.isthereanydeal.com"
STEAM_BROWSE_URL = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/"
SCHEMA_VERSION = 1
USER_AGENT = "IroriDealsFeed/1.0 (+https://github.com/irori-app/irori)"

# Official ITAD shop IDs -> normalized Irori store keys (zero keyshops).
OFFICIAL_SHOPS: dict[int, tuple[str, str]] = {
    61: ("steam", "Steam"),
    35: ("gog", "GOG"),
    16: ("epic", "Epic Games"),
    36: ("gmg", "GMG"),
    6: ("fanatical", "Fanatical"),
    37: ("humble", "Humble Store"),
    50: ("nuuvem", "Nuuvem"),
    62: ("ubisoft", "Ubisoft Store"),
    24: ("gamersgate", "GamersGate"),
    20: ("gamebillet", "GameBillet"),
    66: ("wingamestore", "WinGameStore"),
    42: ("indiegala", "IndieGala"),
    27: ("gamesplanet", "Gamesplanet"),
    15: ("dreamgame", "DreamGame"),
}

OFFICIAL_SHOP_ORDER: dict[str, int] = {
    key: idx for idx, (key, _) in enumerate(OFFICIAL_SHOPS.values())
}

# Mirrors crates/extras/src/discounts/regions.rs DEALS_REGIONS.
REGIONS: list[tuple[str, str, str]] = [
    ("BR", "BR", "BRL"),
    ("US", "US", "USD"),
    ("GB", "GB", "GBP"),
    ("EU", "NL", "EUR"),
    ("CA", "CA", "CAD"),
    ("AU", "AU", "AUD"),
    ("PL", "PL", "PLN"),
    ("JP", "JP", "JPY"),
    ("KR", "KR", "KRW"),
    ("TR", "TR", "USD"),
    ("SE", "SE", "SEK"),
    ("CN", "CN", "CNY"),
]

MONTH_LABELS = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun",
    "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
]


@dataclass(frozen=True)
class RegionSpec:
    code: str
    country: str
    currency: str


def utc_now() -> datetime:
    return datetime.now(timezone.utc)


def parse_iso_timestamp(raw: str | None) -> datetime | None:
    if not raw or not isinstance(raw, str):
        return None
    text = raw.strip()
    if not text:
        return None
    if text.endswith("Z"):
        text = text[:-1] + "+00:00"
    try:
        dt = datetime.fromisoformat(text)
    except ValueError:
        return None
    return dt if dt.tzinfo is not None else dt.replace(tzinfo=timezone.utc)


def price_to_cents(obj: dict[str, Any] | None) -> int | None:
    if not isinstance(obj, dict):
        return None
    amount_int = obj.get("amountInt")
    if isinstance(amount_int, int) and amount_int >= 0:
        return amount_int
    amount = obj.get("amount")
    if isinstance(amount, (int, float)) and amount >= 0:
        return int(round(float(amount) * 100))
    return None


def map_shop(shop: dict[str, Any] | None) -> tuple[int, str, str] | None:
    if not isinstance(shop, dict):
        return None
    shop_id = shop.get("id")
    if not isinstance(shop_id, int) or shop_id not in OFFICIAL_SHOPS:
        return None
    key, label = OFFICIAL_SHOPS[shop_id]
    return shop_id, key, label


def format_drm_label(store_key: str, drms: list[dict[str, Any]] | None, is_dlc: bool) -> str | None:
    names: list[str] = []
    for item in drms or []:
        if isinstance(item, dict):
            name = str(item.get("name") or "").strip()
            if name and name not in names:
                names.append(name)
    lower = [n.lower() for n in names]
    suffix = " · DLC" if is_dlc else ""
    if any("drm free" in n or "drm-free" in n for n in lower) or store_key == "gog":
        return f"GOG · DRM-Free{suffix}" if store_key == "gog" else f"DRM-Free{suffix}"
    if store_key == "steam":
        return f"Steam · Direct{suffix}"
    if store_key == "epic":
        return f"Epic Games{suffix}"
    if any("steam" in n for n in lower):
        return f"Steam Key{suffix}"
    if names:
        return f"{names[0]}{suffix}"
    return f"DLC" if is_dlc else None


def extract_steam_app_id(item: dict[str, Any]) -> str | None:
    """Extract numeric Steam AppID from ITAD game assets/urls when available."""
    assets = item.get("assets")
    if isinstance(assets, dict):
        for val in assets.values():
            if isinstance(val, str) and "/steam/apps/" in val:
                after = val.split("/steam/apps/", 1)[1]
                digits = "".join(ch for ch in after.split("/", 1)[0] if ch.isdigit())
                if digits:
                    return digits
    deal = item.get("deal")
    if isinstance(deal, dict):
        url = str(deal.get("url") or "")
        if "store.steampowered.com/app/" in url:
            after = url.split("store.steampowered.com/app/", 1)[1]
            digits = "".join(ch for ch in after.split("/", 1)[0] if ch.isdigit())
            if digits:
                return digits
    return None


def pick_image_url(assets: dict[str, Any] | None, steam_app_id: str | None) -> str | None:
    if isinstance(assets, dict):
        for key in ("banner400", "banner600", "banner300", "boxart", "banner145"):
            val = assets.get(key)
            if isinstance(val, str) and val.startswith("https://"):
                return val
    if steam_app_id:
        return f"https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{steam_app_id}/header.jpg"
    return None


def normalize_offer(
    deal_obj: dict[str, Any],
    fallback_currency: str,
    is_dlc: bool,
    history_low_cents: int | None = None,
) -> dict[str, Any] | None:
    mapped = map_shop(deal_obj.get("shop"))
    if mapped is None:
        return None
    shop_id, store_key, shop_name = mapped
    price_obj = deal_obj.get("price")
    regular_obj = deal_obj.get("regular")
    price_cents = price_to_cents(price_obj)
    base_cents = price_to_cents(regular_obj)
    if price_cents is None:
        return None
    url = str(deal_obj.get("url") or "").strip()
    if not url.startswith("https://"):
        return None
    currency = (
        str(price_obj.get("currency") or "").strip().upper()
        if isinstance(price_obj, dict)
        else ""
    ) or fallback_currency
    cut = deal_obj.get("cut")
    cut_int = int(cut) if isinstance(cut, (int, float)) and cut >= 0 else 0
    voucher_raw = deal_obj.get("voucher")
    voucher = str(voucher_raw).strip() if isinstance(voucher_raw, str) and voucher_raw.strip() else None

    low_cents = history_low_cents
    if low_cents is None:
        low_obj = deal_obj.get("historyLow")
        if isinstance(low_obj, dict):
            low_cents = price_to_cents(low_obj.get("all") or low_obj.get("y1") or low_obj)

    flag = str(deal_obj.get("flag") or "").strip().upper()
    is_low = cut_int > 0 and (
        flag == "H"
        or (low_cents is not None and low_cents > 0 and price_cents <= low_cents + 1)
    )

    return {
        "shop_id": shop_id,
        "store_key": store_key,
        "shop_name": shop_name,
        "price_cents": price_cents,
        "base_cents": base_cents if base_cents is not None else price_cents,
        "cut": cut_int,
        "currency": currency,
        "voucher": voucher,
        "drm": format_drm_label(store_key, deal_obj.get("drm"), is_dlc),
        "url": url,
        "is_historical_low": is_low,
        "historical_low_cents": low_cents,
    }


def aggregate_monthly_history(
    raw_entries: list[dict[str, Any]],
    now: datetime,
    current_price_cents: int | None = None,
    target_currency: str | None = None,
) -> list[dict[str, Any]]:
    """Collapse raw ITAD history events into up to 12 monthly points (oldest -> newest).

    When `target_currency` is set, prefers entries denominated in that currency so
    USD storefront events (e.g. Humble/IndieGala) never corrupt BRL/JPY/PLN charts.
    """
    norm_target = target_currency.strip().upper() if target_currency else None
    all_parsed: list[tuple[tuple[int, int], int, str | None]] = []
    for entry in raw_entries:
        if not isinstance(entry, dict):
            continue
        ts = parse_iso_timestamp(entry.get("timestamp"))
        deal = entry.get("deal")
        if ts is None or not isinstance(deal, dict):
            continue
        price_obj = deal.get("price")
        cents = price_to_cents(price_obj)
        if cents is None:
            continue
        cur = (
            str(price_obj.get("currency") or "").strip().upper()
            if isinstance(price_obj, dict)
            else ""
        ) or None
        all_parsed.append(((ts.year, ts.month), cents, cur))

    matched = (
        [item for item in all_parsed if item[2] == norm_target]
        if norm_target
        else all_parsed
    )
    chosen = matched if matched else all_parsed

    buckets: dict[tuple[int, int], int] = {}
    for key, cents, _ in chosen:
        prev = buckets.get(key)
        if prev is None or cents < prev:
            buckets[key] = cents

    # Walk last 12 calendar months ending at `now`.
    months: list[tuple[int, int]] = []
    year, month = now.year, now.month
    for _ in range(12):
        months.append((year, month))
        month -= 1
        if month == 0:
            month = 12
            year -= 1
    months.reverse()

    points: list[dict[str, Any]] = []
    last_known: int | None = None
    for idx, (y, m) in enumerate(months):
        val = buckets.get((y, m))
        if val is not None:
            last_known = val
        elif idx == len(months) - 1 and current_price_cents is not None:
            val = current_price_cents
            last_known = val
        else:
            val = last_known

        if val is not None:
            points.append(
                {
                    "month": MONTH_LABELS[m - 1],
                    "year": y,
                    "price_cents": val,
                }
            )

    if points and current_price_cents is not None:
        points[-1]["price_cents"] = min(points[-1]["price_cents"], current_price_cents)
    return points


MOBILE_GIVEAWAY_RE = re.compile(r"\b(mobile|android|ios)\b", re.IGNORECASE)
GIVEAWAY_NOISE_RE = re.compile(
    r"(?:\s*[-–—:|]\s*|\s+)(?:free\s+on\s+(?:egs|epic(?:\s+games(?:\s+store)?)?|steam|gog|itch(?:\.io)?|prime(?:\s+gaming)?|amazon(?:\s+prime)?|indiegala)|\((?:egs|epic|steam|gog|itchio|itch\.io|prime gaming)\))\s*$",
    re.IGNORECASE,
)


def clean_giveaway_title(title: str) -> str:
    cleaned = title.strip()
    for _ in range(2):
        updated = GIVEAWAY_NOISE_RE.sub("", cleaned).strip(" -–—:|")
        if updated == cleaned or not updated:
            break
        cleaned = updated
    return cleaned or title.strip()


def alnum_key(text: str) -> str:
    return "".join(ch for ch in text.lower() if ch.isalnum())


def extract_steam_app_id_from_url(url: str) -> str | None:
    if "store.steampowered.com/app/" not in url:
        return None
    after = url.split("store.steampowered.com/app/", 1)[1]
    digits = "".join(ch for ch in after.split("/", 1)[0] if ch.isdigit())
    return digits or None


def map_giveaway_store(title: str, url: str) -> str | None:
    low_title = title.lower()
    low_url = url.lower()
    if "prime gaming" in low_title or "amazon prime" in low_title or "gaming.amazon." in low_url or "luna.amazon." in low_url:
        return "prime"
    if "epicgames.com" in low_url or "epic games" in low_title or "on egs" in low_title:
        return "epic"
    if "steampowered.com" in low_url or "on steam" in low_title:
        return "steam"
    if "gog.com" in low_url or "on gog" in low_title:
        return "gog"
    if "itch.io" in low_url or "itch.io" in low_title:
        return "itch"
    return None


DLC_GIVEAWAY_RE = re.compile(
    r"\b(dlc|costume pack|starter pack|skin pack|character pack|weapon pack|"
    r"booster pack|item pack|cosmetic pack|add-?on|soundtrack|season pass|"
    r"in-game|expansion pack)\b",
    re.IGNORECASE,
)


def filter_active_giveaways(
    raw_items: list[dict[str, Any]],
    now: datetime,
    image_resolver: Any | None = None,
    steam_types: dict[str, int] | None = None,
) -> list[dict[str, Any]]:
    """Keep only PC base-game giveaways claimable right now (zero DLC/upcoming/expired/mobile)."""
    out: list[dict[str, Any]] = []
    seen: set[tuple[str, str]] = set()
    for item in raw_items:
        if not isinstance(item, dict):
            continue
        raw_title = str(item.get("title") or "").strip()
        url = str(item.get("url") or "").strip()
        if not raw_title or not url.startswith("https://"):
            continue
        if (
            "coming soon" in raw_title.lower()
            or "mystery game" in raw_title.lower()
            or MOBILE_GIVEAWAY_RE.search(raw_title)
            or DLC_GIVEAWAY_RE.search(raw_title)
        ):
            continue
        expiry = parse_iso_timestamp(item.get("expiry"))
        if expiry is not None and expiry <= now:
            continue
        publish = parse_iso_timestamp(item.get("publish"))
        if publish is not None and publish > now:
            continue
        store = map_giveaway_store(raw_title, url)
        if store is None:
            continue
        steam_id = extract_steam_app_id_from_url(url)
        if steam_id and steam_types is not None:
            item_type = steam_types.get(steam_id)
            if item_type is not None and item_type != 0:
                continue
        title = clean_giveaway_title(raw_title)
        dedupe_key = (store, alnum_key(title))
        if dedupe_key in seen:
            continue
        seen.add(dedupe_key)
        image_url: str | None = (
            f"https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{steam_id}/header.jpg"
            if steam_id
            else None
        )
        if image_url is None and image_resolver is not None:
            image_url = image_resolver(title)
        out.append(
            {
                "id": f"itad-ga-{item.get('id') or len(out)}",
                "title": title,
                "store": store,
                "claim_url": url,
                "image_url": image_url,
                "ends_at": item.get("expiry"),
                "count": item.get("count") if isinstance(item.get("count"), int) else 1,
            }
        )
    return out


def normalize_bundles(raw_items: list[dict[str, Any]], now: datetime) -> list[dict[str, Any]]:
    out: list[dict[str, Any]] = []
    for item in raw_items:
        if not isinstance(item, dict):
            continue
        title = str(item.get("title") or "").strip()
        url = str(item.get("url") or "").strip()
        if not title or not url.startswith("https://"):
            continue
        expiry = parse_iso_timestamp(item.get("expiry"))
        if expiry is not None and expiry <= now:
            continue
        page = item.get("page")
        store_name = str(page.get("name") if isinstance(page, dict) else "").strip() or "Bundle"
        tiers_raw = item.get("tiers") or []
        min_cents: int | None = None
        currency = "USD"
        games: list[str] = []
        for tier in tiers_raw:
            if not isinstance(tier, dict):
                continue
            p_obj = tier.get("price")
            cents = price_to_cents(p_obj)
            if cents is not None and (min_cents is None or cents < min_cents):
                min_cents = cents
                if isinstance(p_obj, dict) and p_obj.get("currency"):
                    currency = str(p_obj["currency"]).upper()
            for g in tier.get("games") or []:
                if isinstance(g, dict):
                    g_title = str(g.get("title") or "").strip()
                    if g_title and g_title not in games:
                        games.append(g_title)
        out.append(
            {
                "id": f"itad-bundle-{item.get('id') or len(out)}",
                "title": title,
                "store": store_name,
                "url": url,
                "min_price_cents": min_cents,
                "currency": currency,
                "ends_at": item.get("expiry"),
                "games": games,
                "total_games": len(games),
            }
        )
    return out


class ItadClient:
    def __init__(self, api_key: str, timeout: float = 20.0) -> None:
        self.api_key = api_key
        self.timeout = timeout

    def _request_json(
        self,
        path: str,
        params: dict[str, Any] | None = None,
        body: Any | None = None,
    ) -> Any:
        qs = urlencode(params or {}, doseq=True)
        url = f"{ITAD_BASE}{path}" + (f"?{qs}" if qs else "")
        data = json.dumps(body).encode("utf-8") if body is not None else None
        headers = {
            "User-Agent": USER_AGENT,
            "Accept": "application/json",
            "ITAD-API-Key": self.api_key,
        }
        if data is not None:
            headers["Content-Type"] = "application/json"
        req = Request(url, data=data, headers=headers, method="POST" if data is not None else "GET")
        with urlopen(req, timeout=self.timeout) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def fetch_deals(self, country: str, limit: int = 400, sort: str = "-hot") -> list[dict[str, Any]]:
        shops_csv = ",".join(str(s) for s in OFFICIAL_SHOPS)
        target = max(1, int(limit))
        out: list[dict[str, Any]] = []
        offset = 0
        while len(out) < target:
            page_size = min(200, target - len(out))
            data = self._request_json(
                "/deals/v2",
                params={
                    "country": country,
                    "shops": shops_csv,
                    "offset": offset,
                    "limit": page_size,
                    "sort": sort,
                    "nondeals": "false",
                    "mature": "true",
                },
            )
            if not isinstance(data, dict):
                break
            page_items = list(data.get("list") or [])
            if not page_items:
                break
            out.extend(page_items)
            if data.get("hasMore") is False:
                break
            next_offset = data.get("nextOffset")
            offset = next_offset if isinstance(next_offset, int) and next_offset > offset else offset + len(page_items)
        return out[:target]

    def fetch_prices(self, ids: list[str], country: str) -> list[dict[str, Any]]:
        shops_csv = ",".join(str(s) for s in OFFICIAL_SHOPS)
        out: list[dict[str, Any]] = []
        for i in range(0, len(ids), 100):
            chunk = ids[i : i + 100]
            data = self._request_json(
                "/games/prices/v3",
                params={
                    "country": country,
                    "shops": shops_csv,
                    "deals": "false",
                    "vouchers": "true",
                    "capacity": 0,
                },
                body=chunk,
            )
            if isinstance(data, list):
                out.extend(data)
        return out

    def fetch_history(self, game_id: str, country: str, since_iso: str) -> list[dict[str, Any]]:
        shops_csv = ",".join(str(s) for s in OFFICIAL_SHOPS)
        data = self._request_json(
            "/games/history/v2",
            params={"id": game_id, "country": country, "shops": shops_csv, "since": since_iso},
        )
        return data if isinstance(data, list) else []

    def fetch_steam_app_ids(self, ids: list[str]) -> dict[str, str | None]:
        """Resolve ITAD game UUIDs -> Steam AppIDs via `/lookup/shop/61/id/v1`."""
        out: dict[str, str | None] = {}
        for i in range(0, len(ids), 200):
            chunk = ids[i : i + 200]
            try:
                data = self._request_json("/lookup/shop/61/id/v1", body=chunk)
            except (HTTPError, URLError, TimeoutError, json.JSONDecodeError) as exc:
                print(f"warning: ITAD Steam ID lookup failed: {exc}", file=sys.stderr)
                continue
            if not isinstance(data, dict):
                continue
            for gid in chunk:
                entries = data.get(gid)
                found: str | None = None
                if isinstance(entries, list):
                    for shop_id in entries:
                        if isinstance(shop_id, str) and shop_id.startswith("app/"):
                            digits = shop_id.split("/", 1)[1].strip()
                            if digits.isdigit():
                                found = digits
                                break
                out[gid] = found
        return out

    def fetch_bundles(self, country: str = "US") -> list[dict[str, Any]]:
        data = self._request_json("/bundles/v1", params={"country": country})
        return data if isinstance(data, list) else []

    def fetch_giveaways(self) -> list[dict[str, Any]]:
        data = self._request_json("/giveaways/v1")
        return data if isinstance(data, list) else []

    def search_game_image(self, title: str) -> str | None:
        """Resolve a cover image URL via ITAD `/games/search/v1` for giveaways without art."""
        q = title.strip()
        if not q:
            return None
        try:
            data = self._request_json("/games/search/v1", params={"title": q, "results": 5})
        except (HTTPError, URLError, TimeoutError, json.JSONDecodeError) as exc:
            print(f"warning: ITAD giveaway art lookup failed for {q!r}: {exc}", file=sys.stderr)
            return None
        if not isinstance(data, list):
            return None
        target = alnum_key(q)
        fallback_img: str | None = None
        for entry in data:
            if not isinstance(entry, dict):
                continue
            img = pick_image_url(entry.get("assets"), None)
            if not img:
                continue
            cand = alnum_key(str(entry.get("title") or ""))
            if cand == target:
                return img
            if fallback_img is None and target and (cand.startswith(target) or target.startswith(cand)):
                fallback_img = img
        return fallback_img


def fetch_steam_item_types(app_ids: list[str], timeout: float = 15.0) -> dict[str, int]:
    """Batch-fetch Steam `type` (`0` = base game, `4` = DLC, etc.) via IStoreBrowseService."""
    unique = sorted({aid for aid in app_ids if aid.isdigit()})
    out: dict[str, int] = {}
    for i in range(0, len(unique), 100):
        chunk = unique[i : i + 100]
        payload = json.dumps(
            {
                "ids": [{"appid": int(aid)} for aid in chunk],
                "context": {"language": "english", "country_code": "US"},
                "data_request": {},
            },
            separators=(",", ":"),
        )
        url = f"{STEAM_BROWSE_URL}?{urlencode({'input_json': payload})}"
        req = Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
        try:
            with urlopen(req, timeout=timeout) as resp:
                data = json.loads(resp.read().decode("utf-8"))
        except (HTTPError, URLError, TimeoutError, json.JSONDecodeError) as exc:
            print(f"warning: Steam batch item-type lookup failed: {exc}", file=sys.stderr)
            continue
        items = (data.get("response") or {}).get("store_items") or []
        for item in items:
            if not isinstance(item, dict):
                continue
            aid = item.get("appid")
            item_type = item.get("type")
            if isinstance(aid, int) and isinstance(item_type, int):
                out[str(aid)] = item_type
    return out


def fetch_steam_reviews(app_ids: list[str], timeout: float = 15.0) -> dict[str, tuple[int, int]]:
    """Batch-fetch Steam `(percent_positive, review_count)` (up to 100 AppIDs/request)."""
    unique = sorted({aid for aid in app_ids if aid.isdigit()})
    out: dict[str, tuple[int, int]] = {}
    for i in range(0, len(unique), 100):
        chunk = unique[i : i + 100]
        payload = json.dumps(
            {
                "ids": [{"appid": int(aid)} for aid in chunk],
                "context": {"language": "english", "country_code": "US"},
                "data_request": {"include_reviews": True},
            },
            separators=(",", ":"),
        )
        url = f"{STEAM_BROWSE_URL}?{urlencode({'input_json': payload})}"
        req = Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
        data = None
        for attempt in range(2):
            try:
                with urlopen(req, timeout=timeout) as resp:
                    data = json.loads(resp.read().decode("utf-8"))
                break
            except HTTPError as exc:
                if exc.code in (502, 503, 504) and attempt == 0:
                    time.sleep(1.5)
                    continue
                print(f"warning: Steam batch review lookup failed: {exc}", file=sys.stderr)
                break
            except (URLError, TimeoutError, json.JSONDecodeError) as exc:
                print(f"warning: Steam batch review lookup failed: {exc}", file=sys.stderr)
                break
        if data is None:
            continue
        items = (data.get("response") or {}).get("store_items") or []
        for item in items:
            if not isinstance(item, dict):
                continue
            aid = item.get("appid")
            summary = ((item.get("reviews") or {}).get("summary_filtered")) or {}
            pct = summary.get("percent_positive")
            cnt = summary.get("review_count") or 0
            if isinstance(aid, int) and isinstance(pct, int) and isinstance(cnt, int) and cnt > 0:
                out[str(aid)] = (max(0, min(100, pct)), cnt)
    return out


def load_previous_history(
    previous_dir: Path | None,
    region_code: str,
) -> tuple[dict[str, list[dict[str, Any]]], dict[str, str]]:
    """Read prior regional history series and per-game refresh timestamps for incremental reuse."""
    if previous_dir is None:
        return {}, {}
    path = previous_dir / f"history-{region_code}.v1.json"
    if not path.is_file():
        return {}, {}
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}, {}
    if not isinstance(doc, dict):
        return {}, {}
    raw_series = doc.get("series")
    series = raw_series if isinstance(raw_series, dict) else {}
    raw_updated = doc.get("series_updated")
    fallback_ts = str(doc.get("updated_at") or "").strip()
    updated_map: dict[str, str] = {}
    if isinstance(raw_updated, dict):
        for k, v in raw_updated.items():
            if isinstance(k, str) and isinstance(v, str):
                updated_map[k] = v
    elif fallback_ts:
        for k in series:
            if isinstance(k, str) and not k.startswith("steam:"):
                updated_map[k] = fallback_ts
    return series, updated_map


def reuse_or_refresh_series(
    prev_points: list[dict[str, Any]] | None,
    prev_updated_iso: str | None,
    now: datetime,
    current_price_cents: int,
    max_age_hours: int = 24,
) -> tuple[list[dict[str, Any]] | None, bool]:
    """Return `(reused_points, is_fresh)` when cached monthly history is still valid."""
    if not isinstance(prev_points, list) or not prev_points:
        return None, False
    cur_month = MONTH_LABELS[now.month - 1]
    last = prev_points[-1]
    if not isinstance(last, dict):
        return None, False
    same_month = last.get("month") == cur_month and last.get("year") == now.year
    ts = parse_iso_timestamp(prev_updated_iso)
    is_fresh = bool(
        same_month
        and ts is not None
        and (now - ts) < timedelta(hours=max_age_hours)
    )
    cloned = [dict(pt) for pt in prev_points if isinstance(pt, dict)]
    if not cloned:
        return None, False
    if same_month and isinstance(cloned[-1].get("price_cents"), int):
        cloned[-1]["price_cents"] = min(cloned[-1]["price_cents"], current_price_cents)
    return cloned, is_fresh


def build_region_snapshot(
    client: ItadClient,
    region: RegionSpec,
    now: datetime,
    deal_limit: int,
    history_refresh_budget: int,
    steam_id_cache: dict[str, str | None],
    review_cache: dict[str, tuple[int, int]],
    previous_dir: Path | None = None,
) -> tuple[dict[str, Any], dict[str, Any]]:
    hot = client.fetch_deals(region.country, limit=deal_limit, sort="-hot")
    trending_limit = min(deal_limit, 200)
    try:
        trending = client.fetch_deals(region.country, limit=trending_limit, sort="-trending") if trending_limit > 0 else []
    except (HTTPError, URLError, TimeoutError, json.JSONDecodeError) as exc:
        print(f"warning: ITAD -trending fetch failed ({region.code}): {exc}", file=sys.stderr)
        trending = []
    top_cut = client.fetch_deals(region.country, limit=min(deal_limit, 100), sort="-cut")

    max_unique = max(deal_limit, 600) if deal_limit >= 400 else deal_limit + trending_limit + min(deal_limit, 100)
    merged: dict[str, dict[str, Any]] = {}
    ordered_ids: list[str] = []
    for raw in hot + trending + top_cut:
        gid = str(raw.get("id") or "").strip()
        if not gid or gid in merged:
            continue
        merged[gid] = raw
        ordered_ids.append(gid)
        if len(ordered_ids) >= max_unique:
            break

    prices_by_id: dict[str, dict[str, Any]] = {}
    if ordered_ids:
        for entry in client.fetch_prices(ordered_ids, region.country):
            eid = str(entry.get("id") or "").strip()
            if eid:
                prices_by_id[eid] = entry

    missing_steam_ids = [gid for gid in ordered_ids if gid not in steam_id_cache]
    if missing_steam_ids:
        steam_id_cache.update(client.fetch_steam_app_ids(missing_steam_ids))

    missing_reviews = [
        aid
        for gid in ordered_ids
        if (aid := steam_id_cache.get(gid) or extract_steam_app_id(merged[gid]))
        and aid not in review_cache
    ]
    if missing_reviews:
        review_cache.update(fetch_steam_reviews(missing_reviews))

    deals_out: list[dict[str, Any]] = []
    for gid in ordered_ids:
        raw = merged[gid]
        title = str(raw.get("title") or "").strip()
        if not title:
            continue
        kind = str(raw.get("type") or "game").strip().lower()
        is_dlc = kind in ("dlc", "package")
        steam_app_id = steam_id_cache.get(gid) or extract_steam_app_id(raw)
        image_url = pick_image_url(raw.get("assets"), steam_app_id)
        if not image_url and not steam_app_id:
            continue
        rev = review_cache.get(steam_app_id) if steam_app_id else None
        steam_review_pct = rev[0] if rev else None
        steam_review_count = rev[1] if rev else None

        p_info = prices_by_id.get(gid) or {}
        h_low = p_info.get("historyLow") if isinstance(p_info.get("historyLow"), dict) else {}
        h_low_cents = price_to_cents(h_low.get("all") or h_low.get("y1"))

        offers: list[dict[str, Any]] = []
        raw_deals = p_info.get("deals") if isinstance(p_info.get("deals"), list) else []
        if not raw_deals and isinstance(raw.get("deal"), dict):
            raw_deals = [raw["deal"]]

        best_by_shop: dict[str, dict[str, Any]] = {}
        for d in raw_deals:
            norm = normalize_offer(d, region.currency, is_dlc, h_low_cents)
            if norm is None:
                continue
            prev = best_by_shop.get(norm["store_key"])
            if prev is None or (norm["price_cents"], -norm["cut"]) < (
                prev["price_cents"],
                -prev["cut"],
            ):
                best_by_shop[norm["store_key"]] = norm

        offers = list(best_by_shop.values())
        if not offers:
            continue
        offers.sort(
            key=lambda o: (
                o["price_cents"],
                -o["cut"],
                OFFICIAL_SHOP_ORDER.get(o["store_key"], len(OFFICIAL_SHOP_ORDER)),
            )
        )
        # Paid deals feed excludes 100%-off freebies, free demos, and expired 0%-cut entries.
        if offers[0]["price_cents"] == 0 or not any(o["cut"] > 0 for o in offers):
            continue

        deals_out.append(
            {
                "id": gid,
                "slug": str(raw.get("slug") or "").strip(),
                "title": title,
                "is_dlc": is_dlc,
                "steam_app_id": steam_app_id,
                "steam_review_pct": steam_review_pct,
                "steam_review_count": steam_review_count,
                "image_url": image_url,
                "offers": offers,
            }
        )

    updated = now.strftime("%Y-%m-%dT%H:%M:%SZ")
    since_iso = (now - timedelta(days=365)).strftime("%Y-%m-%dT%H:%M:%SZ")
    prev_series, prev_updated = load_previous_history(previous_dir, region.code)
    history_map: dict[str, list[dict[str, Any]]] = {}
    series_updated: dict[str, str] = {}
    fetched_count = 0

    for entry in deals_out:
        gid = entry["id"]
        cur_cents = entry["offers"][0]["price_cents"]
        reused, is_fresh = reuse_or_refresh_series(
            prev_series.get(gid),
            prev_updated.get(gid),
            now,
            cur_cents,
        )
        pts: list[dict[str, Any]] | None = None
        if is_fresh and reused:
            pts = reused
            if gid in prev_updated:
                series_updated[gid] = prev_updated[gid]
        elif fetched_count < history_refresh_budget:
            fetched_count += 1
            try:
                raw_hist = client.fetch_history(gid, region.country, since_iso)
                pts = aggregate_monthly_history(
                    raw_hist,
                    now,
                    current_price_cents=cur_cents,
                    target_currency=region.currency,
                )
                if pts:
                    series_updated[gid] = updated
            except (HTTPError, URLError, TimeoutError, json.JSONDecodeError) as exc:
                print(f"warning: history fetch failed for {gid} ({region.code}): {exc}", file=sys.stderr)
                pts = reused
                if pts and gid in prev_updated:
                    series_updated[gid] = prev_updated[gid]
            time.sleep(0.05)
        elif reused:
            pts = reused
            if gid in prev_updated:
                series_updated[gid] = prev_updated[gid]

        if pts:
            history_map[gid] = pts
            if entry.get("steam_app_id"):
                history_map[f"steam:{entry['steam_app_id']}"] = pts

    deals_doc = {
        "schema": SCHEMA_VERSION,
        "region": region.code,
        "currency": region.currency,
        "updated_at": updated,
        "deals": deals_out,
    }
    history_doc = {
        "schema": SCHEMA_VERSION,
        "region": region.code,
        "currency": region.currency,
        "updated_at": updated,
        "series": history_map,
        "series_updated": series_updated,
    }
    return deals_doc, history_doc


def write_json_atomic(path: Path, payload: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(payload, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    tmp.replace(path)


def copy_fallback(previous_dir: Path | None, output_dir: Path, filename: str) -> bool:
    if previous_dir is None:
        return False
    prev = previous_dir / filename
    if prev.is_file():
        output_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(prev, output_dir / filename)
        return True
    return False


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build Irori static Deals feeds from ITAD API v2.")
    parser.add_argument("--output", type=Path, required=True, help="Output directory for JSON feeds.")
    parser.add_argument("--previous-dir", type=Path, default=None, help="Previous feed dir for fallback.")
    parser.add_argument("--regions", type=str, default="", help="Comma-separated region codes (default: all).")
    parser.add_argument("--deal-limit", type=int, default=400, help="Primary (-hot) deals limit per region.")
    parser.add_argument(
        "--history-limit",
        "--history-refresh-budget",
        dest="history_refresh_budget",
        type=int,
        default=75,
        help="Max fresh 12m history fetches per region per run (cached <24h reused automatically).",
    )
    args = parser.parse_args(argv)

    api_key = os.environ.get("ITAD_API_KEY", "").strip()
    if not api_key:
        print("ERROR: ITAD_API_KEY environment variable is not set.", file=sys.stderr)
        return 2

    selected = {c.strip().upper() for c in args.regions.split(",") if c.strip()}
    targets = [
        RegionSpec(code, country, currency)
        for code, country, currency in REGIONS
        if not selected or code in selected
    ]
    if not targets:
        print("ERROR: no matching region codes.", file=sys.stderr)
        return 2

    client = ItadClient(api_key)
    now = utc_now()
    updated = now.strftime("%Y-%m-%dT%H:%M:%SZ")
    args.output.mkdir(parents=True, exist_ok=True)

    steam_id_cache: dict[str, str | None] = {}
    review_cache: dict[str, tuple[int, int]] = {}
    for region in targets:
        deals_name = f"deals-{region.code}.v1.json"
        hist_name = f"history-{region.code}.v1.json"
        try:
            deals_doc, hist_doc = build_region_snapshot(
                client,
                region,
                now,
                args.deal_limit,
                args.history_refresh_budget,
                steam_id_cache,
                review_cache,
                previous_dir=args.previous_dir,
            )
            write_json_atomic(args.output / deals_name, deals_doc)
            write_json_atomic(args.output / hist_name, hist_doc)
            print(f"built {region.code}: {len(deals_doc['deals'])} deals, {len(hist_doc['series'])} history keys")
        except Exception as exc:  # noqa: BLE001
            print(f"warning: region {region.code} failed ({exc}); trying fallback", file=sys.stderr)
            copy_fallback(args.previous_dir, args.output, deals_name)
            copy_fallback(args.previous_dir, args.output, hist_name)

    try:
        bundles = normalize_bundles(client.fetch_bundles("US"), now)
        write_json_atomic(
            args.output / "bundles.v1.json",
            {"schema": SCHEMA_VERSION, "updated_at": updated, "bundles": bundles},
        )
        print(f"built bundles: {len(bundles)}")
    except Exception as exc:  # noqa: BLE001
        print(f"warning: bundles failed ({exc}); trying fallback", file=sys.stderr)
        copy_fallback(args.previous_dir, args.output, "bundles.v1.json")

    try:
        img_cache: dict[str, str | None] = {}

        def resolve_art(title: str) -> str | None:
            k = alnum_key(title)
            if k not in img_cache:
                img_cache[k] = client.search_game_image(title)
            return img_cache[k]

        raw_giveaways = client.fetch_giveaways()
        ga_steam_ids = [
            aid
            for item in raw_giveaways
            if isinstance(item, dict)
            for aid in [extract_steam_app_id_from_url(str(item.get("url") or ""))]
            if aid
        ]
        steam_types = fetch_steam_item_types(ga_steam_ids) if ga_steam_ids else {}
        giveaways = filter_active_giveaways(
            raw_giveaways,
            now,
            image_resolver=resolve_art,
            steam_types=steam_types,
        )
        write_json_atomic(
            args.output / "giveaways.v1.json",
            {"schema": SCHEMA_VERSION, "updated_at": updated, "giveaways": giveaways},
        )
        print(f"built giveaways: {len(giveaways)}")
    except Exception as exc:  # noqa: BLE001
        print(f"warning: giveaways failed ({exc}); trying fallback", file=sys.stderr)
        copy_fallback(args.previous_dir, args.output, "giveaways.v1.json")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
