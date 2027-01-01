//! Explain optional desktop fallbacks at the field that caused them.
use super::{PackDiagnostic, Value, issue, templates};
use crate::desktop::Evaluate as _;
use irori_settings_schema::settings::widgets::*;
use serde::Deserialize as _;

fn location(raw: &Value) -> String {
    if let Some(tiles) = raw.get("tiles").and_then(Value::as_array) {
        if tiles.len() > LIMIT {
            return format!(".tiles (maximum {LIMIT})");
        }
        for (i, t) in tiles.iter().enumerate() {
            if let Some(parts) = t.get("parts").and_then(Value::as_array) {
                for (j, p) in parts.iter().enumerate() {
                    if Part::deserialize(p).is_err() {
                        return format!(".tiles[{i}].parts[{j}]");
                    }
                }
            }
            if !Tile::deserialize(t).is_ok_and(|v| v.valid()) {
                return format!(".tiles[{i}]");
            }
        }
    }
    if raw
        .get("desk")
        .is_some_and(|v| !Desk::deserialize(v).is_ok_and(|v| v.valid()))
    {
        return ".desk".into();
    }
    String::new()
}
pub(super) fn read(
    raw: &Value,
    path: &str,
    book: Option<&templates::Templates>,
    out: &mut Vec<PackDiagnostic>,
) -> Option<std::sync::Arc<Panel>> {
    let mut panel = match Panel::deserialize(raw) {
        Ok(p) => p,
        Err(err) => {
            issue(
                out,
                &format!("{path}{}", location(raw)),
                &format!("{err}. Ignoring this panel and its search settings."),
            );
            return None;
        }
    };
    if panel.base.take().is_some() {
        issue(
            out,
            path,
            "Personal inheritance metadata ignored in a theme.",
        )
    }
    let kit = panel.desk.kit.as_deref();
    let known = |name: &str| book.is_some_and(|b| b.definitions.contains_key(name));
    if let Some(k) = kit {
        for (id, name) in &k.components {
            if !known(name) {
                issue(
                    out,
                    &format!("{path}.desk.kit.components.{id}"),
                    "Missing card recipe. Using the destination default.",
                )
            }
        }
    }
    for (i, t) in panel.tiles.iter().enumerate() {
        for (j, p) in t.parts.iter().enumerate() {
            let key = format!("{path}.tiles[{i}].parts[{j}]");
            let mut warn = |field: &str, msg: &str| issue(out, &format!("{key}.{field}"), msg);
            if p.source == Source::Rediscover {
                if !matches!(
                    p.value.as_str(),
                    "" | "30" | "90" | "180" | "near" | "paused" | "new"
                ) {
                    warn(
                        "value",
                        "Unknown period. Legacy rediscover uses 90 days. Use binding.query.all.idle_days on a shelf for custom periods.",
                    );
                }
                if matches!(p.filter, Filter::Store | Filter::Category) {
                    warn(
                        "filter",
                        "This filter reuses the rediscover mode as its key. Use binding.query instead.",
                    );
                }
            }
            if p.source == Source::Decor
                && p.value
                    .split('{')
                    .skip(1)
                    .filter_map(|v| v.split_once('}'))
                    .any(|(k, _)| !matches!(k, "time" | "date" | "game"))
            {
                warn(
                    "value",
                    "Decor supports {time}, {date} and {game}. Other placeholders stay literal. Use binding.format for game fields.",
                )
            }
            if p.source == Source::Selection
                && t.layout.zone == Zone::Sidebar
                && !p.binding.as_deref().is_some_and(|b| b.follow)
            {
                warn(
                    "source",
                    "Sidebar has no library selection. Use a local selection with binding.follow.",
                )
            }
            if p.source == Source::Media
                && p.binding.as_deref().is_none_or(|b| b.png.is_empty())
                && !(p.value.len() == 16 && p.value.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                warn(
                    "value",
                    "Media needs a local key or binding.png. File names cannot be resolved.",
                )
            }
            if matches!(p.source, Source::Clock | Source::Text | Source::Decor)
                && p.filter != Filter::All
            {
                warn("filter", "This source ignores the filter.")
            }
            let Some(b) = p.binding.as_deref() else {
                continue;
            };
            if !b.template.is_empty() && !known(&b.template) {
                warn(
                    "binding.template",
                    "Missing library card. Showing the native item.",
                )
            }
            if !b.style.is_empty() && !kit.is_some_and(|k| k.styles.contains_key(&b.style)) {
                warn("binding.style", "Unknown style. Using local settings.")
            }
            if !b.label.is_empty() && !kit.is_some_and(|k| k.labels.contains_key(&b.label)) {
                warn("binding.label", "Unknown label. Using the title.")
            }
            if !b.png.is_empty()
                && (p.source != Source::Media || super::super::widget_png(&b.png).is_none())
            {
                warn(
                    "binding.png",
                    "Expected a base64 PNG on media, up to 512 x 512 and 9 KiB.",
                )
            }
            if let Some(q) = &b.query {
                if !q.resolved(kit) {
                    warn(
                        "binding.query",
                        "Unknown parameter or invalid achievements interval. No results.",
                    )
                }
                if !matches!(
                    p.source,
                    Source::Shelf
                        | Source::Count
                        | Source::Playtime
                        | Source::Slideshow
                        | Source::Extension
                ) {
                    warn(
                        "binding.query",
                        "Use a shelf, count, playtime, extension or slideshow for queries.",
                    )
                }
            }
            if !b.mount.is_empty() && (j > 0 || !matches!(t.layout.zone, Zone::Top | Zone::Game)) {
                warn(
                    "binding.mount",
                    "Only the first part may mount a top or game tile.",
                )
            }
        }
    }
    Some(std::sync::Arc::new(panel))
}

#[cfg(test)]
mod tests;
