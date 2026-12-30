//! Versioned desktop-only card layer. Older readers keep the native composition.
use super::*;
use anyhow::Context as _;
pub use irori_addon_options::cards::*;
use std::sync::{Arc, Mutex, Weak};
pub type Templates = Book<motion::Rule>;

pub fn validate(book: &Templates, id: &str) -> Result<()> {
    ensure!(
        matches!(id, "desktop.library" | "desktop.game"),
        "cards require a desktop library or game"
    );
    book.check(id == "desktop.game")?;
    for (key, def) in &book.definitions {
        for (field, value) in [
            ("name", &def.name),
            ("license", &def.license),
            ("credits", &def.author),
        ] {
            crate::public_text::field(field, value)
                .with_context(|| format!("definitions.{key}.{field}"))?;
        }
    }
    for (name, rule) in &book.sequences {
        ensure!(
            !name.is_empty()
                && name.len() <= 48
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            "invalid sequence name"
        );
        ensure!(
            rule.target == "card"
                && !rule.shared_cover
                && matches!(
                    rule.event,
                    motion::Event::Select | motion::Event::Switch | motion::Event::Page
                ),
            "invalid sequence {name}"
        );
        rule.check(Template::Game, 1)
            .with_context(|| format!("sequences.{name}"))?;
    }
    Ok(())
}

/// Share unchanged definitions across dev saves and theme swaps. The cache
/// retains no document, game data, file handle or running animation.
pub(super) fn read(raw: &serde_json::Value, id: &str) -> Result<Arc<Templates>> {
    let mut book = Templates::deserialize(raw)?;
    validate(&book, id)?;
    static RECENT: Mutex<Vec<Weak<Templates>>> = Mutex::new(Vec::new());
    let Ok(mut recent) = RECENT.lock() else {
        return Ok(Arc::new(book));
    };
    recent.retain(|x| x.strong_count() > 0);
    for last in recent.iter().rev().filter_map(Weak::upgrade) {
        if *last == book {
            return Ok(last);
        }
        for (k, v) in &mut book.definitions {
            if let Some(old) = last.definitions.get(k)
                && old == v
            {
                *v = old.clone();
            }
        }
    }
    let book = Arc::new(book);
    if recent.len() >= 8 {
        recent.remove(0);
    }
    recent.push(Arc::downgrade(&book));
    Ok(book)
}

pub fn slot(kind: Kind, style: Style) -> Option<Slot> {
    match kind {
        Kind::Cards => Some(if style.deck == Some(Deck::List) {
            Slot::List
        } else {
            Slot::Grid
        }),
        Kind::Widget => match style.region {
            Some(Region::Space) => None,
            Some(Region::Details) => Some(Slot::Details),
            Some(Region::Feature) => Some(Slot::Feature),
            Some(_) => Some(Slot::Shelf),
            None if style.widget.unwrap_or_default() == Widget::Playtime => Some(Slot::Game),
            None => None,
        },
        _ => None,
    }
}

pub fn pin(book: Option<&Templates>, index: usize) -> Option<&str> {
    let key = ["first", "second", "third"].get(index)?;
    book?.sections.get(*key).map(String::as_str)
}

#[cfg(test)]
mod tests;

/// A layout can only reposition existing visual regions. Filters, menus,
/// authentication and command targets are never addressable.
pub(super) fn targets(book: &Templates, root: Option<&Node>) -> Result<()> {
    for layout in &book.layouts {
        let root = root
            .filter(|n| n.board_enabled())
            .context("layouts require a library board")?;
        if let Some(orbit) = &layout.orbit {
            ensure!(
                root.find(&orbit.node).is_some_and(
                    |n| n.kind == Kind::Widget && n.style.region.is_some_and(Region::shelf)
                ),
                "orbit.node must name a shelf"
            );
        }
        if !layout.areas.is_empty() {
            for id in layout.areas.keys() {
                ensure!(
                    root.find(id)
                        .is_some_and(|n| matches!(n.kind, Kind::Cards | Kind::Widget)),
                    "invalid area {id}"
                );
            }
            let mut complete = true;
            root.visit(&mut |n, _| {
                if matches!(n.kind, Kind::Cards | Kind::Widget) && !layout.areas.contains_key(&n.id)
                {
                    complete = false;
                }
            });
            ensure!(complete, "areas must cover every board region");
        }
    }
    Ok(())
}

impl geometry::Plan<'_> {
    /// Resolve the complete normalized layout or retain the original flow.
    pub fn arrange(&mut self, layout: &stage::Layout, width: f32) -> bool {
        let height = self.height;
        let fits = self
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Cards | Kind::Widget))
            .all(|n| {
                let inset = n.style.inset.unwrap_or_default() * 2.;
                let (mw, mh) = if n.kind == Kind::Cards {
                    (16., 8.)
                } else if n.style.region == Some(Region::Space) {
                    (0., 0.)
                } else {
                    (6., 4.)
                };
                layout.areas.get(n.id).is_some_and(|&[_, _, w, h]| {
                    w * width >= mw + inset && h * height >= mh + inset
                })
            });
        for node in &mut self.nodes {
            if node.kind == Kind::Cards
                && let Some(v) = layout.view
            {
                node.style.deck = Some(match v {
                    stage::View::Grid => Deck::Grid,
                    stage::View::List => Deck::List,
                });
            }
            if fits && let Some(&[x, y, w, h]) = layout.areas.get(node.id) {
                node.rect = geometry::Rect {
                    x: x * width,
                    y: y * height,
                    width: w * width,
                    height: h * height,
                };
            }
        }
        fits
    }
}
