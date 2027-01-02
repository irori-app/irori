# gpui-pre-apple, patched

reviewed: 2027-01-02

This Metal backend uses the sources and normalized manifest from the crates.io
release of `gpui-pre-apple` 0.3.9 (Zed snapshot `93d7456`, Apache-2.0,
`LICENSE-APACHE`). The root manifest selects it through `[patch.crates-io]`.

### Shared shader bindings

`build.rs` generates Metal bindings from the adjacent patched `gpui-pre` crate.
This replaces the copy of the GPUI source files in the published archive.
Keep the two crates on matching versions and recheck the layout on upgrades.
Remove this fork when upstream supports transformed circular images.

### Circular images

The polychrome sprite shader decodes the reserved word from
`Img::circle_transform` only for transformed images. It rotates the texture
coordinates in the vertex stage and clips the tilted circle in the fragment
stage. Half-texel clamping keeps samples inside the sprite's atlas tile.
Keep this mapping in sync with the other two renderers on upgrades.
