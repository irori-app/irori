//! Only restore settings belonging to the current page.
use super::*;
use crate::views::{TabKey, TabViewPrefs, saved_views};
use irori_core::settings::AmbientMediaPrefs;

#[derive(Clone, PartialEq)]
pub(in crate::view) struct DisplayUndo {
    key: Option<TabKey>,
    section: LookTab,
    ui: UiPrefs,
    top: LibraryTopSection,
    media: AmbientMediaPrefs,
    prefs: TabViewPrefs,
}
fn copy_section(u: &mut UiPrefs, source: &UiPrefs, section: LookTab) {
    match section {
        LookTab::Layout => {
            u.library_layout = source.library_layout;
            u.tile_size = source.tile_size;
            u.cover_caption = source.cover_caption;
            u.density = source.density;
            u.pack_layout.density = source.pack_layout.density;
            u.group_copies = source.group_copies;
            u.library_focus_columns = source.library_focus_columns;
            u.library_focus_cover_size = source.library_focus_cover_size;
            u.library_focus_sidebar_mode = source.library_focus_sidebar_mode;
            u.library_focus_list_width = source.library_focus_list_width;
            u.library_focus_cover_caption = source.library_focus_cover_caption;
            u.library_list_columns = source.library_list_columns;
            u.library_column_widths = source.library_column_widths.clone();
            u.library_column_order = source.library_column_order.clone();
            u.library_list_row_size = source.library_list_row_size;
            u.library_open_details_on_select = source.library_open_details_on_select;
        }
        LookTab::Cards => {
            u.cover_shape = source.cover_shape;
            u.emulated_physical_media = source.emulated_physical_media;
            u.cover_fit = source.cover_fit;
            u.cover_corners = source.cover_corners;
            u.cover_hover = source.cover_hover;
            u.pack_layout.radius = source.pack_layout.radius;
            u.pack_layout.lift = source.pack_layout.lift;
            u.cover_favourite = source.cover_favourite;
            u.cover_playtime = source.cover_playtime;
            u.show_store_badges = source.show_store_badges;
            u.store_badges_always = source.store_badges_always;
            u.store_badges_one_store = source.store_badges_one_store;
            u.cover_compat_badges = source.cover_compat_badges;
            u.cover_categories = source.cover_categories;
        }
        LookTab::Backdrop => {
            u.pack_layout.wallpaper = source.pack_layout.wallpaper;
            u.library_background = source.library_background;
            u.library_background_strength = source.library_background_strength;
            u.library_background_dim = source.library_background_dim;
            u.library_background_blur = source.library_background_blur;
            u.library_info_panel_solid = source.library_info_panel_solid;
            u.translucency = source.translucency;
        }

        LookTab::Media => {}
    }
}
fn copy_tab(p: &mut TabViewPrefs, source: &TabViewPrefs, section: LookTab) {
    match section {
        LookTab::Cards => {
            p.cover_shape = source.cover_shape;
            p.emulated_physical_media = source.emulated_physical_media;
        }
        LookTab::Layout => {
            p.layout = source.layout;
            p.tile_size = source.tile_size;
            p.list_row_size = source.list_row_size;
            p.focus_cover_size = source.focus_cover_size;
            p.focus_sidebar_mode = source.focus_sidebar_mode;
        }
        _ => {}
    }
}
fn copy_media(p: &mut AmbientMediaPrefs, s: &AmbientMediaPrefs) {
    p.scope = s.scope;
    p.music_volume = s.music_volume;
    p.theme_music = s.theme_music;
    p.collection_music = s.collection_music;
}
impl DisplayUndo {
    fn local(&self) -> bool {
        matches!(
            self.key,
            Some(TabKey::Collection(_) | TabKey::ManualCollection(_))
        ) && matches!(self.section, LookTab::Layout | LookTab::Cards)
    }
    fn reset(&self) -> Self {
        let mut new = self.clone();
        copy_tab(&mut new.prefs, &Default::default(), self.section);
        if !self.local() {
            copy_section(&mut new.ui, &Default::default(), self.section);
            if self.section == LookTab::Layout {
                new.top = Default::default();
            }
            if self.section == LookTab::Media {
                copy_media(&mut new.media, &Default::default());
            }
        }
        new
    }
    fn apply(self, v: &mut LibraryView, window: &mut Window, cx: &mut Context<LibraryView>) {
        let section = self.section;
        if section == LookTab::Media {
            crate::dialogs::media_picker::persist_ambient(cx, move |m| copy_media(m, &self.media));
            return;
        }
        if !self.local() {
            if section == LookTab::Layout {
                persist_top_section(cx, self.top);
                v.focus_list_rem = self.ui.library_focus_list_width;
            }
            if self.key.is_some() {
                copy_section(&mut v.ui_prefs, &self.ui, section);
            }
            persist_ui(cx, move |ui| copy_section(ui, &self.ui, section));
        }
        if let Some(key) = self.key
            && matches!(section, LookTab::Layout | LookTab::Cards)
        {
            saved_views(cx).update(cx, |m, cx| {
                m.update(
                    |views| {
                        views.update_prefs(&key, |p| copy_tab(p, &self.prefs, section));
                    },
                    cx,
                )
            });
            v.restore_tab_visuals(&key, Some(window), cx);
        }
    }
}
impl LibraryView {
    pub(super) fn reset_display_button(
        view: WeakEntity<Self>,
        section: LookTab,
        cx: &mut App,
    ) -> Option<CapsuleBtn> {
        let saved_model = saved_views(cx);
        let entity = view.upgrade()?;
        let v = entity.read(cx);
        let app = &models(cx).settings.read(cx).app;
        let key = v.active_tab.clone();
        let prefs = key
            .as_ref()
            .and_then(|k| saved_model.read(cx).views().prefs_for(k).cloned())
            .unwrap_or_default();
        let before = DisplayUndo {
            key,
            section,
            prefs,
            ui: app.ui.clone(),
            top: app.library_top_section,
            media: app.ambient_media.clone(),
        };
        let reset = before.reset();
        let undo = before == reset;
        let target = if undo {
            v.look_undo
                .clone()
                .filter(|old| old.key == before.key && old.section == section)?
        } else {
            reset
        };
        let mut btn = CapsuleBtn::new("library-look-reset".into(), CapsuleBtnVariant::Outline);
        btn.debug_id = Some(
            if undo {
                "library-look-undo"
            } else {
                "library-look-reset"
            }
            .into(),
        );
        btn.size = Size::XSmall;
        btn.icon = Some(if undo {
            IconName::Undo2
        } else {
            IconName::RotateCcw
        });
        btn.tooltip = Some(if undo {
            t("library.bulk.undo")
        } else {
            t("library.look.reset")
        });
        btn.on_click = Some(Box::new(move |_, window, cx| {
            view.update(cx, |v, cx| {
                if v.active_tab != before.key {
                    return;
                }
                v.look_undo = (!undo).then(|| before.clone());
                target.clone().apply(v, window, cx);
                cx.notify();
            })
            .ok();
        }));
        Some(btn)
    }
}

impl LibraryView {
    pub(super) fn collection_look_scope(
        view: &WeakEntity<Self>,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let saved_model = saved_views(cx);
        let entity = view.upgrade()?;
        let v = entity.read(cx);
        let key = v.active_tab.clone()?;
        if !matches!(key, TabKey::Collection(_) | TabKey::ManualCollection(_)) {
            return None;
        }
        let saved = saved_model
            .read(cx)
            .views()
            .prefs_for(&key)
            .cloned()
            .unwrap_or_default();
        let mut visuals = TabViewPrefs::default();
        for section in [LookTab::Layout, LookTab::Cards] {
            copy_tab(&mut visuals, &saved, section);
        }
        let customized = visuals != TabViewPrefs::default();
        let options = [false, true].map(|custom| {
            let view = view.clone();
            let key = key.clone();
            Segment::with_window(
                if custom {
                    "look-collection"
                } else {
                    "look-library"
                },
                if custom {
                    t("library.sideload.customize")
                } else {
                    t("library.smart.group.library")
                },
                custom == customized,
                move |w, cx| {
                    if custom == customized {
                        return;
                    }
                    view.update(cx, |v, cx| {
                        if v.active_tab.as_ref() != Some(&key) {
                            return;
                        }
                        let target = if custom {
                            TabViewPrefs {
                                layout: Some(v.layout),
                                cover_shape: Some(v.cover_shape),
                                emulated_physical_media: Some(v.emulated_physical_media),
                                tile_size: Some(v.tile_rem),
                                list_row_size: Some(v.list_row_size),
                                focus_cover_size: Some(v.focus_cover_size),
                                focus_sidebar_mode: Some(v.focus_sidebar_mode),
                                ..Default::default()
                            }
                        } else {
                            Default::default()
                        };
                        saved_views(cx).update(cx, |m, cx| {
                            m.update(
                                |views| {
                                    views.update_prefs(&key, |p| {
                                        for section in [LookTab::Layout, LookTab::Cards] {
                                            copy_tab(p, &target, section);
                                        }
                                    });
                                },
                                cx,
                            )
                        });
                        v.look_undo = None;
                        v.restore_tab_visuals(&key, Some(w), cx);
                        cx.notify();
                    })
                    .ok();
                },
            )
        });
        Some(segmented_bar(options, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backdrop_reset_undo_preserves_game_page_and_distinct_blur_choice() {
        use irori_core::settings::LibraryBackgroundBlur;
        let mut ui = UiPrefs {
            library_background_blur: LibraryBackgroundBlur::Sharp,
            hero_banner_strength: 0,
            show_hero_logos: false,
            ..UiPrefs::default()
        };
        let original = ui.clone();
        copy_section(&mut ui, &Default::default(), LookTab::Backdrop);
        assert_eq!(ui.library_background_blur, LibraryBackgroundBlur::Standard);
        assert_eq!(ui.hero_banner_strength, 0);
        assert!(!ui.show_hero_logos);
        copy_section(&mut ui, &original, LookTab::Backdrop);
        assert_eq!(ui, original);
    }

    #[test]
    fn cards_reset_preserves_density_and_sort() {
        let mut prefs = TabViewPrefs {
            descending: Some(true),
            tile_size: Some(11.),
            cover_shape: Some(Default::default()),
            emulated_physical_media: Some(true),
            ..Default::default()
        };
        copy_tab(&mut prefs, &TabViewPrefs::default(), LookTab::Cards);
        assert!(prefs.cover_shape.is_none());
        assert!(prefs.emulated_physical_media.is_none());
        assert_eq!(prefs.tile_size, Some(11.));
        assert_eq!(prefs.descending, Some(true));
        let mut ui = UiPrefs::default();
        ui.tile_size = 13.;
        ui.cover_playtime = !ui.cover_playtime;
        ui.emulated_physical_media = true;
        let original = ui.clone();
        copy_section(&mut ui, &Default::default(), LookTab::Cards);
        assert_eq!(ui.tile_size, 13.);
        assert_ne!(ui.cover_playtime, original.cover_playtime);
        assert!(!ui.emulated_physical_media);
        copy_section(&mut ui, &original, LookTab::Cards);
        assert_eq!(ui, original);
    }
}
