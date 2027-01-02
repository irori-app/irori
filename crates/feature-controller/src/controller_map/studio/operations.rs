use super::*;

impl Studio {
    pub(super) fn reset_name(&mut self, w: &mut Window, cx: &mut Context<ButtonMapPanel>) {
        let label = self.draft.base.name.clone();
        self.name
            .update(cx, |field, cx| field.set_value(label, w, cx));
        self.target
            .update(cx, |field, cx| field.set_value("", w, cx));
        self.checked = None;
        self.reset_device();
    }

    fn reset_device(&mut self) {
        let targets = &self.devices.targets;
        self.device = match self.local.matching(&self.draft.base) {
            Some(link) => targets.iter().position(|(id, _)| id == &link.target),
            None => (targets.len() == 1).then_some(0),
        };
    }

    pub(super) fn dirty(&self, cx: &App) -> bool {
        self.draft.base != self.draft.layout
            || self.name.read(cx).value().trim() != self.draft.base.name
    }

    pub(super) fn load_library(&mut self, w: &mut Window, cx: &mut Context<ButtonMapPanel>) {
        let library = models(cx).library.read(cx).snapshot.clone();
        let backend = backend(cx).clone();
        let requested = self.game.clone();
        let task = irori_ui::run(cx, async move {
            let b = backend.clone();
            backend
                .spawn_blocking(move || {
                    let mut games = library
                        .games
                        .iter()
                        .filter(|g| !g.is_dlc)
                        .map(|g| (g.id(), g.title.clone()))
                        .collect::<Vec<_>>();
                    games.sort_by_cached_key(|(_, name)| name.to_lowercase());
                    if let Some(id) = &requested
                        && !games.iter().any(|(key, _)| key == id)
                    {
                        games.insert(0, (id.clone(), id.app_name.to_string()));
                    }
                    let mut data = Library {
                        games,
                        used: Default::default(),
                        overrides: Default::default(),
                    };
                    let mut initial = None;
                    let overrides = b.settings.disk_game_overrides();
                    let app = b.settings.app();
                    for (index, (id, _)) in data.games.iter().enumerate() {
                        let field = |name: &str| {
                            overrides
                                .get(id)
                                .and_then(|o| o.0.get(name))
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                        };
                        let key = Some(field("iroriUniversalProfile"))
                            .filter(|v| !v.is_empty())
                            .map(str::to_owned);
                        if requested.as_ref() == Some(id) {
                            initial = key.clone();
                        }
                        let mode = field("iroriControllerBackend");
                        if !mode.is_empty() || key.is_some() {
                            data.overrides
                                .insert(index, (mode.to_string(), key.clone().unwrap_or_default()));
                        }
                        if let Some(profile) = key
                            .or_else(|| {
                                use irori_settings_schema::controller_prefs::universal::{
                                    Mode, mode as resolve,
                                };
                                matches!(
                                    resolve(&app.controller.universal.mode, mode),
                                    Mode::Auto | Mode::External
                                )
                                .then(|| app.controller.universal.active.clone())
                            })
                            .filter(|p| !p.is_empty())
                        {
                            data.used.entry(profile).or_default().push(index);
                        }
                    }
                    (data, initial)
                })
                .await
                .map_err(Into::into)
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = task.await;
            view.update_in(cx, |panel, w, cx| {
                if let Some(s) = &mut panel.studio
                    && let Ok((data, initial)) = result
                {
                    if let Some(id) = initial
                        && !s.chose_profile
                        && !s.busy
                        && s.confirm.is_none()
                        && !s.dirty(cx)
                        && let Some(layout) = ButtonMapPanel::prefs(cx).universal.resolve(&id)
                    {
                        s.draft = Draft::new(layout);
                        s.reset_name(w, cx);
                    }
                    s.library = Some(data);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        self.discover(cx);
    }
    fn discover(&mut self, cx: &mut Context<ButtonMapPanel>) {
        if self.discovering {
            return;
        }
        self.discovering = true;
        let task = irori_ui::run(cx, async {
            let local = service::local()?;
            let choices = service::choices().await.unwrap_or_default();
            Ok((local, choices))
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            view.update(cx, |p, cx| {
                let Some(s) = &mut p.studio else { return };
                s.discovering = false;
                if let Ok((local, choices)) = result {
                    let selected = s.items().get(s.cursor).copied();
                    s.local = local;
                    s.devices = choices;
                    s.reset_device();
                    if let Some(selected) = selected {
                        let items = s.items();
                        s.cursor = items
                            .iter()
                            .position(|i| *i == selected)
                            .unwrap_or_else(|| s.cursor.min(items.len().saturating_sub(1)));
                    }
                    s.checked = None;
                    if matches!(s.confirm, Some(Item::Link | Item::Trial)) {
                        s.confirm = None;
                    }
                } else if s.page == Page::Test {
                    s.notice = Some(t("settings.controller_map.universal.unavailable"));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(super) fn inputs(&self) -> Vec<String> {
        let mut sources = vec!["stick.left".to_string(), "stick.right".to_string()];
        sources.extend(CALIBRATION_ORDER.into_iter().map(source));
        for extra in PADDLES {
            if self.caps().is_some_and(|caps| {
                caps.contains(&format!(
                    "Gamepad:Button:{}",
                    button(extra).unwrap_or_default()
                ))
            }) || self.draft.layout.bindings.iter().any(|b| b.input == extra)
            {
                sources.push(extra.to_string());
            }
        }
        sources
    }

    pub(super) fn caps(&self) -> Option<&[String]> {
        let id = &self.devices.targets.get(self.device?)?.0;
        self.devices.capabilities.get(id).map(Vec::as_slice)
    }

    pub(super) fn back(&mut self, w: &mut Window, cx: &mut Context<ButtonMapPanel>) {
        if self.sharing.conflict.take().is_some() {
            self.notice = None;
            return;
        }
        if std::mem::take(&mut self.previewing)
            || self.trial.take().is_some()
            || self.keyboard.take().is_some()
            || std::mem::take(&mut self.listening)
        {
            return;
        }
        if self.confirm.is_some() && self.confirm != Some(Item::Close) {
            self.confirm = None;
            return;
        }
        if self.busy {
            return;
        }
        if self.dirty(cx) && self.confirm != Some(Item::Close) {
            self.confirm = Some(Item::Close);
            return;
        }
        self.capture = None;
        w.close_dialog(cx);
    }

    fn game_override(&self) -> Option<&(String, String)> {
        self.library.as_ref()?.overrides.get(&self.game_index()?)
    }
    pub(super) fn assigned(&self, cx: &App) -> bool {
        !self.dirty(cx)
            && !self.draft.base.id.is_empty()
            && self
                .game_override()
                .is_some_and(|(mode, id)| mode == "auto" && *id == self.draft.base.id)
    }

    pub(super) fn disabled(&self, item: Item, cx: &App) -> bool {
        if self.trial.is_some() {
            return !matches!(item, Item::Trial | Item::Close);
        }
        if self.busy {
            return true;
        }
        match item {
            Item::Undo => !self.draft.can_undo(),
            Item::Assign => {
                self.game_index().is_none()
                    || (self.assigned(cx) && self.local.matching(&self.draft.layout).is_some())
                    || self.draft.layout.bindings.is_empty()
                    || self.name.read(cx).value().trim().is_empty()
            }
            Item::Save | Item::Copy => {
                self.draft.layout.bindings.is_empty()
                    || self.library.is_none()
                    || self.name.read(cx).value().trim().is_empty()
                    || (item == Item::Save && self.custom() && !self.dirty(cx))
            }
            Item::Link | Item::Trial if self.discovering => true,
            Item::Trial => !self.linked(cx),
            _ => false,
        }
    }

    fn choose_profile(
        &mut self,
        p: &Preferences,
        delta: i32,
        confirmed: bool,
        w: &mut Window,
        cx: &mut Context<ButtonMapPanel>,
    ) {
        let mut keys = vec![String::new()];
        keys.extend(layout_choices(p, false).into_iter().map(|(id, _)| id));
        let i = keys
            .iter()
            .position(|id| *id == self.draft.base.id)
            .unwrap_or(0);
        // Confirm the actual selection, even for a multi-step mouse menu
        // selection or when the library changes before confirmation.
        let selected_id = if confirmed && delta == 0 {
            self.pending_profile.take()
        } else {
            keys.get(step(i, keys.len(), delta)).cloned()
        };
        let Some(id) = selected_id else { return };
        if self.dirty(cx) && (!confirmed || delta != 0) {
            self.pending_profile = Some(id);
            self.confirm = Some(Item::Profile);
            return;
        }
        let selected = if id.is_empty() {
            blank(p)
        } else {
            let Some(layout) = p.resolve(&id) else { return };
            layout
        };
        self.chose_profile = true;
        self.draft = Draft::new(selected);
        self.scroll.scroll_to_top_of_item(0);
        self.reset_name(w, cx);
    }

    pub(super) fn apply(
        &mut self,
        item: Item,
        delta: i32,
        w: &mut Window,
        cx: &mut Context<ButtonMapPanel>,
    ) {
        if self.trial.is_some() {
            if matches!(item, Item::Trial | Item::Close) {
                self.trial = None
            }
            return;
        }
        if self.busy {
            return;
        }
        if item == Item::Close {
            self.back(w, cx);
            return;
        }
        if self.keyboard.is_some() || self.disabled(item, cx) {
            return;
        }
        self.notice = None;
        if item != Item::Preview {
            self.previewing = false;
        }
        if item != Item::Share {
            self.sharing.conflict = None;
        }
        self.listening = false;
        let confirmed = self.confirm.take() == Some(item);
        let prefs = ButtonMapPanel::prefs(cx);
        let p = &prefs.universal;
        if let Some(i) = self.items().iter().position(|v| *v == item) {
            self.cursor = i;
        }
        match item {
            Item::Profile => self.choose_profile(p, delta, confirmed, w, cx),
            Item::Source => {
                let inputs = self.inputs();
                let i = inputs
                    .iter()
                    .position(|id| *id == self.draft.input)
                    .unwrap_or(0);
                if let Some(input) = inputs.get(step(i, inputs.len(), delta)) {
                    self.draft.input = input.clone();
                }
            }
            Item::Action => {
                let actions = self.draft.actions();
                let i = self
                    .draft
                    .selected()
                    .and_then(|b| actions.iter().position(|a| a == &b.action))
                    .unwrap_or(0);
                if let Some(action) = actions.get(step(i, actions.len(), delta)) {
                    self.draft.choose(action);
                }
            }
            Item::Key(i) => self.draft.adjust_key(i, delta),
            Item::Adjustment => self.draft.adjust_amount(delta),
            Item::Listen => self.listening = true,
            Item::Undo => {
                self.draft.undo();
                self.cursor = 2;
                self.focus_item();
            }
            Item::Platform => {
                self.destination = step(self.destination, 4, delta);
                self.details.scroll_to_top_of_item(0);
                self.focus_item();
            }
            Item::Device => {
                let count = self.devices.targets.len();
                if count != 0 {
                    self.device = Some(step(
                        self.device.unwrap_or(0),
                        count,
                        delta - i32::from(self.device.is_none() && delta > 0),
                    ));
                }
                self.checked = None;
            }
            Item::Game => {
                if let Some(data) = &self.library
                    && !data.games.is_empty()
                {
                    let i = self.game_index().map_or_else(
                        || step(0, data.games.len(), delta - if delta > 0 { 1 } else { 0 }),
                        |i| step(i, data.games.len(), delta),
                    );
                    self.game = data.games.get(i).map(|(id, _)| id.clone());
                }
            }
            Item::Save | Item::Copy => {
                if self.library.is_none() {
                    return;
                }
                let creating = item == Item::Copy || !self.custom();
                if !creating && !confirmed {
                    self.details.scroll_to_top_of_item(0);
                    self.confirm = Some(item);
                    return;
                }
                self.persist_layout(creating, None, w, cx);
            }
            Item::Backup => {
                if !confirmed {
                    self.confirm = Some(item);
                    self.scroll.scroll_to_bottom();
                    return;
                }
                self.backup(cx)
            }
            Item::Share => self.share(delta, w, cx),
            Item::Assign if self.assigned(cx) => {
                // An association never authorizes an external device. Take the
                // user to the correct local target and wait for explicit input.
                self.destination = local_platform();
                self.go(Page::Test);
                if let Some(i) = self.items().iter().position(|i| *i == Item::Link) {
                    self.cursor = i;
                    self.focus_item();
                }
            }
            Item::Assign => {
                let (Some(id), Some(index)) = (self.game.clone(), self.game_index()) else {
                    return;
                };
                if !confirmed
                    && (self.game_override().is_some() || self.origin.as_ref() != Some(&id))
                {
                    self.confirm = Some(item);
                    return;
                }
                if self.dirty(cx) || self.draft.base.id.is_empty() {
                    // Using a draft for one game must never update every consumer
                    // of its source profile. Shared edits use the separate Save action.
                    self.persist_layout(true, Some((id, index)), w, cx);
                } else {
                    self.assign(cx)
                }
            }
            Item::Link if !cfg!(windows) && self.device.is_none() => {
                if self.devices.targets.is_empty() {
                    self.discover(cx);
                } else if let Some(i) = self.items().iter().position(|i| *i == Item::Device) {
                    self.cursor = i;
                    self.focus_item();
                }
            }
            Item::Link | Item::Trial => {
                if self.dirty(cx)
                    || p.resolve(&self.draft.base.id).as_ref() != Some(&self.draft.layout)
                {
                    self.notice = Some(t("settings.controller_map.studio.save_first"));
                    return;
                }
                if !confirmed && (item == Item::Trial || !self.linked(cx)) {
                    self.confirm = Some(item);
                    return;
                }
                match item {
                    Item::Link => self.link(cx),
                    _ => self.trial(cx),
                }
            }
            Item::Preview => {
                self.previewing = !self.previewing;
                self.scroll.scroll_to_top_of_item(0);
                self.details.scroll_to_top_of_item(0);
            }
            Item::Close => {}
        }
    }

    pub(super) fn game_index(&self) -> Option<usize> {
        let game = self.game.as_ref()?;
        self.library
            .as_ref()?
            .games
            .iter()
            .position(|(id, _)| id == game)
    }
    pub(super) fn custom(&self) -> bool {
        !matches!(self.draft.base.id.as_str(), "" | DESK | SWAP)
    }

    fn persist_layout(
        &mut self,
        create: bool,
        game: Option<(GameId, usize)>,
        w: &mut Window,
        cx: &mut Context<ButtonMapPanel>,
    ) {
        let mut next = self.draft.layout.clone();
        next.name = self.name.read(cx).value().trim().to_owned();
        if next.bindings.is_empty() || next.name.is_empty() || next.name.len() > 128 {
            self.notice = Some(t("settings.controller_map.universal.invalid"));
            return;
        }
        let base = self.draft.base.clone();
        let backend = backend(cx).clone();
        let index = game.as_ref().map(|(_, i)| *i);
        self.busy = true;
        let task = irori_ui::run(cx, async move {
            let mut saved = None;
            backend.settings.update_app(|app| {
                let p = &mut app.controller.universal;
                saved = if create {
                    next.id = draft::fresh_id(p);
                    next.revision = 1;
                    let title = next.name.clone();
                    let used = p.choices();
                    for index in 2..=68 {
                        if !used.iter().any(|(_, v)| v == &next.name) {
                            break;
                        }
                        let suffix = format!(" · {index}");
                        next.name = copy_title(&title, &suffix);
                    }
                    p.insert(serde_json::json!(&next)).then_some(next)
                } else {
                    p.revise(&base, &next)
                };
            });
            if let Some((id, _)) = game
                && let Some(layout) = &saved
            {
                backend.settings.assign_controller_layout(&id, &layout.id);
            }
            Ok(saved)
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = task.await;
            view.update_in(cx, |panel, w, cx| {
                if let Some(s) = &mut panel.studio {
                    s.busy = false;
                    if let Ok(Some(saved)) = result {
                        if let Some(owner) = &s.owner {
                            owner
                                .update(cx, |parent, cx| {
                                    parent.saved_layout(&saved, cx);
                                })
                                .ok();
                        }
                        s.draft = Draft::new(saved);
                        s.reset_name(w, cx);
                        if let Some(index) = index {
                            s.mark_assigned(index)
                        } else {
                            s.notice = Some(t_args(
                                "settings.controller_map.games.profile_created_toast",
                                &[("profile", &s.draft.base.name)],
                            ));
                        }
                    } else {
                        s.notice = Some(t("settings.controller_map.universal.conflict"))
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn mark_assigned(&mut self, index: usize) {
        if let Some(data) = &mut self.library {
            for used in data.used.values_mut() {
                used.retain(|&i| i != index);
            }
            let id = &self.draft.base.id;
            data.used.entry(id.clone()).or_default().push(index);
            data.overrides.insert(index, ("auto".into(), id.clone()));
        }
        self.notice = Some(t("settings.controller_map.studio.assigned"));
    }

    fn assign(&mut self, cx: &mut Context<ButtonMapPanel>) {
        let Some(id) = self.game.clone() else { return };
        let Some(index) = self.game_index() else {
            return;
        };

        let layout = self.draft.layout.clone();
        let b = backend(cx).clone();
        self.busy = true;
        let task = irori_ui::run(cx, async move {
            if b.settings
                .app()
                .controller
                .universal
                .resolve(&layout.id)
                .as_ref()
                != Some(&layout)
            {
                return Ok(false);
            }
            b.settings.assign_controller_layout(&id, &layout.id);
            Ok(true)
        });
        cx.spawn(async move |view, cx| {
            let ok = matches!(task.await, Ok(true));
            view.update(cx, |panel, cx| {
                if let Some(s) = &mut panel.studio {
                    s.busy = false;
                    if ok {
                        s.mark_assigned(index)
                    } else {
                        s.notice = Some(t("settings.controller_map.universal.conflict"))
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn backup(&mut self, cx: &mut Context<ButtonMapPanel>) {
        let Some(pad) = active_controller(cx) else {
            self.notice = Some(t("settings.controller_map.overview.no_controller_title"));
            return;
        };
        let pairs = self
            .draft
            .layout
            .bindings
            .iter()
            .filter_map(|b| draft::native_swap(&self.draft.layout, b))
            .collect::<Vec<_>>();
        if pairs.is_empty() {
            self.notice = Some(t("settings.controller_map.cal.rumble_unsupported_tag"));
            return;
        }
        let label = format!("{} · SDL", self.draft.layout.name);
        let mut prefs = backend(cx).settings.app().controller.clone();
        let active = prefs.active_game_profile.clone();
        let id = prefs.create_game_profile(&label, None);
        prefs.active_game_profile = active;
        let next = ButtonMap::saving_game_profile(
            &prefs,
            &id,
            &pad.identity(),
            Some(pad.sdl_profile()),
            &pairs,
        );
        if next
            .sdl_gamecontrollerconfig_for_profile(&id, None)
            .is_none()
        {
            self.notice = Some(t("settings.controller_map.cal.rumble_unsupported_tag"));
            return;
        }
        ButtonMapPanel::save(next, cx);
        self.notice = Some(t_args(
            "settings.controller_map.games.profile_created_toast",
            &[("profile", &label)],
        ));
    }

    fn target_id(&self, cx: &App) -> String {
        if cfg!(windows) {
            self.target.read(cx).value().trim().to_string()
        } else {
            self.device
                .and_then(|index| self.devices.targets.get(index))
                .map(|x| x.0.clone())
                .unwrap_or_default()
        }
    }

    pub(super) fn linked(&self, cx: &App) -> bool {
        self.local.matching(&self.draft.layout).is_some_and(|l| {
            let target = self.target_id(cx);
            if cfg!(windows) {
                target.is_empty() || target == l.target
            } else {
                !target.is_empty() && target == l.target
            }
        })
    }
    fn link(&mut self, cx: &mut Context<ButtonMapPanel>) {
        let layout = self.draft.layout.clone();
        let target = self.target_id(cx);
        let previous = self.local.matching(&layout);
        if target.is_empty() && previous.is_none() {
            self.discover(cx);
            self.notice = Some(t("settings.controller_map.universal.discovery"));
            return;
        }
        let check = self.linked(cx);
        let output = self
            .local
            .links
            .get(&layout.id)
            .filter(|l| l.target == target || target.is_empty())
            .map(|l| l.output.clone())
            .unwrap_or_default();
        self.busy = true;
        let task = irori_ui::run(cx, async move {
            if check {
                service::check(&layout).await?;
                service::local()
            } else {
                service::link(layout, target, output).await
            }
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            view.update(cx, |p, cx| {
                if let Some(s) = &mut p.studio {
                    s.busy = false;
                    s.checked = None;
                    if let Ok(local) = result {
                        s.local = local;
                        s.checked = Some(s.draft.layout.clone());
                        s.notice = Some(if cfg!(target_os = "linux") {
                            t("settings.controller_map.universal.verified")
                        } else {
                            t("settings.controller_map.universal.manual")
                        });
                        if let Some(owner) = &s.owner {
                            owner.update(cx, |p, cx| p.discover(cx)).ok();
                        }
                    } else {
                        s.notice = Some(t("settings.controller_map.universal.unavailable"))
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn trial(&mut self, cx: &mut Context<ButtonMapPanel>) {
        if !self.linked(cx) {
            self.notice = Some(t("settings.controller_map.studio.local"));
            return;
        }
        let (stop, cancel) = tokio::sync::oneshot::channel();
        self.trial = Some(stop);
        self.busy = true;
        let job = irori_ui::run(
            cx,
            service::Session::trial(self.draft.layout.clone(), cancel),
        );
        cx.spawn(async move |view, cx| {
            let ok = job.await.is_ok();
            view.update(cx, |p, cx| {
                if let Some(s) = &mut p.studio {
                    s.busy = false;
                    s.trial = None;
                    s.cursor = 0;
                    s.notice = Some(if ok {
                        t("settings.controller_map.studio.restored")
                    } else {
                        t("settings.controller_map.universal.unavailable")
                    });
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}
