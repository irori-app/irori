"""Materialize the offline desktop examples in a new directory."""
import argparse
import json
import shutil
from pathlib import Path

HERE = Path(__file__).resolve().parent
IMAGES = HERE.parents[2] / "docs" / "screenshots" / "theme-studio"


def read(path):
    return json.loads((HERE / path).read_text(encoding="utf-8"))


def icon_example():
    """Use English captions in the tour without changing the original project."""
    pack = read("community.irori-icones/manifest.json")
    captions = {
        "Cor de destaque": "Accent color",
        "Raio dos cartões": "Card corners",
        "Barra lateral": "Sidebar",
        "Escala do texto em porcentagem": "Text size (%)",
        "Opacidade em porcentagem": "Opacity (%)",
        "Quase lá": "Almost there",
        "Nenhum jogo nessa faixa": "No games in this range",
        "Em foco": "In focus",
        "Favoritos": "Favorites",
        "{count} jogos": "{count} games",
        "Mais jogados": "Most played",
        "Pulso semanal": "This week",
        "Extensão opcional": "Optional extension",
        "Sem registros": "No activity",
        "Sem resultados": "No results",
        "Voltar a jogar": "Play again",
        "Na biblioteca": "In your library",
        "Descobrir": "Discover",
        "Nesta página": "On this page",
    }
    for field in pack["options"]["fields"]:
        field["label"] = captions.get(field["label"], field["label"])
    widgets = pack["scenes"]["desktop.library"]["widgets"]
    widgets["desk"]["pages"] = ["My library", "Workshop"]
    for tile in widgets["tiles"]:
        for part in tile["parts"]:
            if "title" in part:
                part["title"] = captions.get(part["title"], part["title"])
            binding = part.get("binding", {})
            for key in ("format", "empty", "unavailable"):
                if key in binding:
                    binding[key] = captions.get(binding[key], binding[key])
    return pack


def examples():
    # The four sources stay editable in their own formats.
    yield "panel", read("library-panel.json")
    yield "icones", icon_example()

    prisma = icon_example()
    prisma.update(id="community.irori-prisma", name="Irori Prisma")
    prisma["requires_features"] = ["scenes.desktop.library.cards.v1"]
    prisma["scenes"]["desktop.library"] = read("prisma-library.json")
    yield "prisma", prisma

    # Map the specific Argila fixture. Use Studio to export arbitrary drafts.
    project = read("desktop-studio/Irori-Argila.irori-draft")
    desktop = project["draft"]["desktop"]
    argila = read("library-panel.json")
    argila.update(
        id="community.irori-argila",
        name=project["draft"]["name"],
        requires_features=["scenes.desktop.game.composition.v1"],
        seed=desktop["seed"],
        scenes=project["scenes"],
        desktop={
            "font": desktop["font"],
            "geometry": {
                "border_width": desktop["border"],
                "typography_scale": desktop["typography"],
            },
            "glass": {"opacity": desktop["opacity"]},
            "sidebar": {"style": desktop["sidebar"]},
            "card": {
                "density": desktop["density"],
                "radius": desktop["radius"],
                "hover_lift": desktop["lift"],
            },
            "game_page": desktop["game_page"],
        },
    )
    yield "argila", argila


def stage_examples():
    """Build five editable projects using the same recipes as the in-app gallery."""
    for name, game, colors in [
        ("console", "galeria", None),
        ("cinema", "orbita", ("#151320", "#252138", "#faf6ff", "#c6aaff")),
        ("minimal", "bolso", ("#faf5ed", "#eee4d9", "#332621", "#963b23")),
        ("arcade", "orbita", ("#09191f", "#112832", "#ebfaf9", "#51dfc2")),
        ("dashboard", "galeria", ("#09191f", "#112832", "#ebfaf9", "#51dfc2")),
    ]:
        pack = read("library-panel.json")
        pack.update(id=f"community.irori-r44-{name}", name=f"Irori {name.title()}")
        if colors:
            bg, surface, text, accent = colors
            pack["seed"].update(mode="light" if name == "minimal" else "dark",
                                background=bg, surface=surface, foreground=text, accent=accent)
        library = read("prisma-library.json") if name == "arcade" else {}
        library["widgets"] = read(f"stage/{name}.json")
        pack["scenes"]["desktop.library"] = library
        pack["scenes"]["desktop.game"] = read(f"scene_projects/layout/{game}.json")
        pack["requires_features"] = ["scenes.desktop.library.stage.v1"]
        yield f"stage/{name}", pack


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory, outside your profile")
    parser.add_argument("--stage", action="store_true", help="use the five R44 projects")
    args = parser.parse_args()
    dest = args.output
    if dest.exists():
        parser.error("Choose a new directory to keep existing projects intact.")
    dest.mkdir(parents=True)
    for key, pack in (stage_examples() if args.stage else examples()):
        folder = dest / pack["id"]
        folder.mkdir()
        pack["assets"]["preview"] = "preview.webp"
        shutil.copyfile(IMAGES / f"{key}.webp", folder / "preview.webp")
        manifest = folder / "manifest.json"
        manifest.write_text(json.dumps(pack, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(manifest)


if __name__ == "__main__":
    main()
