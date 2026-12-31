//! Apply one bounded sequence to the active family of screens. The host
//! keeps its normal event clocks, reduced motion and energy policy.
use super::*;
pub(super) use irori_packs::share::studio::editions::{route, sequence};

#[derive(Clone, PartialEq)]
pub(super) enum ProjectEdit {
    Sequence(bool),
    Component(String, String),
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
