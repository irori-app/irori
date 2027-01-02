"""Build small, deterministic PCGamingWiki lookup buckets from a DataScoopers release."""

import csv
import hashlib
import json
from pathlib import Path
import sys
from collections import defaultdict

TABLES = [
    "games", "games__steam_appid", "games__gogcom_id", "games__engines",
    "games__genres", "games__modes", "api__direct3d_versions", "video", "input",
    "multiplayer", "multiplayer__local_modes", "multiplayer__online_modes",
    "multiplayer__lan_modes",
]
SUPPORT = {"true": "full", "always on": "full", "limited": "limited", "hackable": "with_fix"}
MODES = ["single", "coop", "local", "online", "mmo"]


def rows(folder, table):
    with (folder / f"{table}.csv").open(encoding="utf-8-sig", newline="") as f:
        yield from csv.DictReader(f)


def collect(folder):
    games = {}
    keys = defaultdict(set)
    for row in rows(folder, "games"):
        page = int(row["page_id"])
        title = "".join(c for c in row["page_name"].lower() if c.isalnum())
        if title:
            keys["title:" + title].add(page)
        dates = [f"{label}: {row[col]}" for label, col in (
            ("Windows", "released_windows"), ("Linux", "released_linux"),
            ("OS X", "released_os_x")) if row[col]]
        games[page] = {
            "page_id": page, "page_name": row["page_name"], "release_dates": dates, "pc": {}
        }

    for store, table in (("steam", "games__steam_appid"), ("gog", "games__gogcom_id")):
        for row in rows(folder, table):
            page, value = int(row["page_id"]), row["value"]
            if page in games and value.isdecimal() and row["position"] == "1":
                keys[f"{store}:{value}"].add(page)
                if store == "steam":
                    games[page]["steam_id"] = value

    for table in TABLES[3:]:
        for row in rows(folder, table):
            game = games.get(int(row["page_id"]))
            if game is None:
                continue
            pc = game["pc"]
            modes = game.setdefault("game_modes", set())
            if table == "video":
                for field, source in (("ultrawide", "ultrawidescreen"), ("hdr", "hdr"),
                                      ("uhd_4k", "4k_ultra_hd"), ("high_fps", "120_fps")):
                    if support := SUPPORT.get(row[source]):
                        pc[field] = support
            elif table == "input":
                support = SUPPORT.get(row["controller_support"])
                if support:
                    if support == "full" and row["full_controller_support"] != "true":
                        support = "limited"
                    pc["controller"] = support
            elif table == "games__engines":
                pc.setdefault("engines", []).append(row["name"])
            elif table == "games__genres":
                game.setdefault("genres", []).append(row["value"])
                if row["value"].startswith("MMO"):
                    modes.update(("online", "mmo"))
            elif table == "api__direct3d_versions":
                game.setdefault("direct3d_versions", []).append(row["value"])
            elif table == "games__modes" and row["value"] == "Singleplayer":
                modes.add("single")
            elif table == "multiplayer":
                for venue in ("local", "online", "lan"):
                    if row[venue] in ("true", "limited"):
                        modes.add("local" if venue == "local" else "online")
            elif table.startswith("multiplayer__") and row["value"] == "Co-op":
                modes.add("coop")

    for game in games.values():
        game["game_modes"] = [mode for mode in MODES if mode in game.get("game_modes", ())]
    return {key: games[next(iter(ids))] for key, ids in keys.items() if len(ids) == 1}


def write_buckets(records, output):
    buckets = defaultdict(dict)
    for key, game in records.items():
        digest = hashlib.sha256(key.encode()).hexdigest()
        buckets[digest[:3]][digest] = game
    output.mkdir(parents=True, exist_ok=True)
    for prefix, bucket in buckets.items():
        data = json.dumps(bucket, sort_keys=True, separators=(",", ":")).encode()
        if len(data) > 256 * 1024:
            raise ValueError(f"oversize bucket {prefix}")
        (output / f"{prefix}.json").write_bytes(data)


if __name__ == "__main__":
    if sys.argv[1:] == ["--tables"]:
        print(*(f"{t}.csv" for t in TABLES), sep="\n")
    else:
        records = collect(Path(sys.argv[1]))
        if len(records) < 50000 or sum("hdr" in g["pc"] for g in records.values()) < 100:
            raise ValueError("incomplete PCGamingWiki snapshot")
        write_buckets(records, Path(sys.argv[2]))
