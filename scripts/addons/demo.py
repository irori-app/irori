#!/usr/bin/env python3
"""Build the kit's cold, portable demo profile without launching any games."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from extension_profiles import write_json

ART = Path(__file__).resolve().parents[2] / "crates/ui-kit/assets/preview"
# Stable app ID, title, genres, durations of completed sessions in minutes.
GAMES = (
    ("tide", "Tide", ["Aventura", "Multijogador local"], (20, 35, 60, 80, 110, 130, 105)),
    ("summit", "Summit", ["Estratégia", "Aventura"], (120, 90, 150, 100, 140, 120)),
    ("dawn", "Dawn", ["RPG"], (15, 25, 40)),
    ("tide2", "Tide II · Maré alta", ["Aventura"], ()),
    ("summit2", "Summit II · Dupla de gelo", ["Estratégia", "Cooperativo local"], ()),
    ("dawn2", "Dawn II · Jardim do sol", ["RPG", "Aventura"], ()),
    ("tide3", "Tide III · Coral", [], ()),
    ("summit3", "Summit III · Horizonte", ["Estratégia"], ()),
    ("dawn3", "Dawn III · Eclipse", [], ()),
)


def prepare(root: Path) -> None:
    """Create only a new profile. Never copy a developer's paths or settings."""
    root.mkdir(parents=True, exist_ok=False)
    config, covers = root / "config", root / "usuario/capas"
    covers.mkdir(parents=True)
    for series in ("tide", "summit", "dawn"):
        for kind in ("cover", "banner"):
            name = f"{series}-{kind}.webp"
            shutil.copyfile(ART / name, covers / name)

    write_json(config / "settings.json", {
        "uiLanguage": "pt_BR", "iroriNetworkMode": "offline",
        "iroriCheckForAppUpdates": False, "checkForUpdatesOnStartup": False,
        "iroriUi": {"libraryLayout": "grid"},
    })
    apps, sessions, playtime = [], [], {}
    description = "Jogo fictício para testar complementos. Não há arquivos de jogo."
    for slug, title, genres, minutes in GAMES:
        art = "~/capas/" + slug.rstrip("23")
        app = "r53" + slug
        apps.append(dict(app_name=app, title=title, platform="linux", genres=genres,
                         description=description, cover_art=art + "-cover.webp",
                         background_art=art + "-banner.webp"))
        if minutes:
            key = "sideload:" + app
            rows = []
            for duration in minutes:
                date = f"2026-11-{len(sessions) + len(rows) + 1:02d}T18:00:00Z"
                rows.append(dict(game=key, started=date, seconds=duration * 60))
            sessions.extend(rows)
            playtime[key] = dict(total_minutes=sum(minutes), first_played=rows[0]["started"],
                                 last_played=rows[-1]["started"])
    write_json(config / "stores/sideload/library.json", dict(version=1, apps=apps))
    # A second cached copy lets Copies exercise cross-store matching. There is
    # no account, download, install record, executable, or remote artwork.
    write_json(root / "cache/stores/gog/library.json", [
        dict(runner="gog", app_name="r53tidealt", title="Tide", genres=["Aventura"],
             description=description, installable=False),
    ])

    state = config / "state"
    write_json(state / "library.json", {
        "favourites": ["sideload:r53tide"], "recent": list(reversed(playtime)),
        "playtime": playtime, "ratings": {"sideload:r53summit": 5, "sideload:r53tide": 4},
        "categories": {"Duplas": ["sideload:r53tide", "sideload:r53summit2"]},
    })
    (state / "sessions.jsonl").write_text(
        "".join(json.dumps(row) + "\n" for row in sessions), encoding="utf-8")
    history = [dict(id=f"demo{i}", name=title, at=sessions[i]["started"])
               for i, title in [(6, "Farol aceso"), (3, "Travessia"), (0, "Primeira onda")]]
    write_json(state / "achievements.json", {"games": {"sideload:r53tide": {
        "total": 5, "unlocked": len(history), "history": history, "recent": history,
        "unlocked_ids": [u["id"] for u in history],
    }}})
    (state / "onboarding-done").write_text("done\n", encoding="utf-8")
    write_json(state / "getting-started.json", dict(look=True, play=True))
    (root / "r53-demo").write_text("Irori R53\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New demo folder next to Testar-Irori.sh")
    prepare(parser.parse_args().output)
