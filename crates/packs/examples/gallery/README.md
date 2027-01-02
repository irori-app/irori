# Local theme gallery

Keep screenshots separate from the installable archives. On a machine with the Studio, open each saved draft in Layout, select Cover, set zoom to 100% and capture the game page. Repeat after installing its matching ZIP in a fresh profile and reopening the design. Use fictional games and no personal overlays. Compare the two states before copying the second capture into an empty folder.

| File suffix | Language | Target | Text size |
| --- | --- | --- | --- |
| 960 | pt_BR | 960 × 600 | 16 px |
| 1280 | pt_BR | 1280 × 800 | 16 px |
| 1440 | de | 1440 × 900 | 24 px |
| 1920 | ja | 1920 × 1080 | 32 px |
| 2520 | pt_BR | 2520 × 1080 | 16 px |
| 2560 | pt_BR | 2560 × 720 | 16 px |

Use PNG files named after each draft and width, such as `Farol-1280.png`. The 1280 thumbnail assumes a centered Studio on that viewport. The link always opens the whole screenshot. Use the [project generator](../README.md#six-offline-projects-and-local-review) first. From the repository root, supply its output, the 36 captures and a new destination.

```sh
python3 scripts/build_theme_gallery.py "$out/projects" "$out/captures" "$out/gallery"
python3 scripts/test_build_theme_gallery.py
bun crates/packs/examples/gallery/filters.test.cjs
```

Open `index.html` from the generated directory. No network or server is required. At 360, 720 and 1280 px verify wrapping, keyboard navigation, clear filters, an impossible combination of language and aspect ratio, and the two download links per theme. Turn off JavaScript and confirm that all six cards, review files, primary captures and downloads remain available. The effect filter describes authored rules on the selected screen. Measure power use separately.

The builder accepts the six known examples only. It checks the exact package bytes, hash, preview hash, screen set, credit, license, dependency and permission declarations against the local packets. Matching a local receipt establishes consistency, not the identity of an external publisher.
