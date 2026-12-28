//! Local catalogue coverage, profile identity and per-session schema reuse.

use std::path::PathBuf;
use std::sync::Arc;

use irori_core::Achievement;
use irori_steam_api::achievements::steam_language;

use crate::discover;
#[cfg(test)]
use crate::formats;

/// A single answer shared by the session, the game page and the overlay.
/// The identity prevents carrying unlocks across profiles or Steam app IDs.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub list: Arc<Vec<Achievement>>,
    pub partial: bool,
    pub identity: Option<String>,
}

impl From<Vec<Achievement>> for Answer {
    fn from(list: Vec<Achievement>) -> Self {
        Self {
            list: Arc::new(list),
            partial: false,
            identity: None,
        }
    }
}

fn local_answer(found: &discover::Found, schema: Option<&[Achievement]>) -> Option<Answer> {
    if !found.emulator_files && found.source != Some(discover::AppIdSource::Chosen) {
        return None;
    }
    let definitions = schema
        .filter(|s| !s.is_empty())
        .unwrap_or(&found.definitions);
    let (mut list, complete) = discover::with_catalogue(definitions.to_vec(), &found.unlocks);
    let partial = !complete || found.truncated;
    if partial {
        for a in &mut list {
            a.partial_catalogue = true;
        }
    }
    Some(Answer {
        list: Arc::new(list),
        partial,
        identity: Some(format!(
            "{}:{}",
            found.app_id,
            found.profile.as_deref().unwrap_or_default()
        )),
    })
}

pub struct FileSession {
    files: discover::Session,
    schema: Option<Vec<Achievement>>,
    language: Option<&'static str>,
}

impl FileSession {
    pub fn new(files: discover::Session) -> Self {
        Self {
            files,
            schema: None,
            language: None,
        }
    }

    pub fn confirm(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        self.read(paths, true)
    }

    pub fn set_language(&mut self, language: &str) {
        self.files.set_language(steam_language(language));
    }

    pub fn answer(&self) -> Option<Answer> {
        local_answer(self.files.found(), self.schema.as_deref())
    }

    pub fn targets(&self) -> &[discover::Target] {
        self.files.targets()
    }

    pub fn truncated(&self) -> bool {
        self.files.found().truncated
    }

    pub fn app_id(&self) -> u32 {
        self.files.found().app_id
    }

    pub fn awaiting_first_save(&self) -> bool {
        let f = self.files.found();
        f.source.is_some()
            && f.profile.is_none()
            && f.unlocks.is_empty()
            && !f.truncated
            && !f.transient_error
            && self.retry_paths().is_empty()
    }

    pub fn transient_error(&self) -> bool {
        self.files.found().transient_error
    }

    pub fn retry_paths(&self) -> Vec<PathBuf> {
        self.files.retry_paths()
    }

    pub fn refresh(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        self.read(paths, false)
    }

    pub fn expire_retries(&mut self, paths: &[PathBuf]) -> bool {
        let previous = self.files.found().app_id;
        let changed = self.files.expire_retries(paths);
        if changed && (previous != self.files.found().app_id || self.files.found().source.is_none())
        {
            self.schema = None;
            self.language = None;
        }
        changed
    }

    fn read(&mut self, paths: &[PathBuf], confirm: bool) -> Vec<PathBuf> {
        let previous = self.files.found().app_id;
        let failed = if confirm {
            self.files.confirm(paths)
        } else {
            self.files.refresh(paths)
        };
        if previous != self.files.found().app_id {
            self.schema = None;
            self.language = None;
        }
        failed
    }

    /// A missing schema is also cached for this language until the session ends.
    pub fn needs_schema(&self, language: &str) -> bool {
        let found = self.files.found();
        self.language != Some(language)
            && (found.emulator_files || found.source == Some(discover::AppIdSource::Chosen))
    }

    pub fn set_schema(&mut self, language: &'static str, schema: Option<Vec<Achievement>>) {
        self.language = Some(language);
        self.schema = schema;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_application_id_invalidates_the_cached_schema_even_in_the_same_language() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("steam_emu.ini");
        let save = root.path().join("user_stats.ini");
        std::fs::write(&config, "[Settings]\nAppId=480").unwrap();
        std::fs::write(&save, "[Achievements]\nWIN={unlocked=true}").unwrap();
        let game = discover::GameFiles {
            install_dir: root.path().to_owned(),
            windows: true,
            ..Default::default()
        };
        let files =
            discover::Session::open(&game, &discover::HostDirs::default(), "english").unwrap();
        let mut local = FileSession::new(files);
        local.set_schema(
            "english",
            Some(vec![Achievement {
                id: "OLD".into(),
                ..Default::default()
            }]),
        );
        assert!(!local.needs_schema("english"));
        assert!(local.answer().unwrap().list.iter().any(|a| a.id == "OLD"));
        std::fs::write(&config, "[Settings]\nAppId=481").unwrap();
        local.refresh(&[config]);
        assert_eq!(local.app_id(), 481);
        assert!(local.needs_schema("english"));
        assert!(local.answer().unwrap().list.iter().all(|a| a.id != "OLD"));
    }

    #[test]
    fn automatic_candidates_defer_to_the_store_until_a_save_is_recognized() {
        let mut found = discover::Found {
            app_id: 480,
            source: Some(discover::AppIdSource::File),
            ..Default::default()
        };
        let schema = vec![
            Achievement {
                id: "WIN".into(),
                ..Default::default()
            },
            Achievement {
                id: "LOCKED".into(),
                ..Default::default()
            },
        ];
        assert!(local_answer(&found, Some(&schema)).is_none());
        found.source = Some(discover::AppIdSource::Chosen);
        assert_eq!(local_answer(&found, Some(&schema)).unwrap().list.len(), 2);
        found.source = Some(discover::AppIdSource::File);
        found.emulator_files = true;
        found.unlocks.insert(
            "win".into(),
            formats::LocalUnlock {
                earned: true,
                time: 1_700_000_000,
                progress: None,
            },
        );
        let partial = local_answer(&found, None).unwrap();
        assert!(partial.partial && Achievement::partial_list(&partial.list));
        let complete = local_answer(&found, Some(&schema)).unwrap();
        assert!(!complete.partial);
        assert_eq!(complete.list.len(), 2);
        assert_eq!(complete.list[0].id, "WIN");
        assert!(complete.list[0].is_unlocked());
        assert!(!complete.list[1].is_unlocked());
    }
}
