//! Offline compatibility. Validate the layout and motion independently so a
//! broken transition can never take the native controls down with it.
mod widgets;
use super::*;
use crate::surfaces::{Template, template};
use crate::{DiagnosticSeverity, PackDiagnostic, PackManifest, PackTarget};
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize as _;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub fn target(id: &str) -> PackTarget {
    if id.starts_with("screen.") || id.starts_with("overlay.") {
        PackTarget::Bigpicture
    } else {
        PackTarget::Desktop
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Compiled(pub BTreeMap<String, Prepared>);

fn issue(out: &mut Vec<PackDiagnostic>, path: &str, reason: &str) {
    out.push(PackDiagnostic {
        severity: DiagnosticSeverity::Warning,
        code: "scenes".into(),
        field_path: path.into(),
        message: reason.into(),
        contrast: None,
        fix: None,
    });
}

fn layout_v2(raw: &Value, template: Template) -> Result<std::sync::Arc<v2::PreparedV2>> {
    let doc = v2::CompositionV2::deserialize(raw)?;
    Ok(std::sync::Arc::new(doc.compile(template)?))
}

fn layout(raw: &Value, template: Template, id: &str) -> Result<(Node, BTreeSet<String>)> {
    let value = Composition::deserialize(raw)?;
    value.check_surface(id)?;
    value.expand(template)
}

fn movement(raw: &Value, template: Template, ids: &BTreeSet<String>) -> Result<motion::Motion> {
    let value = motion::Motion::deserialize(raw)?;
    value.check(template, ids)?;
    Ok(value)
}

impl Compiled {
    pub fn read(m: &PackManifest, out: &mut Vec<PackDiagnostic>) -> Self {
        let mut prepared = BTreeMap::new();
        let Some(raw) = m.extra.get("scenes") else {
            return Self::default();
        };
        let Some(scenes) = raw
            .as_object()
            .filter(|o| o.len() <= 32 && m.manifest_version == 2)
        else {
            issue(
                out,
                "scenes",
                "Use a v2 object with at most 32 scene IDs. Keeping the native screens.",
            );
            return Self::default();
        };
        for (id, raw) in scenes {
            let path = format!("scenes.{id}");
            let Some(template) = template(id).filter(|_| m.supports_surface(target(id))) else {
                issue(
                    out,
                    &path,
                    "Use an editable destination in the declared targets. Keeping the native screen.",
                );
                continue;
            };
            let Some(fields) = raw.as_object() else {
                issue(out, &path, "Use a scene object with composition or motion.");
                continue;
            };
            for name in fields.keys().filter(|k| {
                !matches!(
                    k.as_str(),
                    "composition" | "motion" | "options" | "cards" | "widgets"
                )
            }) {
                issue(
                    out,
                    &format!("{path}.{name}"),
                    "Unrecognized scene field. Update the reader or remove the optional field.",
                );
            }
            let mut ids = BTreeSet::new();
            let mut root = None;
            let mut prepared_v2 = None;
            if let Some(value) = fields.get("composition") {
                let is_v2 = value.get("version").and_then(Value::as_u64)
                    == Some(u64::from(v2::COMPOSITION_VERSION_V2));
                if is_v2 {
                    match layout_v2(value, template) {
                        Ok(compiled) => prepared_v2 = Some(compiled),
                        Err(error) => issue(
                            out,
                            &format!("{path}.composition"),
                            &format!("Using native layout. {error:#}"),
                        ),
                    }
                } else {
                    match layout(value, template, id) {
                        Ok((node, keys)) => {
                            ids = keys;
                            root = Some(node);
                        }
                        Err(error) => issue(
                            out,
                            &format!("{path}.composition"),
                            &format!("Using native layout. {error:#}"),
                        ),
                    }
                }
            }
            let motion = fields.get("motion").map(|value| {
                movement(value, template, &ids)
                    .and_then(|m| {
                        m.check_desktop(id)?;
                        m.check_targets(root.as_ref())?;
                        Ok(m)
                    })
                    .unwrap_or_else(|error| {
                        issue(
                            out,
                            &format!("{path}.motion"),
                            &format!("Using immediate changes. {error:#}"),
                        );
                        motion::Motion {
                            version: 1,
                            rules: vec![],
                        }
                    })
            });
            let options = fields
                .get("options")
                .map(|v| -> Result<_> {
                    let o = Options::deserialize(v)?;
                    o.check_for(id, template, root.as_ref())?;
                    Ok(o)
                })
                .transpose()
                .unwrap_or_else(|e| {
                    issue(
                        out,
                        &format!("{path}.options"),
                        &format!("Using original defaults. {e:#}"),
                    );
                    None
                })
                .unwrap_or_default();
            let cards = fields.get("cards").and_then(|v| {
                match templates::read(v, id).and_then(|b| {
                    templates::targets(&b, root.as_ref())?;
                    Ok(b)
                }) {
                    Ok(b) => Some(b),
                    Err(e) => {
                        issue(out, &format!("{path}.cards"), &format!("{e:#}"));
                        None
                    }
                }
            });
            let widgets = fields.get("widgets").and_then(|raw| {
                if id == "desktop.library" {
                    widgets::read(raw, &format!("{path}.widgets"), cards.as_deref(), out)
                } else {
                    issue(
                        out,
                        &format!("{path}.widgets"),
                        "Invalid desktop library widgets.",
                    );
                    None
                }
            });
            if widgets.is_some()
                || root.is_some()
                || prepared_v2.is_some()
                || motion.is_some()
                || cards.is_some()
            {
                prepared.insert(
                    id.clone(),
                    Prepared {
                        widgets,
                        cards,
                        options,
                        template,
                        root,
                        v2: prepared_v2,
                        motion,
                    },
                );
            }
        }
        Self(prepared)
    }
}

pub(crate) fn diagnose(m: &PackManifest, out: &mut Vec<PackDiagnostic>) {
    Compiled::read(m, out);
}

/// Required capabilities are scoped to the destination and reader revision.
/// Older clients already reject unknown keys in requires_features.
pub(crate) fn requirement(m: &PackManifest, key: &str) -> Option<bool> {
    let key = key.strip_prefix("scenes.")?;
    let (id, field) = key.strip_suffix(".v1")?.rsplit_once('.')?;
    let template = template(id)?;
    let raw = m.extra.get("scenes")?.as_object()?;
    if raw.len() > 32 || !m.supports_surface(target(id)) || m.manifest_version != 2 {
        return Some(false);
    }
    let scene = raw.get(id)?;
    let minimum = m.extra.get("min_irori_version")?.as_str()?;
    let minimum = semver::Version::parse(minimum).ok()?;
    if minimum > semver::Version::parse(env!("CARGO_PKG_VERSION")).ok()? {
        return Some(false);
    }
    let root = scene
        .get("composition")
        .and_then(|v| layout(v, template, id).ok());
    match field {
        "composition" => Some(root.is_some()),
        "stage" if id == "desktop.library" => Some(scene.get("widgets").is_some_and(|raw| {
            irori_settings_schema::settings::widgets::Panel::deserialize(raw)
                .is_ok_and(|panel| panel.desk.stage.is_some())
        })),
        "widgets" | "author" if id == "desktop.library" => {
            Some(scene.get("widgets").is_some_and(|raw| {
                irori_settings_schema::settings::widgets::Panel::deserialize(raw).is_ok()
            }))
        }
        "cards" => Some(scene.get("cards").is_some_and(|v| {
            templates::read(v, id)
                .is_ok_and(|b| templates::targets(&b, root.as_ref().map(|r| &r.0)).is_ok())
        })),
        "motion" => {
            let (node, ids) = root.unzip();
            let ids = ids.unwrap_or_default();
            Some(scene.get("motion").is_some_and(|v| {
                movement(v, template, &ids)
                    .and_then(|m| {
                        m.check_desktop(id)?;
                        m.check_targets(node.as_ref())
                    })
                    .is_ok()
            }))
        }
        _ => None,
    }
}

pub fn check_project(project: &Project) -> Result<()> {
    ensure!(project.len() <= 32, "limit the project to 32 screens");
    for (id, scene) in project {
        scene.prepare(id).with_context(|| format!("scenes.{id}"))?;
    }
    Ok(())
}
