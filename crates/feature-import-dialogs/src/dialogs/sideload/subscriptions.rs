//! Observe draft edits and input changes.
use super::*;
impl SideloadDialog {
    pub(super) fn attach_subscriptions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_release(|_, cx| irori_ui::ambient_media::stop_audition(cx))
            .detach();
        let art = irori_ui::art::art_store(cx);
        let ambient = irori_ui::ambient_media::controller(cx);
        let mut subs = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe(&ambient, |_, _, cx| cx.notify()),
            cx.observe(&self.rom_system_select, |_, _, cx| cx.notify()),
        ];
        if let Some(wine) = &self.wine {
            subs.push(cx.observe(wine, |_, _, cx| cx.notify()));
            if self.editing.is_none() {
                let wine = wine.clone();
                subs.push(
                    cx.subscribe_in(&self.title, window, move |t, st, ev, w, cx| {
                        t.sync_new_app_prefix(st, ev, &wine, w, cx)
                    }),
                );
            }
        }
        for (state, is_title) in [
            (&self.title, true),
            (&self.url, false),
            (&self.env_vars, false),
            (&self.working_dir, false),
        ] {
            subs.push(
                cx.subscribe_in(state, window, move |this, _, ev, w, cx| match ev {
                    InputEvent::Change => {
                        this.error = None;
                        if matches!(this.s.prefix_state, prefix::PrefixCreateState::Failed(_)) {
                            this.s.prefix_state = prefix::PrefixCreateState::Idle;
                        }
                        if is_title {
                            this.schedule_auto_match(w, cx);
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.save(w, cx),
                    _ => {}
                }),
            );
        }
        subs.push(
            cx.subscribe_in(&self.executable, window, |this, _, ev, w, cx| match ev {
                InputEvent::Change => {
                    this.error = None;
                    this.sync_install_folder_for_executable(w, cx);
                    if !this.s.emulated
                        && !this.s.flatpak_mode
                        && this.platform == SideloadPlatform::Windows
                    {
                        let path = PathBuf::from(text(&this.executable, cx));
                        this.maybe_extract_exe_icon(&path, w, cx);
                    }
                    this.schedule_rom_detection(w, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save(w, cx),
                _ => {}
            }),
        );
        for state in [
            &self.cover,
            &self.background,
            &self.icon,
            &self.arguments,
            &self.command,
            &self.flatpak_search,
            &self.ms_store_search,
            &self.track_process,
            &self.track_folder,
            &self.install_folder,
            &self.user_agent,
            &self.draft_images[0],
            &self.draft_images[1],
            &self.draft_images[2],
            &self.developer,
            &self.publisher,
            &self.release_date,
            &self.genres,
            &self.series,
            &self.themes,
        ] {
            subs.push(cx.subscribe(state, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        self._subscriptions = subs;
    }
}
