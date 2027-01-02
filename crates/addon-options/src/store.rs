//! Store explicit choices only. Defaults can evolve and a downgrade can
//! recover its own values. Validation and migration never write on read.
use super::{Field, Owner, Schema, Target};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeMap,
    io::Read as _,
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_BYTES: u64 = 192 * 1024;
const HISTORY: usize = 16;
static WRITER: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    target: Target,
    control: String,
    value: Value,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection(BTreeMap<String, Saved>);

impl Selection {
    pub fn get(&self, f: &Field) -> Value {
        self.0
            .get(&f.id)
            .filter(|s| Self::compatible(f, s))
            .map(|s| s.value.clone())
            .unwrap_or_else(|| f.control.initial())
    }
    pub fn overridden(&self, f: &Field) -> bool {
        self.0.get(&f.id).is_some_and(|s| Self::compatible(f, s))
    }
    fn compatible(f: &Field, s: &Saved) -> bool {
        f.target == s.target && f.control.name() == s.control && f.control.accepts(&s.value)
    }
    /// Copy compatible local picks only. Removing a local choice reveals
    /// the saved shared choice. An incompatible upgrade never applies it.
    pub fn overlay(&mut self, local: &Self, schema: &Schema) {
        for f in &schema.fields {
            if let Some(saved) = local.0.get(&f.id).filter(|s| Self::compatible(f, s)) {
                self.0.insert(f.id.clone(), saved.clone());
            }
        }
    }

    pub fn values(&self, schema: &Schema) -> BTreeMap<String, Value> {
        schema
            .fields
            .iter()
            .map(|field| (field.id.clone(), self.get(field)))
            .collect()
    }
    /// Changed fields only. An absent override explicitly restores the default.
    pub fn changes(&self, original: &Self, schema: &Schema) -> BTreeMap<String, Option<Value>> {
        schema
            .fields
            .iter()
            .filter(|f| self.0.get(&f.id) != original.0.get(&f.id))
            .map(|f| (f.id.clone(), self.overridden(f).then(|| self.get(f))))
            .collect()
    }
    pub fn set(&mut self, f: &Field, value: Option<Value>) -> Result<()> {
        if let Some(value) = value {
            ensure!(
                f.control.accepts(&value),
                "options.{}: unsupported choice",
                f.id
            );
            self.0.insert(
                f.id.clone(),
                Saved {
                    target: f.target,
                    control: f.control.name().into(),
                    value,
                },
            );
        } else {
            self.0.remove(&f.id);
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    versions: BTreeMap<u16, Selection>,
}

impl History {
    fn compatible(&self, schema: &Schema) -> Selection {
        let mut selection = self
            .versions
            .range(..=schema.version)
            .next_back()
            .map(|(_, s)| s.clone())
            .unwrap_or_default();
        selection.0.retain(|id, s| {
            schema
                .fields
                .iter()
                .any(|f| f.id == *id && Selection::compatible(f, s))
        });
        selection
    }
}

#[derive(Clone, Debug)]
pub struct Store {
    config: PathBuf,
    owner: Owner,
}

impl Store {
    pub fn new(config: &Path, owner: Owner) -> Self {
        Self {
            config: config.to_path_buf(),
            owner,
        }
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            !id.is_empty()
                && id.len() <= 256
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')),
            "options: invalid addon ID"
        );
        let subject = match self.owner {
            Owner::Pack => "packs",
            Owner::Extension => "extensions",
        };
        let relative = Path::new("addon-options").join(subject).join(format!(
            "{}.json",
            hex::encode(Sha256::digest(id.as_bytes()))
        ));
        irori_core_io::archive_guard::ensure_no_symlinks(&self.config, &relative)?;
        Ok(self.config.join(relative))
    }

    fn read(&self, path: &Path) -> Result<History> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) => ensure!(
                meta.is_file() && meta.len() <= MAX_BYTES,
                "options: expected a bounded regular file"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(History::default()),
            Err(e) => return Err(e.into()),
        };
        let file = std::fs::File::open(path)?;
        ensure!(
            file.metadata()?.is_file(),
            "options: expected a regular file"
        );
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "options: profile exceeds size limit"
        );
        let history: History =
            serde_json::from_slice(&bytes).context("options: unreadable user preferences")?;
        ensure!(
            history.versions.len() <= HISTORY,
            "options: excess version history"
        );
        Ok(history)
    }

    pub fn load(&self, id: &str, schema: &Schema) -> Result<Selection> {
        schema.validate(self.owner)?;
        Ok(self.read(&self.path(id)?)?.compatible(schema))
    }

    /// Re-read under the write lock so two open views changing different
    /// controls cannot clobber each other. None restores the author's default.
    pub fn change(
        &self,
        id: &str,
        schema: &Schema,
        key: &str,
        value: Option<Value>,
    ) -> Result<Selection> {
        self.change_many(id, schema, [(key, value)])
    }

    /// Apply just the edited fields to the latest profile, with one write.
    /// A stale draft cannot overwrite an unrelated change in another window.
    pub fn change_many<'a>(
        &self,
        id: &str,
        schema: &Schema,
        edits: impl IntoIterator<Item = (&'a str, Option<Value>)>,
    ) -> Result<Selection> {
        schema.validate(self.owner)?;
        let _lock = WRITER
            .lock()
            .map_err(|_| anyhow::anyhow!("options: writer unavailable"))?;
        let path = self.path(id)?;
        let mut history = self.read(&path)?;
        let mut next = history.compatible(schema);
        let mut changed = false;
        for (key, value) in edits {
            let field = schema
                .fields
                .iter()
                .find(|f| f.id == key)
                .context("options: unknown control")?;
            next.set(field, value)?;
            changed = true;
        }
        if !changed {
            return Ok(next);
        }
        history.versions.insert(schema.version, next.clone());
        if history.versions.len() > HISTORY
            && let Some(&oldest) = history.versions.keys().find(|&&v| v != schema.version)
        {
            history.versions.remove(&oldest);
        }
        let encoded = serde_json::to_vec(&history)?;
        ensure!(
            encoded.len() as u64 <= MAX_BYTES,
            "options: profile too large"
        );
        irori_core_io::json_store::write_bytes(&path, &encoded)?;
        Ok(next)
    }
}
