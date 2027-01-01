# Aurora Unified (Desktop and Big Screen showcase)

Reference code-authored theme demonstrating all five `composition.version: 2` surfaces (`desktop.library`, `desktop.game`, `screen.home`, `screen.library`, `screen.launch`) in a single TypeScript project without Node.js or `node_modules`.

## Validate, preview, and build

From the repository root with `irori` and `irori-ext-host` built:

```sh
irori pack check crates/packs/examples/aurora-unified --hub
irori pack build crates/packs/examples/aurora-unified --output /tmp/aurora-unified.irori-pack.zip
irori --pack-dev crates/packs/examples/aurora-unified
```

The built `.irori-pack.zip` contains only the compiled declarative `manifest.json` (zero `.ts`, `.d.ts`, or `tsconfig.json` files).
