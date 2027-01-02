#[path = "../author_assets.rs"]
mod author_assets;

fn main() -> std::io::Result<()> {
    author_assets::embed(&["src/pack-v2.schema.json"])
}
