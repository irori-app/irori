//! Exercise the actual review, helper, trust store, settings and install path.
//! Use a fresh process with the rehearsal root compiled in. No network or
//! mutations of a developer profile, including on test failure.
use super::*;
use crate::state::catalog_state::CatalogState;
use irori_core::Paths;
use irori_packs::{AddonKind, InstalledAddonRef};
use irori_services::Backend;
use std::path::PathBuf;

const ID: &str = "irori.backlog";

struct Pilot {
    dir: PathBuf,
    state: PathBuf,
    b: Backend,
    store: Arc<ConsentStore>,
}

impl Pilot {
    fn open(dir: PathBuf, root: &Path) -> Self {
        assert!(irori_packs::catalog::rehearsal_enabled());
        assert!(
            Paths::init(Paths::under(root)),
            "run the pilot in its own test process"
        );
        let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
        let store = ops::consent_store(&b);
        Self {
            dir,
            state: Paths::get().state_dir(),
            b,
            store,
        }
    }

    fn index(&self, stage: &str) -> Arc<VerifiedCatalog> {
        let now = now_unix_secs();
        let folder = self.dir.join(stage).join("v1");
        let mut trust = open_trust_store(&self.state, None).unwrap();
        if stage == "09-rotation" {
            trust
                .apply_root_rotation_bytes(&std::fs::read(folder.join("root.json")).unwrap(), now)
                .unwrap();
        }
        let bytes = std::fs::read(folder.join("catalog.json")).unwrap();
        let v = trust.verify_and_record_catalog_bytes(&bytes, now).unwrap();
        let (cached, stale) = trust.cached_catalog(now).unwrap().unwrap();
        assert!(!stale);
        assert_eq!(cached.payload.seq, v.payload.seq);
        eprintln!("{stage} verified, {} offers", v.payload.packs.len());
        Arc::new(v)
    }

    fn review(&self, stage: &str, v: &Arc<VerifiedCatalog>, id: &str) -> Review {
        let entry = v.payload.find_pack(id).unwrap().clone();
        let name = entry.download_url.rsplit('/').next().unwrap();
        let archive = self.dir.join(stage).join("v1/packages").join(name);
        let checked = irori_extensions::validate_extension_zip(&archive, true).unwrap();
        assert!(checked.is_ok(), "{checked:?}");
        assert_eq!(checked.ext_id.as_deref(), Some(id));
        let bytes = std::fs::read(archive).unwrap();
        let proof = TrialApproval {
            catalog: Arc::clone(v),
            entry,
            root: None,
        };
        let now = now_unix_secs();
        assert!(
            Review::prepare(
                proof.clone(),
                bytes.get(..bytes.len() / 2).unwrap().to_vec(),
                &self.store,
                &self.state,
                now
            )
            .is_err()
        );
        Review::prepare(proof, bytes, &self.store, &self.state, now).unwrap()
    }

    fn install(&self, review: Review) {
        let hash = review.approval.entry.sha256.clone();
        let checked = review
            .reopen(&self.store, &self.state, now_unix_secs())
            .unwrap();
        let grant = self
            .b
            .runtime()
            .block_on(ops::install_candidate(
                checked.candidate,
                self.b.clone(),
                None,
                Some(hash.clone()),
            ))
            .unwrap();
        assert_eq!(grant.catalog_zip_sha256.as_deref(), Some(hash.as_str()));
        self.store
            .verify_installed_before_spawn(&grant.ext_id)
            .unwrap();
        eprintln!(
            "installed {} {} from reviewed bytes",
            grant.ext_id, grant.version
        );
    }

    fn enabled(&self) -> bool {
        self.b
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|s| s == ID)
    }

    fn toggle(&self, enabled: bool) {
        self.b
            .runtime()
            .block_on(ops::toggle_extension(
                ID.into(),
                enabled,
                false,
                self.b.clone(),
                None,
            ))
            .unwrap();
        assert_eq!(self.enabled(), enabled);
    }
}

fn installed(version: &str) -> InstalledAddonRef {
    InstalledAddonRef {
        kind: AddonKind::Extension,
        id: ID.to_owned(),
        version: version.to_owned(),
    }
}

#[test]
#[ignore = "run explicitly against the signed test repository with irori-ext-host"]
fn signed_backlog_lifecycle() {
    let root = tempfile::tempdir().unwrap();
    let folder = std::env::var_os("IRORI_PILOT_DIR").expect("set IRORI_PILOT_DIR");
    let p = Pilot::open(folder.into(), root.path());
    let v = p.index("01-initial");
    let mut ui = CatalogState::default();
    ui.apply_verified_catalog(&v, None, &[]);
    ui.query = "jogos que nunca joguei".into();
    assert_eq!(ui.visible_entries_for_locale("pt_BR").len(), 1);
    let preview = p.review("01-initial", &v, ID);
    assert!(
        !preview
            .run_fixture(&p.store, &p.state, now_unix_secs())
            .unwrap()
            .is_empty()
    );
    drop(preview);
    assert!(p.store.read_grant(ID).unwrap().is_none());
    assert!(!p.store.layout().bundle_dir(ID).exists());
    p.install(p.review("01-initial", &v, ID));
    p.toggle(false);
    let marker = p
        .store
        .layout()
        .extensions_config_dir()
        .join("r49-settings");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, b"preserved").unwrap();

    let v = p.index("02-update");
    ui.apply_verified_catalog(&v, None, &[installed("1.0.0")]);
    assert_eq!(ui.update_count(), 1);
    let old = p.review("02-update", &v, ID);
    assert_eq!(old.report.version, "1.0.1");
    let v = p.index("03-reordered");
    assert!(old.reopen(&p.store, &p.state, now_unix_secs()).is_err());
    let update = p.review("03-reordered", &v, ID);
    assert_eq!(update.report.version, "1.0.1");
    p.install(update);
    assert!(!p.enabled());

    let v = p.index("04-permission");
    let declined = p.review("04-permission", &v, ID);
    assert!(declined.report.diff.as_ref().unwrap().is_escalation());
    drop(declined);
    let grant = p.store.read_grant(ID).unwrap().unwrap();
    assert_eq!(grant.version, "1.0.1");
    assert!(!grant.granted_permissions.kv);
    assert!(!p.enabled());
    p.toggle(true);
    let v = p.index("05-advisory");
    ui.apply_verified_catalog(&v, None, &[installed("1.0.1")]);
    assert_eq!(ui.revocations.len(), 1);
    assert!(
        !p.b.runtime()
            .block_on(ops::enforce_revocations(
                &p.b,
                &[installed("1.0.1")],
                &v.payload.revoked
            ))
            .unwrap()
    );
    p.store.verify_installed_before_spawn(ID).unwrap();
    let v = p.index("06-revoked");
    assert!(
        p.b.runtime()
            .block_on(ops::enforce_revocations(
                &p.b,
                &[installed("1.0.1")],
                &v.payload.revoked
            ))
            .unwrap()
    );
    assert!(!p.enabled());
    let reopened = ConsentStore::new(irori_extensions::ExtensionStorageLayout::from_paths(
        Paths::get(),
    ));
    assert!(reopened.verify_installed_before_spawn(ID).is_err());
    let v = p.index("07-recovery");
    let reviewed = p.review("07-recovery", &v, ID);
    assert!(reopened.verify_installed_before_spawn(ID).is_err());
    p.install(reviewed);
    assert!(!p.enabled());
    assert_eq!(std::fs::read(&marker).unwrap(), b"preserved");
    p.toggle(true);

    let v = p.index("08-full");
    for id in [
        "irori.pulse",
        "irori.bridge",
        "irori.insights",
        "irori.community",
        "example.shelf",
    ] {
        p.install(p.review("08-full", &v, id));
    }
    assert_eq!(p.index("09-rotation").payload.packs.len(), 6);
    assert_eq!(
        p.b.runtime()
            .block_on(ops::load_snapshot(p.b.clone()))
            .extensions
            .len(),
        6
    );
}

#[test]
#[ignore = "run in an isolated process with the original R48 example directories"]
fn local_gallery_migration_requires_review() {
    let profile = tempfile::tempdir().unwrap();
    let p = Pilot::open(
        std::env::var_os("IRORI_PILOT_DIR").unwrap().into(),
        profile.path(),
    );
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/official");
    let source = std::env::var_os("IRORI_R48_OFFICIAL")
        .map(PathBuf::from)
        .unwrap_or(examples);
    let mut installed_items = Vec::new();
    for slug in ["backlog", "pulse", "bridge", "insights", "community"] {
        let dir = source.join(slug);
        let staged =
            p.b.runtime()
                .block_on(ops::inspect_extension_source(dir, p.b.clone()))
                .unwrap();
        let grant =
            p.b.runtime()
                .block_on(ops::approve_and_install_extension(
                    staged,
                    p.b.clone(),
                    None,
                ))
                .unwrap();
        assert_eq!(grant.ext_id, format!("irori.{slug}"));
        assert!(grant.catalog_zip_sha256.is_none());
        installed_items.push(InstalledAddonRef {
            kind: AddonKind::Extension,
            id: grant.ext_id,
            version: grant.version,
        });
    }
    p.toggle(false);
    let host = "https://api.github.com";
    p.store.revoke_host("irori.community", host).unwrap();
    let index = p.index("08-full");
    let mut state = CatalogState::default();
    state.apply_verified_catalog(&index, None, &installed_items);
    assert_eq!(state.update_count(), 1);
    let declined = p.review("08-full", &index, ID);
    assert!(
        declined
            .previous
            .as_ref()
            .unwrap()
            .catalog_zip_sha256
            .is_none()
    );
    drop(declined);
    assert!(!p.enabled());
    for item in &installed_items {
        let grant = p.store.read_grant(&item.id).unwrap().unwrap();
        assert_eq!(grant.version, item.version);
        assert!(grant.catalog_zip_sha256.is_none());
        p.store.verify_installed_before_spawn(&item.id).unwrap();
    }
    p.install(p.review("08-full", &index, ID));
    assert!(!p.enabled());
    assert_eq!(p.store.read_grant(ID).unwrap().unwrap().version, "1.0.3");
    assert!(
        p.store
            .read_grant("irori.community")
            .unwrap()
            .unwrap()
            .is_host_revoked(host)
    );
    assert_eq!(
        p.b.runtime()
            .block_on(ops::load_snapshot(p.b.clone()))
            .extensions
            .len(),
        5
    );
}

#[test]
#[ignore = "requires the isolated rehearsal build and a signed local index"]
fn deep_link_uses_authenticated_release_without_installing() {
    let profile = tempfile::tempdir().unwrap();
    let p = Pilot::open(PathBuf::new(), profile.path());
    for _ in 0..2 {
        let (index, changed) =
            p.b.runtime()
                .block_on(crate::addon_modal::catalog_for_link(&p.b))
                .unwrap();
        assert!(!changed);
        let index = index.unwrap();
        let item = index.payload.find_pack(ID).unwrap();
        assert_eq!(item.version, "1.0.1");
        assert_eq!(item.kind, AddonKind::Extension);
        assert!(p.store.read_grant(ID).unwrap().is_none());
        assert!(!p.store.layout().bundle_dir(ID).exists());
    }
}
