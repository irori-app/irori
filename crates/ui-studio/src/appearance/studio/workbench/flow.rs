//! Apply one bounded sequence to the active family of screens. The host
//! keeps its normal event clocks, reduced motion and energy policy.
use super::*;
use irori_packs::surfaces::Template;
use scenes::motion::Motion;

#[derive(Clone, PartialEq)]
pub(super) enum ProjectEdit {
    Sequence(bool),
    Component(String, String),
}

pub(super) fn route(id: &str) -> bool {
    matches!(
        id,
        "desktop.game"
            | "desktop.stats"
            | "desktop.wine-prefix"
            | "desktop.emulators"
            | "desktop.downloads"
            | "desktop.library"
            | "screen.home"
            | "screen.library"
            | "screen.launch"
    )
}

pub(super) fn sequence(d: &mut Design, tv: bool, cascade: bool) -> anyhow::Result<()> {
    for (id, scene) in d.scenes_mut() {
        if !route(id) || (scenes::target(id) == PackTarget::Bigpicture) != tv {
            continue;
        }
        let doc = scene.prepare(id)?;
        let event = if doc.template == Template::Launch {
            Event::Launch
        } else {
            Event::Page
        };
        let motion = scene.motion.get_or_insert_with(|| Motion {
            version: 1,
            rules: vec![],
        });
        // Replace only page entry (or launch), never custom focus or gestures.
        motion.rules.retain(|rule| rule.event != event);
        let mut order = 0u16;
        let mut add = |target: &str, cover: bool| {
            let mut rule = Rule::preset(event, target, cascade);
            rule.shared_cover = cover;
            rule.delay_ms = if cascade && !cover {
                (order * 24).min(96)
            } else {
                0
            };
            rule.duration_ms = if cascade { 200 } else { 156 };
            order += 1;
            motion.rules.push(rule);
        };
        if let Some(root) = doc
            .root
            .as_ref()
            .filter(|_| matches!(doc.template, Template::Game | Template::Dashboard))
        {
            root.visit(&mut |node, _| {
                if doc.template.slot_events(node.kind).contains(&event) {
                    add(&node.id, node.kind == Kind::Cover);
                }
            });
        } else {
            add("surface", false);
        }
    }
    scenes::check_project(&d.scenes)?;
    d.check_options()
}

impl ProjectEdit {
    pub(super) fn apply(self, d: &Design, dest: &str, current: &str) -> anyhow::Result<Design> {
        let mut next = d.clone();
        match self {
            Self::Sequence(cascade) => sequence(
                &mut next,
                scenes::target(dest) == PackTarget::Bigpicture,
                cascade,
            )?,
            Self::Component(source, key) => shelf::copy(&mut next, &source, &key, dest, current)?,
        }
        Ok(next)
    }
}

impl Workspace {
    pub(super) fn apply_project(
        &mut self,
        op: ProjectEdit,
        session: &mut Session,
        id: &str,
    ) -> bool {
        let preview = matches!(op, ProjectEdit::Sequence(_));
        match op.apply(session.current(), id, &self.selected) {
            Ok(next) => {
                session.change(|d| *d = next);
            }
            Err(e) => {
                self.problem = Some(format!("{e:#}").into());
                return false;
            }
        }
        if preview {
            self.event = Some(if id == "screen.launch" {
                Event::Launch
            } else {
                Event::Page
            });
        }
        true
    }
}
