//! Three-way merge for opt-in desktop packs. Old anonymous panels stay independent.
use super::*;
use std::sync::Arc;

macro_rules! inherit {
    ($result:ident,$old:ident,$upstream:ident,$($field:ident),+) => {
        $(if $result.$field==$old.$field {$result.$field=$upstream.$field.clone();})+
    }
}
fn tile(local: &Tile, old: &Tile, new: &Tile) -> Tile {
    if local == old {
        return new.clone();
    }
    let mut t = local.clone();
    inherit!(t, old, new, span, finish);
    let (s, b, n) = (&mut t.layout, &old.layout, &new.layout);
    inherit!(
        s, b, n, image, zone, page, folder, cell, height, locked, frame, fit, motion
    );
    if t.parts == old.parts {
        t.parts = new.parts.clone()
    } else if t.parts.len() == old.parts.len() && old.parts.len() == new.parts.len() {
        for ((p, b), n) in t.parts.iter_mut().zip(&old.parts).zip(&new.parts) {
            inherit!(p, b, n, source, filter, value, title, hide_empty, binding);
        }
    }
    t
}
pub trait Inheritance: Sized {
    fn inheritable(&self) -> bool;
    fn resolve(local: Option<&Arc<Self>>, theme: Option<&Arc<Self>>) -> Option<Arc<Self>>;
}
impl Inheritance for Panel {
    fn inheritable(&self) -> bool {
        self.desk.kit.is_some()
            && !self.tiles.is_empty()
            && self.tiles.iter().all(|t| !t.id.is_empty())
    }
    fn resolve(local: Option<&Arc<Self>>, theme: Option<&Arc<Self>>) -> Option<Arc<Self>> {
        let Some(personal) = local else {
            return theme.cloned();
        };
        let Some(base) = personal.base.as_deref() else {
            return Some(personal.clone());
        };
        let next = theme?;
        let Some(key) = base.desk.kit.as_deref() else {
            return Some(personal.clone());
        };
        if !next.inheritable()
            || next
                .desk
                .kit
                .as_deref()
                .is_none_or(|k| k.namespace != key.namespace)
        {
            return Some(next.clone());
        }
        let mut result = personal.as_ref().clone();
        result.base = None;
        inherit!(result, base, next, rows);
        let (a, b, c) = (&mut result.desk, &base.desk, &next.desk);
        inherit!(a, b, c, stage, shelf, grid, vertical, pages, frames, kit);
        let (a, b, c) = (&mut a.search, &b.search, &c.search);
        inherit!(
            a, b, c, trigger, look, anchor, width, height, results, lines, preview, outline, clear
        );
        let (a, b, c) = (
            &mut result.desk.images,
            &base.desk.images,
            &next.desk.images,
        );
        inherit!(a, b, c, source, size, transparent, cover_fallback, title);
        for k in b.slots.keys().chain(c.slots.keys()) {
            if a.slots.get(k) == b.slots.get(k) {
                if let Some(v) = c.slots.get(k) {
                    if a.slots.contains_key(k) || a.slots.len() < 32 {
                        a.slots.insert(k.clone(), *v);
                    }
                } else {
                    a.slots.remove(k);
                }
            }
        }
        result.tiles.clear();
        for t in &personal.tiles {
            if let Some(old) = base.tiles.iter().find(|o| o.id == t.id) {
                if let Some(new) = next.tiles.iter().find(|n| n.id == t.id) {
                    result.tiles.push(tile(t, old, new))
                } else if t != old {
                    result.tiles.push(t.clone())
                }
            } else {
                result.tiles.push(t.clone())
            }
        }
        for t in &next.tiles {
            if result.tiles.len() < LIMIT
                && !base
                    .tiles
                    .iter()
                    .chain(&personal.tiles)
                    .any(|o| o.id == t.id)
            {
                result.tiles.push(t.clone());
            }
        }
        Some(Arc::new(result))
    }
}
