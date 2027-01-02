# Test editor feedback offline

From this directory, install the pinned tools once with
`bun install --frozen-lockfile --ignore-scripts`. Run `bun run check.mjs`
without a connection. This test uses the same Ajv and VS Code language
service versions as the site lockfile. They are separate from the Rust
workspace and the runtime.

Ajv checks the draft 2020-12 schema, bundled examples and invalid inputs.
The language service opens an in-memory project with a space in the path,
reads its sibling schema, suggests all three card densities and flags a
radius of 25. Returning to 24 must remove that diagnostic.

Run `cargo test -p irori-packs editor_tests` from the repository root to
also check the actual generated files, ZIP contents and overwrite guards.
A graphical editor may apply its own JSON settings. Try the
[manual walkthrough](../../examples/README.md#editing-without-a-connection)
when updating the authoring experience.
