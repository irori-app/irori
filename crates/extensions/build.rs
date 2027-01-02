#[path = "../author_assets.rs"]
mod author_assets;

fn main() -> std::io::Result<()> {
    author_assets::embed(&[
        "src/irori.d.ts",
        "src/dx/extension-v1.schema.json",
        "src/dx/ai_context_meta.json",
    ])
}
