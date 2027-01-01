"""Bundle a local gallery from the Studio examples and verified GPUI captures.

No network, user inventory or third-party packages. This is a presentation of
six reviewed samples, never a replacement for Irori's installer or trust root.
"""

import argparse
import hashlib
import html
import json
from pathlib import Path
import shutil
import tempfile
import zipfile

ASSETS = Path(__file__).resolve().parents[1] / "crates/packs/examples/gallery"
SAMPLES = {
    "Bolso": ("Portátil", "A capa pequena deixa espaço para jogar e consultar conquistas no topo. A Home abre com os jogos recentes."),
    "Farol": ("Alto contraste", "Título e ação em largura total, texto ampliado, foco em anel e painéis opacos. A biblioteca instalada vem primeiro."),
    "Cinema": ("Arte em destaque", "Uma faixa de arte atrás do cabeçalho deixa as informações e a mídia lado a lado nas telas largas."),
    "Compacto": ("Mais conteúdo", "Uma coluna lateral aproxima capa e ações. Nos espaços estreitos, os detalhes passam para a linha de baixo."),
    "Vitrine": ("Exploração", "Capa à direita dos dados do jogo, com conquistas e mídia em uma grade que se adapta à largura."),
    "Orion": ("Criação", "Composição feita do zero com uma camada de texto reutilizável, capa à direita e uma pausa curta no efeito de seleção."),
}
SCREENS = {
    "desktop.game": "Página do jogo", "desktop.library": "Biblioteca",
    "desktop.navigation": "Navegação", "desktop.settings": "Configurações",
    "screen.home": "Home", "screen.library": "Biblioteca na TV",
    "screen.launch": "Abertura", "overlay.menu": "Menu",
    "drawer.root": "Acesso rápido", "window.achievement": "Conquistas",
}
VIEWS = {
    1280: ("Português", "16∶10", 800), 960: ("Português", "16∶10", 600),
    1440: ("Deutsch", "16∶10", 900), 1920: ("日本語", "16∶9", 1080),
    2520: ("Português", "21∶9", 1080), 2560: ("Português", "32∶9", 720),
}


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def bounded(archive, name, size):
    matches = [entry for entry in archive.infolist() if entry.filename == name]
    require(len(matches) == 1 and matches[0].file_size <= size, f"Invalid {name}")
    return archive.read(matches[0])


def inspect(projects, name):
    slug = "community." + name.lower()
    package = projects / (slug + ".irori-pack.zip")
    receipt = projects / "review" / (slug + ".review.zip")
    require(package.stat().st_size <= 4_194_304 and receipt.stat().st_size <= 8_388_608, name)
    data = package.read_bytes()
    with zipfile.ZipFile(receipt) as packet:
        review = json.loads(bounded(packet, "review.json", 65_536))
        require(bounded(packet, "package.irori-pack.zip", len(data)) == data, name)
    with zipfile.ZipFile(package) as archive:
        require(sorted(archive.namelist()) == ["manifest.json", "preview.png"], name)
        manifest = json.loads(bounded(archive, "manifest.json", 524_288))
        preview = bounded(archive, "preview.png", 4_194_304)
    require(review["kind"] == "pack" and review["action"] == "release", name)
    require(review["id"] == slug == manifest["id"] and name == manifest["name"] == review["name"], name)
    require(review["version"] == manifest["version"] and manifest["manifest_version"] == 2, name)
    require(review["permissions"] is None and not manifest.get("permissions"), name)
    require(review["sha256"] == hashlib.sha256(data).hexdigest() and review["size_bytes"] == len(data), name)
    require(review["preview_sha256"] == hashlib.sha256(preview).hexdigest(), name)
    require(set(manifest["scenes"]) == set(SCREENS), f"{name}: destination list changed")
    require(set(manifest["targets"]) == {"desktop", "bigpicture"}, name)
    details = review["details"]
    require(details["license"] == "MIT" and not details["dependencies"], name)
    require(review["author"] == "Irori contributors" == manifest.get("author"), name)
    require(details["license"] == manifest.get("license"), name)
    return package, manifest, review


def card(projects, shots, dest, name):
    package, manifest, review = inspect(projects, name)
    category, description = SAMPLES[name]
    draft = projects / f"{name}.irori-draft"
    shutil.copyfile(package, dest / package.name)
    shutil.copyfile(draft, dest / draft.name)
    details = review["details"]
    ident = manifest["id"]
    version = html.escape(manifest["version"])
    compatibility = html.escape(details["compatibility"])
    size = package.stat().st_size
    moving = " ".join(k for k, s in manifest["scenes"].items() if s.get("motion", {}).get("rules"))
    pad = "Foco em anel" if manifest["bigpicture"].get("focus", {}).get("style") == "ring" else "Foco padrão"
    screens = " ".join(SCREENS)
    profile = "Com animações" if moving else "Sem animações do tema"
    access = "Alto contraste" if name == "Farol" else "Movimento estático" if not moving else "Movimento ajustável"
    file = f"{ident}.json"
    (dest / file).write_text(json.dumps(review, indent=2, ensure_ascii=False), encoding="utf8")
    for width in VIEWS:
        shot = shots / f"{name}-{width}.png"
        with shot.open("rb") as stream:
            header = stream.read(24)
        height = VIEWS[width][2]
        require(header.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"), shot)
        dimensions = int.from_bytes(header[16:20], "big"), int.from_bytes(header[20:24], "big")
        require(dimensions in ((width, height), (2 * width, 2 * height)), shot)
        shutil.copyfile(shot, dest / shot.name)
    return f"""<article id="{name.lower()}" data-motion="{moving}" data-pad="{pad}" data-screens="{screens}" data-name="{name}" data-access="{access}" data-profile="{profile}" data-category="{category}" data-version="{version}" data-compat="{compatibility}">
  <a class="shot" href="{name}-1280.png" aria-label="Ampliar a captura de {name}">
    <img loading="lazy" width="1280" height="800" src="{name}-1280.png" alt="Página do jogo em {name}, captura do Studio">
  </a>
  <div class="body">
    <header><h2>{name}</h2><span>{category}</span></header>
    <p>{description}</p>
    <div class="meta"><span class="scope">{profile}</span> · v{version} · {size/1024:.1f} KiB</div>
    <details><summary>O que muda ao aplicar</summary>
      <p>Desktop e Big Screen. Pode substituir cores, tipografia, cartões, navegação e cenas nas telas que você ativar. Ícones, fontes externas e mídias locais ficam de fora.</p>
      <p>Inclui {", ".join(SCREENS.values())}. Ações e permissões continuam com o Irori.</p>
      <p>Controle por botões nativos. Os atalhos do menu continuam ativos. {pad}. Requer Irori {compatibility} com suporte a cenas. Nenhuma dependência externa ou permissão adicional.</p>
      <p>{html.escape(review["author"])} · {details["license"]} · Base Aurora · {size} bytes.</p>
      <a href="{file}">Ver revisão local e SHA-256</a>
    </details>
    <div class="actions"><a class="primary" href="{package.name}" download>Salvar ZIP</a><a href="{draft.name}" download>Rascunho</a></div>
  </div>
</article>"""


def build(projects, shots, out):
    require(not out.exists(), f"Choose a new output directory: {out}")
    with tempfile.TemporaryDirectory(dir=out.parent) as parent:
        root = Path(parent) / "gallery"
        root.mkdir()
        cards = "\n".join(card(projects, shots, root, name) for name in SAMPLES)
        views = "\n".join(
            f'<option value="{w}" data-lang="{lang}" data-ratio="{ratio}">{w} × {h} · {ratio} · {lang}</option>'
            for w, (lang, ratio, h) in VIEWS.items()
        )
        screens = "\n".join(f'<option value="{key}">{label}</option>' for key, label in SCREENS.items())
        page = (ASSETS / "index.html").read_text(encoding="utf8")
        page = page.replace("<!--cards-->", cards).replace("<!--views-->", views).replace("<!--screens-->", screens)
        (root / "index.html").write_text(page, encoding="utf8")
        for asset in ("gallery.css", "filters.js", "gallery.js"):
            shutil.copyfile(ASSETS / asset, root / asset)
        root.rename(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("projects", type=Path)
    parser.add_argument("captures", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    build(args.projects, args.captures, args.output)
