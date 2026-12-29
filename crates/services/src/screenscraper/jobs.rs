use super::*;
use irori_core::json_store;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Candidate {
    pub id: u64,
    pub title: String,
    pub system: Option<u32>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Review {
    pub game: GameId,
    pub candidates: Vec<Candidate>,
    pub options: ScrapeOptions,
}

fn path() -> PathBuf {
    Paths::get().config.join("rom-media-queue.json")
}
impl State {
    pub(crate) fn load(isolated: bool) -> Self {
        let state = Self::default();
        if !isolated {
            *state.queue.lock() = json_store::read_or_default(&path());
        }
        state
    }
}

impl Backend {
    pub(crate) fn skip_media(&self, key: &str) -> bool {
        self.screenscraper.queue.lock().skipped.contains(key)
    }

    pub(super) fn media_changed(&self) {
        self.screenscraper.wake.notify_one();
        if !self.isolated {
            let b = self.clone();
            self.spawn_blocking(move || {
                let _guard = b.screenscraper.writer.lock();
                let state = b.screenscraper.queue.lock().clone();
                if let Err(e) = json_store::write(&path(), &state) {
                    tracing::warn!("Saving media queue: {e}")
                }
            });
        }
        self.bus
            .emit(irori_core::Event::LibraryUpdated(self.library().revision));
    }
    pub(super) fn start_rom_sync(&self) {
        if self.isolated {
            return;
        }
        let all = !self.screenscraper.queue.lock().connected_once;
        let ids = if all && self.settings.app().screenscraper.auto_scrape_new_roms {
            self.media_eligible()
        } else {
            vec![]
        };
        self.schedule_media(ids, self.screenscraper_options(), false);
    }
    pub(super) fn schedule_media(&self, mut ids: Vec<GameId>, opts: ScrapeOptions, manual: bool) {
        let mut q = self.screenscraper.queue.lock();
        if !manual {
            q.connected_once = true;
            q.recent.clear();
            ids.retain(|id| {
                id.runner == Runner::Emulation
                    && !q.skipped.contains(&id.key())
                    && !q.reviews.iter().any(|r| r.game == *id)
            });
        } else {
            for id in &ids {
                q.skipped.remove(&id.key());
            }
            q.failed.retain(|(id, _)| !ids.contains(id));
            q.reviews.retain(|r| !ids.contains(&r.game));
        }
        let (added, spawn) = q.enqueue(ids, opts, manual);
        if spawn {
            let cancel = CancellationToken::new();
            *self.screenscraper.cancel.lock() = Some(cancel.clone());
            self.screenscraper.set_progress(ScrapeProgress {
                active: true,
                paused: q.paused,
                quota_reached: q.quota,
                needs_login: q.login_required,
                total: q.in_batch.len(),
                done: q.in_batch.len().saturating_sub(q.items.len()),
            });
            drop(self.spawn(runner::run_batch(self.clone(), cancel)));
        } else if added > 0 {
            self.screenscraper.update_progress(|p| p.total += added);
        }
        drop(q);
        self.media_changed();
    }
}

pub(super) fn candidates(records: &[irori_extras::screenscraper::GameRecord]) -> Vec<Candidate> {
    records
        .iter()
        .filter_map(|g| {
            Some(Candidate {
                id: g.id?,
                title: g.name.clone()?,
                system: g.system,
            })
        })
        .collect()
}
pub(super) async fn credentials() -> Result<UserCredentials, ScrapeError> {
    irori_core::task::spawn_blocking(|| irori_secrets::load::<UserCredentials>(&credentials_file()))
        .await
        .ok()
        .flatten()
        .ok_or(ScrapeError::Unauthorized)
}

#[test]
fn screenscraper_restart_preserves_jobs_and_exclusions() {
    let mut q = BatchQueue::default();
    let id = GameId::new(Runner::Emulation, "a");
    q.skipped.insert("emulation:b".into());
    q.paused = true;
    q.enqueue(
        vec![id.clone(), id.clone()],
        ScrapeOptions::default(),
        false,
    );
    q.enqueue(
        vec![id],
        ScrapeOptions {
            videos: true,
            ..Default::default()
        },
        true,
    );
    let restored: BatchQueue = serde_json::from_slice(&serde_json::to_vec(&q).unwrap()).unwrap();
    assert_eq!(restored.items.len(), 1);
    assert!(restored.items[0].1.videos);
    assert!(restored.next_item(false).unwrap().2);
    assert!(!restored.running && restored.paused && restored.skipped.contains("emulation:b"));
    assert!(!ScrapeOptions::default().videos);
}

impl Candidate {
    pub fn platform(&self) -> String {
        match self.system {
            Some(3) => "NES".into(),
            Some(4) => "SNES".into(),
            Some(14) => "N64".into(),
            Some(9) => "GB".into(),
            Some(10) => "GBC".into(),
            Some(12) => "GBA".into(),
            Some(15) => "NDS".into(),
            Some(17) => "3DS".into(),
            Some(13) => "GAMECUBE".into(),
            Some(16) => "WII".into(),
            Some(18) => "WIIU".into(),
            Some(225) => "SWITCH".into(),
            Some(11) => "VIRTUALBOY".into(),
            Some(2) => "SMS".into(),
            Some(1) => "GENESIS".into(),
            Some(21) => "GAMEGEAR".into(),
            Some(20) => "SEGACD".into(),
            Some(22) => "SATURN".into(),
            Some(23) => "DREAMCAST".into(),
            Some(19) => "32X".into(),
            Some(109) => "SG1000".into(),
            Some(31) => "PCE".into(),
            Some(114) => "PCECD".into(),
            Some(72) => "PCFX".into(),
            Some(29) => "3DO".into(),
            Some(133) => "CDI".into(),
            Some(142) => "NEOGEO".into(),
            Some(70) => "NEOGEOCD".into(),
            Some(25) => "NGP".into(),
            Some(82) => "NGPC".into(),
            Some(45) => "WONDERSWAN".into(),
            Some(46) => "WONDERSWANCOLOR".into(),
            Some(65) => "AMSTRADCPC".into(),
            Some(26) => "ATARI2600".into(),
            Some(40) => "ATARI5200".into(),
            Some(41) => "ATARI7800".into(),
            Some(43) => "ATARI800".into(),
            Some(28) => "ATARILYNX".into(),
            Some(27) => "ATARIJAGUAR".into(),
            Some(42) => "ATARIST".into(),
            Some(48) => "COLECOVISION".into(),
            Some(115) => "INTELLIVISION".into(),
            Some(66) => "C64".into(),
            Some(64) => "AMIGA".into(),
            Some(113) => "MSX".into(),
            Some(79) => "X68000".into(),
            Some(57) => "PSX".into(),
            Some(58) => "PS2".into(),
            Some(59) => "PS3".into(),
            Some(61) => "PSP".into(),
            Some(62) => "PSVITA".into(),
            Some(32) => "XBOX".into(),
            Some(33) => "XBOX360".into(),
            Some(75) => "ARCADE".into(),
            Some(56) => "NAOMI".into(),
            Some(135) => "DOS".into(),
            Some(123) => "SCUMMVM".into(),
            Some(138) => "WINDOWS".into(),
            Some(234) => "PICO8".into(),
            Some(n) => n.to_string(),
            None => "—".into(),
        }
    }
}

/// ROM import, identification and media queue operations shared by desktop and Big Screen.
pub trait RomMedia {
    fn screenscraper_options(&self) -> ScrapeOptions;
    fn first_media_offer(&self, ids: &[GameId]) -> bool;
    fn media_eligible(&self) -> Vec<GameId>;
    fn skip_import_media(&self, ids: &[GameId]);
    fn reset_media_match(&self, id: GameId);
    fn pending_media_ids(&self) -> Vec<GameId>;
    fn failed_media(&self) -> usize;
    fn retry_media(&self);
    fn media_paused(&self) -> bool;
    fn pause_media(&self, paused: bool);
    fn media_review(&self) -> (usize, Option<Review>);
    fn resolve_media(&self, id: &GameId, choice: Option<u64>, later: bool);
    fn media_art(
        &self,
        rom: Option<String>,
        title: String,
        kind: &str,
    ) -> impl std::future::Future<
        Output = Result<Vec<irori_extras::steamgrid::SgdbImage>, ScrapeError>,
    > + Send;
    fn update_review_search(
        &self,
        id: GameId,
        title: String,
        all_systems: bool,
    ) -> impl std::future::Future<Output = Result<(), ScrapeError>> + Send;
    fn media_search(
        &self,
        id: GameId,
        title: String,
        all_systems: bool,
    ) -> impl std::future::Future<Output = Result<Vec<Candidate>, ScrapeError>> + Send;
    fn connect_media(
        &self,
        dev: Option<DevCredentials>,
        username: String,
        password: String,
        videos: bool,
    ) -> impl std::future::Future<Output = Result<UserInfo, ScrapeError>> + Send;
    fn screenscraper_login(
        &self,
        username: String,
        password: String,
    ) -> impl std::future::Future<Output = Result<UserInfo, ScrapeError>> + Send;
    fn screenscraper_entry(&self, id: &GameId) -> Option<ScreenScraperEntry>;
    fn screenscraper_start(
        &self,
        ids: Vec<GameId>,
        opts: ScrapeOptions,
    ) -> impl std::future::Future<Output = Result<(), ScrapeError>> + Send;
    fn screenscraper_cancel(&self);
    fn begin_rom_import(&self, ids: Vec<GameId>) -> RomImport;
}
impl RomMedia for Backend {
    fn screenscraper_options(&self) -> ScrapeOptions {
        ScrapeOptions {
            videos: self.settings.app().screenscraper.download_videos,
            ..Default::default()
        }
    }
    fn first_media_offer(&self, ids: &[GameId]) -> bool {
        if self.isolated || self.settings.app().screenscraper.enabled || ids.is_empty() {
            return false;
        }
        let mut q = self.screenscraper.queue.lock();
        if q.offered || q.connected_once {
            return false;
        }
        q.offered = true;
        q.recent = ids.to_vec();
        drop(q);
        self.media_changed();
        true
    }
    fn media_eligible(&self) -> Vec<GameId> {
        let snap = self.library();
        let q = self.screenscraper.queue.lock();
        let mut ids = snap
            .all_games()
            .filter(|g| g.runner() == Runner::Emulation)
            .map(|g| g.id())
            .filter(|id| !q.skipped.contains(&id.key()))
            .collect::<Vec<_>>();
        let recent: HashSet<_> = q.recent.iter().collect();
        ids.sort_by_key(|id| !recent.contains(id));
        ids
    }
    fn skip_import_media(&self, ids: &[GameId]) {
        self.screenscraper
            .queue
            .lock()
            .skipped
            .extend(ids.iter().map(GameId::key));
        self.media_changed();
    }
    fn reset_media_match(&self, id: GameId) {
        let mut q = self.screenscraper.queue.lock();
        q.approved.remove(&id.key());
        q.skipped.remove(&id.key());
        q.reviews.retain(|r| r.game != id);
        q.reviews.push_front(Review {
            game: id,
            candidates: vec![],
            options: ScrapeOptions {
                replace: true,
                ..self.screenscraper_options()
            },
        });
        drop(q);
        self.media_changed();
    }
    fn pending_media_ids(&self) -> Vec<GameId> {
        self.screenscraper
            .queue
            .lock()
            .items
            .iter()
            .map(|(id, _)| id.clone())
            .collect()
    }
    fn failed_media(&self) -> usize {
        self.screenscraper.queue.lock().failed.len()
    }
    fn retry_media(&self) {
        let failed = std::mem::take(&mut self.screenscraper.queue.lock().failed);
        for (id, opts) in failed {
            self.schedule_media(vec![id], opts, true);
        }
    }
    fn media_paused(&self) -> bool {
        self.screenscraper.queue.lock().paused
    }
    fn pause_media(&self, paused: bool) {
        self.screenscraper.queue.lock().paused = paused;
        self.media_changed();
    }
    fn media_review(&self) -> (usize, Option<Review>) {
        let q = self.screenscraper.queue.lock();
        (q.reviews.len(), q.reviews.front().cloned())
    }
    fn resolve_media(&self, id: &GameId, choice: Option<u64>, later: bool) {
        let mut q = self.screenscraper.queue.lock();
        if q.reviews.front().is_none_or(|r| r.game != *id) {
            return;
        }
        let Some(r) = q.reviews.pop_front() else {
            return;
        };
        if later {
            q.reviews.push_back(r);
        } else if let Some(key) = choice {
            q.approved.insert(id.key(), key);
            if q.in_batch.remove(id) {
                self.screenscraper.update_progress(|p| {
                    p.total = p.total.saturating_sub(1);
                    p.done = p.done.saturating_sub(1);
                });
            }
            drop(q);
            self.schedule_media(vec![id.clone()], r.options, true);
            return;
        } else {
            q.skipped.insert(id.key());
        }
        drop(q);
        self.media_changed();
    }
    async fn media_art(
        &self,
        rom: Option<String>,
        title: String,
        kind: &str,
    ) -> Result<Vec<irori_extras::steamgrid::SgdbImage>, ScrapeError> {
        if !self.settings.app().screenscraper.enabled || self.isolated || !self.is_online() {
            return Ok(vec![]);
        }
        let creds = credentials().await?;
        let client = Client::new();
        let system = rom
            .and_then(|app| self.game(&GameId::new(Runner::Emulation, app)))
            .and_then(|g| {
                g.system
                    .as_deref()
                    .and_then(irori_extras::screenscraper::system_id)
            });
        let matches = client.search_games(&creds, &title, system).await?;
        let mut out = vec![];
        for rec in matches.into_iter().take(4) {
            let Some(id) = rec.id else { continue };
            let (url, file) = match kind {
                "cover" => (rec.media.box_2d, "cover.png"),
                "logo" => (rec.media.wheel, "logo.png"),
                "background" => (rec.media.fanart.or(rec.media.screenshot), "background.jpg"),
                _ => break,
            };
            let Some(url) = url else { continue };
            let path = store::root().join("picker").join(id.to_string()).join(file);
            if !path.is_file() {
                client
                    .download_atomic(&url, &path, &CancellationToken::new())
                    .await?;
            }
            let url = path.to_string_lossy().into_owned();
            out.push(irori_extras::steamgrid::SgdbImage {
                id,
                thumb: url.clone(),
                url,
                width: None,
                height: None,
                mime: None,
            });
        }
        Ok(out)
    }
    async fn update_review_search(
        &self,
        id: GameId,
        title: String,
        all_systems: bool,
    ) -> Result<(), ScrapeError> {
        let candidates = self.media_search(id.clone(), title, all_systems).await?;
        if let Some(r) = self
            .screenscraper
            .queue
            .lock()
            .reviews
            .front_mut()
            .filter(|r| r.game == id)
        {
            r.candidates = candidates;
        }
        self.media_changed();
        Ok(())
    }
    async fn media_search(
        &self,
        id: GameId,
        title: String,
        all_systems: bool,
    ) -> Result<Vec<Candidate>, ScrapeError> {
        let creds = credentials().await?;
        let sys = self.game(&id).and_then(|g| {
            g.system
                .as_deref()
                .and_then(irori_extras::screenscraper::system_id)
        });
        let records = Client::new()
            .search_games(&creds, &title, if all_systems { None } else { sys })
            .await?;
        Ok(candidates(&records))
    }
    async fn connect_media(
        &self,
        dev: Option<DevCredentials>,
        username: String,
        password: String,
        videos: bool,
    ) -> Result<UserInfo, ScrapeError> {
        self.ensure_screenscraper_dev_loaded().await;
        let Some(creds) = UserCredentials::new(&username, &password) else {
            return Err(ScrapeError::Unauthorized);
        };
        let info = Client::new()
            .user_infos_with_dev(&creds, dev.as_ref())
            .await?;
        let to_save = creds.clone();
        let dev_to_save = dev.clone();
        irori_core::task::spawn_blocking(move || -> Result<()> {
            if let Some(ref d) = dev_to_save {
                irori_secrets::write_json(&dev_credentials_file(), d)?;
            }
            irori_secrets::write_json(&credentials_file(), &to_save)
        })
        .await
        .map_err(|e| ScrapeError::Http(e.to_string()))?
        .map_err(|e| ScrapeError::Http(e.to_string()))?;
        if let Some(d) = dev {
            set_runtime_dev_credentials(Some(d));
        }
        *self.screenscraper.user_info.write() = Some(info.clone());
        self.settings.update_app(|s| {
            s.screenscraper.enabled = true;
            s.screenscraper.download_videos = videos;
        });
        if self.screenscraper_progress().needs_login {
            self.screenscraper.queue.lock().login_required = false;
            self.pause_media(false);
            self.screenscraper
                .update_progress(|p| p.needs_login = false);
        }
        self.start_rom_sync();
        Ok(info)
    }
    async fn screenscraper_login(
        &self,
        username: String,
        password: String,
    ) -> Result<UserInfo, ScrapeError> {
        self.screenscraper_connect(None, username, password).await
    }
    fn screenscraper_entry(&self, id: &GameId) -> Option<ScreenScraperEntry> {
        let idx = self.screenscraper.read_index();
        idx.as_ref()?.games.get(&id.key()).cloned()
    }
    async fn screenscraper_start(
        &self,
        ids: Vec<GameId>,
        opts: ScrapeOptions,
    ) -> Result<(), ScrapeError> {
        self.screenscraper_start_inner(ids, opts, true).await
    }
    fn screenscraper_cancel(&self) {
        let mut q = self.screenscraper.queue.lock();
        if let Some(c) = self.screenscraper.cancel.lock().take() {
            c.cancel();
        }
        q.try_finish(true);
        q.paused = false;
        q.failures = 0;
        q.login_required = false;
        if !q.quota {
            q.retry_at = 0;
        }
        drop(q);
        self.screenscraper.set_progress(Default::default());
        self.media_changed();
    }
    fn begin_rom_import(&self, ids: Vec<GameId>) -> RomImport {
        let mut importing = self.screenscraper.importing.lock();
        let ids = ids
            .into_iter()
            .filter(|id| id.runner == Runner::Emulation && importing.insert(id.clone()))
            .collect();
        RomImport {
            backend: self.clone(),
            ids,
        }
    }
}
