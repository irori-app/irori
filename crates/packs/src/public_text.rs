//! Check obvious disclosures at public package and submission boundaries.
//! This bounded check is advisory about content it cannot see (e.g. images).
//! Errors carry field coordinates, never the suspected text.
use crate::{PackManifest, scenes::Composition, surfaces::valid_id};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub field: &'static str,
    pub screen: Option<String>,
    pub block: Option<String>,
    pub component: Option<String>,
}
impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for id in [&self.screen, &self.component, &self.block]
            .into_iter()
            .flatten()
        {
            write!(f, "{id}.")?;
        }
        write!(
            f,
            "{} may contain private data. Replace local paths, account IDs and credentials with public text.",
            self.field
        )
    }
}
impl std::error::Error for Finding {}

fn sensitive(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    let s = lower.as_str();
    if [
        "file://",
        ":\\users\\",
        ":/users/",
        "$home/",
        "%userprofile%",
        "-----begin private key",
        "-----begin openssh private key",
        "authorization: bearer ",
        "authorization: basic ",
    ]
    .iter()
    .any(|token| s.contains(token))
    {
        return true;
    }
    if s.split_once("bearer ").is_some_and(|(_, rest)| {
        rest.split_whitespace()
            .next()
            .is_some_and(|t| t.len() >= 16 && t.bytes().any(|b| b.is_ascii_digit()))
    }) {
        return true;
    }
    let words = s.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '(' | ')' | ',' | ';' | '=' | '<' | '>' | '[' | ']'
            )
    });
    for word in words {
        if ["/home/", "/users/", "/root/", "/run/user/", "~/", "/tmp/"]
            .iter()
            .any(|prefix| word.starts_with(prefix))
            || (word.len() == 17
                && word.starts_with("7656119")
                && word.bytes().all(|c| c.is_ascii_digit()))
        {
            return true;
        }
    }
    s.split(['?', '&', ',', ';', '\n']).any(|pair| {
        pair.split_once(['=', ':']).is_some_and(|(name, value)| {
            !value.trim().is_empty()
                && matches!(
                    name.split_whitespace()
                        .next_back()
                        .unwrap_or("")
                        .trim_matches('"'),
                    "access_token"
                        | "refresh_token"
                        | "password"
                        | "passwd"
                        | "api_key"
                        | "apikey"
                        | "steamid"
                        | "account_id"
                        | "token"
                        | "client_secret"
                )
        })
    })
}

fn check(field: &'static str, value: &str) -> std::result::Result<(), Finding> {
    if sensitive(value) {
        return Err(Finding {
            field,
            screen: None,
            block: None,
            component: None,
        });
    }
    Ok(())
}

pub fn field(field: &'static str, value: &str) -> Result<()> {
    Ok(check(field, value)?)
}

fn id(raw: &str) -> Option<String> {
    (valid_id(raw) && !sensitive(raw)).then(|| raw.to_owned())
}

fn node(n: &Value) -> std::result::Result<(), Finding> {
    if let Some(text) = n.get("caption").and_then(Value::as_str) {
        check("caption", text).map_err(|mut issue| {
            issue.block = n.get("id").and_then(Value::as_str).and_then(id);
            issue
        })?;
    }
    if let Some(children) = n.get("children").and_then(Value::as_array) {
        for child in children {
            node(child)?;
        }
    }
    Ok(())
}

fn composition(raw: &Value) -> std::result::Result<(), Finding> {
    if let Some(root) = raw.get("root") {
        node(root)?;
    }
    if let Some(map) = raw.get("components").and_then(Value::as_object) {
        for (key, c) in map {
            let link = |mut issue: Finding| {
                issue.component = id(key);
                issue
            };
            for name in ["name", "credits", "license"] {
                if let Some(value) = c.get(name).and_then(Value::as_str) {
                    check(name, value).map_err(link)?;
                }
            }
            if let Some(root) = c.get("root") {
                node(root).map_err(link)?;
            }
        }
    }
    Ok(())
}

fn values(name: &'static str, raw: &Value) -> Result<()> {
    match raw {
        Value::String(s) => field(name, s)?,
        Value::Array(a) => {
            for value in a {
                values(name, value)?;
            }
        }
        Value::Object(o) => {
            for value in o.values() {
                values(name, value)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn manifest(m: &PackManifest) -> Result<()> {
    for (key, value) in [
        ("name", &m.name),
        ("description", &m.description),
        ("author", &m.author),
        ("license", &m.license),
    ] {
        field(key, value)?;
    }
    if let Some(scenes) = m.extra.get("scenes").and_then(Value::as_object) {
        for (screen, scene) in scenes {
            if let Some(w) = scene.get("widgets") {
                values("widgets", w)?;
            }
            if let Some(doc) = scene.get("composition") {
                composition(doc).map_err(|mut issue| {
                    issue.screen = id(screen);
                    issue
                })?;
            }
        }
    }
    if let Some(v) = m.extra.get("asset_credits") {
        values("asset_credits", v)?;
    }
    if let Some(options) = &m.options {
        values("options", &serde_json::to_value(options)?)?;
    }
    Ok(())
}

impl Finding {
    /// The authored instance is selectable even if the expanded child is hidden.
    pub fn anchor(&self, doc: &Composition) -> String {
        if let Some(key) = &self.component {
            let mut first = None;
            doc.root.visit(&mut |n, _| {
                if first.is_none() && n.component.as_ref() == Some(key) {
                    first = Some(n.id.clone());
                }
            });
            first.unwrap_or_else(|| doc.root.id.clone())
        } else {
            self.block.clone().unwrap_or_else(|| doc.root.id.clone())
        }
    }

    pub(crate) fn replace(&self, doc: &mut Composition, replacement: String) -> Result<()> {
        field(self.field, &replacement)?;
        let node = self.block.as_deref();
        let target = if let Some(key) = &self.component {
            let component = doc.components.get_mut(key).context("missing component")?;
            component.version = component
                .version
                .checked_add(1)
                .context("component version limit")?;
            match self.field {
                "name" => Some(&mut component.name),
                "credits" => Some(&mut component.credits),
                "license" => Some(&mut component.license),
                "caption" => component
                    .root
                    .find_mut(node.unwrap_or_default())
                    .and_then(|n| n.caption.as_mut()),
                _ => None,
            }
        } else {
            doc.root
                .find_mut(node.unwrap_or_default())
                .and_then(|n| n.caption.as_mut())
        }
        .context("missing review field")?;
        ensure!(
            sensitive(target) && !replacement.trim().is_empty(),
            "enter a public replacement"
        );
        *target = replacement;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
