use super::*;

impl ModStoreSection {
    pub(super) fn spawn_mod_events(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let mut rx = backend(cx).subscribe();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                match rx.recv().await {
                    Ok(Event::ModsChanged(changed)) => {
                        if let Err(err) = this.update_in(cx, |this, w, cx| {
                            this.game_update_counts.remove(&changed);
                            this.sync_game_mod_counts(w, cx);
                            if this.selected_game.as_ref() == Some(&changed) {
                                this.waiting_nxm = None;
                                this.nexus_download_progress = None;
                                this.load_installed(w, cx);
                                this.load_recomp_hint(w, cx);
                                if matches!(
                                    this.sub_view,
                                    ModStoreSubView::Config | ModStoreSubView::Installed
                                ) || this.detail_page.is_some()
                                {
                                    this.load_configs(w, cx);
                                } else {
                                    this.clear_config_state();
                                }
                            }
                        }) {
                            tracing::debug!(?err, "mod store closed during refresh");
                            break;
                        }
                    }
                    Ok(Event::ModToolFinished {
                        id,
                        tool_name,
                        written_delta,
                    }) => {
                        if let Err(e) = this.update_in(cx, |this, w, cx| {
                            if this.selected_game.as_ref() == Some(&id) {
                                if written_delta > 0 {
                                    this.tool_output = Some((tool_name, written_delta));
                                }
                                this.load_installed(w, cx);
                                this.load_recomp_hint(w, cx);
                                cx.notify();
                            }
                        }) {
                            tracing::debug!("mod store closed during tool finish: {e:#}");
                        }
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
        })
    }
}
