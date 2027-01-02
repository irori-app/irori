//! Declarative 13-control settings modal for `ExtensionSettingsSchema` with
//! secret-only storage (`irori-secrets`) and manifest `[translations.<lang>]`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as I;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Window, div,
};
use irori_addon_options::{
    Choice, ExtensionControl as C, ExtensionSettingField, ExtensionSettingsSchema,
};
use irori_extensions::dx::lint::resolve_manifest_translation;
use irori_extensions::{ExtensionManifest, WorkerKey};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::layout::{muted_xs, row_between};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, Pill, PillTone, modal_footer, open_modal_shell,
};
use irori_ui::i18n::{language, t};
use irori_ui::{backend, run, toast};
use serde_json::{Map, Value};

pub(crate) const EXT_SETTINGS_KV_KEY: &str = "__ext_settings__";

struct ExtSchemaEditor {
    ext_id: String,
    schema: ExtensionSettingsSchema,
    values: Map<String, Value>,
    /// Text-backed inputs: `(state, is_secret)`.
    inputs: BTreeMap<String, (Entity<InputState>, bool)>,
    saving: bool,
}

fn tr(schema: &ExtensionSettingsSchema, raw: &str, lang: &str) -> String {
    resolve_manifest_translation(&schema.translations, lang, raw).to_owned()
}

pub(super) fn open_ext_schema(
    manifest: ExtensionManifest,
    schema: ExtensionSettingsSchema,
    window: &mut Window,
    cx: &mut App,
) {
    let (b, b2, eid) = (backend(cx), backend(cx), manifest.id.clone());
    let task = run(cx, async move {
        Ok(b.spawn_blocking(move || {
            let wk = WorkerKey::default_slot(&eid);
            b2.ext_host
                .host_capabilities()
                .and_then(|c| c.kv().get(&wk, EXT_SETTINGS_KV_KEY).ok().flatten())
                .and_then(|raw| serde_json::from_str::<Map<String, Value>>(&raw).ok())
                .unwrap_or_default()
        })
        .await?)
    });
    crate::view::actions::complete_window(window, cx, task, move |res, w, cx| {
        if let Ok(loaded) = res
            && !w.has_active_dialog(cx)
        {
            open_ext_schema_loaded(manifest, schema, loaded, w, cx);
        }
    });
}

fn open_ext_schema_loaded(
    manifest: ExtensionManifest,
    schema: ExtensionSettingsSchema,
    loaded: Map<String, Value>,
    w: &mut Window,
    cx: &mut App,
) {
    let (mut values, mut inputs) = (Map::new(), BTreeMap::new());
    for f in &schema.fields {
        let cur = loaded
            .get(&f.id)
            .cloned()
            .unwrap_or_else(|| f.control.initial());
        if f.control.is_value_bearing() {
            values.insert(f.id.clone(), cur.clone());
        }
        let spec = match &f.control {
            C::Color { .. } => Some((Some("#RRGGBB".into()), cur.as_str().unwrap_or(""), false)),
            C::Text { placeholder, .. }
            | C::LocalOrigin { placeholder, .. }
            | C::Url { placeholder, .. } => {
                Some((placeholder.clone(), cur.as_str().unwrap_or(""), false))
            }
            C::Secret { placeholder } => Some((placeholder.clone(), "", true)),
            _ => None,
        };
        if let Some((ph, init, masked)) = spec {
            let init = init.to_owned();
            let ent = cx.new(|cx| {
                let mut st = InputState::new(w, cx);
                if masked {
                    st = st.masked(true);
                }
                if let Some(p) = ph {
                    st = st.placeholder(p);
                }
                if !init.is_empty() {
                    st.set_value(init, w, cx);
                }
                st
            });
            inputs.insert(f.id.clone(), (ent, masked));
        }
    }
    let view = cx.new(|_| ExtSchemaEditor {
        ext_id: manifest.id,
        schema,
        values,
        inputs,
        saving: false,
    });
    let (body, sv) = (view.clone(), view.clone());
    open_modal_shell(
        ModalShellSpec {
            title: format!("{} · {}", manifest.name, t("settings.pref.customize")).into(),
            width_rems: 36.0,
            icon: Some((I::SlidersHorizontal, PillTone::Primary)),
            scroll: Some(("ext-schema-controls".into(), 32.0)),
            on_close: None,
        },
        Rc::new(move |_, _| body.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            let (saving, sv2) = (sv.read(cx).saving, sv.clone());
            modal_footer(
                None,
                vec![
                    CapsuleBtn::ghost("ext-schema-cancel", t("settings.addons.action.cancel"))
                        .off(saving)
                        .on_press(|_, w, cx| w.close_dialog(cx))
                        .into_any_element(),
                    CapsuleBtn::primary("ext-schema-save", t("settings.common.save"))
                        .busy(saving)
                        .on_press(move |_, w, cx| sv2.update(cx, |ed, cx| ed.save(w, cx)))
                        .into_any_element(),
                ],
                cx,
            )
        })),
        w,
        cx,
    );
}

impl ExtSchemaEditor {
    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let (mut next, mut secrets) = (self.values.clone(), Vec::new());
        for (id, (inp, is_secret)) in &self.inputs {
            let raw = inp.read(cx).value().to_string();
            if *is_secret {
                if !raw.is_empty() {
                    secrets.push((id.clone(), raw));
                }
                continue;
            }
            let val = Value::String(raw);
            if self
                .schema
                .fields
                .iter()
                .find(|f| f.id == *id)
                .is_some_and(|f| !f.control.accepts(&val))
            {
                toast::notify_warning(t("settings.error.save_setting"), w, cx);
                return;
            }
            next.insert(id.clone(), val);
        }
        self.saving = true;
        cx.notify();
        let (b, b2, eid) = (backend(cx), backend(cx), self.ext_id.clone());
        let task = run(cx, async move {
            b.spawn_blocking(move || -> anyhow::Result<()> {
                let caps = b2
                    .ext_host
                    .host_capabilities()
                    .ok_or_else(|| anyhow::anyhow!("caps unavailable"))?;
                let wk = WorkerKey::default_slot(&eid);
                caps.kv()
                    .set(&wk, EXT_SETTINGS_KV_KEY, &serde_json::to_string(&next)?)?;
                for (sk, sv) in secrets {
                    caps.secrets().set(&wk, &sk, &sv)?;
                }
                Ok(())
            })
            .await?
        });
        let weak = cx.weak_entity();
        crate::view::actions::complete_window(w, cx, task, move |res, w, cx| match res {
            Ok(()) => {
                crate::slot_host::invalidate_slots(cx);
                w.close_dialog(cx);
            }
            Err(e) => {
                if let Some(ed) = weak.upgrade() {
                    ed.update(cx, |this, cx| {
                        this.saving = false;
                        cx.notify();
                    });
                }
                toast::notify_error(t("settings.error.save_setting"), &e, w, cx);
            }
        });
    }

    fn choice_pills(
        &self,
        ix: usize,
        fid: &str,
        choices: &[Choice],
        multi: bool,
        val: &Value,
        lang: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let cur: Vec<String> = if multi {
            val.as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        } else {
            val.as_str().map(|s| vec![s.to_owned()]).unwrap_or_default()
        };
        let view = cx.entity();
        h_flex()
            .flex_wrap()
            .gap_1()
            .children(choices.iter().enumerate().map(|(ci, ch)| {
                let (v2, f2, cv, base) =
                    (view.clone(), fid.to_owned(), ch.value.clone(), cur.clone());
                let var = if cur.contains(&ch.value) {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                };
                cap_btn_xs(
                    ElementId::Name(format!("es-ch-{ix}-{ci}").into()),
                    var,
                    None,
                    tr(&self.schema, ch.label.resolve(lang), lang).into(),
                    move |_, _, cx| {
                        let next_val = if multi {
                            let mut list = base.clone();
                            if let Some(p) = list.iter().position(|x| x == &cv) {
                                list.remove(p);
                            } else {
                                list.push(cv.clone());
                            }
                            Value::Array(list.into_iter().map(Value::String).collect())
                        } else {
                            Value::String(cv.clone())
                        };
                        v2.update(cx, |ed, cx| {
                            ed.values.insert(f2.clone(), next_val);
                            cx.notify();
                        });
                    },
                )
            }))
            .into_any_element()
    }

    fn render_ctrl(
        &self,
        ix: usize,
        f: &ExtensionSettingField,
        label: &str,
        lang: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let val = self
            .values
            .get(&f.id)
            .cloned()
            .unwrap_or_else(|| f.control.initial());
        let (view, fid) = (cx.entity(), f.id.clone());
        match &f.control {
            C::Toggle { .. } => Switch::new(ElementId::Name(format!("es-tog-{ix}").into()))
                .checked(val.as_bool().unwrap_or(false))
                .on_change(move |v: &bool, _, cx| {
                    let (fid, on) = (fid.clone(), *v);
                    view.update(cx, |ed, cx| {
                        ed.values.insert(fid, Value::Bool(on));
                        cx.notify();
                    });
                })
                .into_any_element(),
            C::Number { min, max, step, .. } => {
                let (cur, lo, hi, st) = (val.as_i64().unwrap_or(0) as i32, *min, *max, *step);
                let step_btn = |tag: &str, ic: I, next: i32| {
                    let (v2, f2) = (view.clone(), fid.clone());
                    cap_btn_xs(
                        ElementId::Name(format!("es-num-{ix}-{tag}").into()),
                        CapsuleBtnVariant::Outline,
                        Some(ic),
                        SharedString::new_static(""),
                        move |_, _, cx| {
                            v2.update(cx, |ed, cx| {
                                ed.values
                                    .insert(f2.clone(), Value::from(next.clamp(lo, hi)));
                                cx.notify();
                            });
                        },
                    )
                };
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(step_btn("dec", I::Minus, cur - st))
                    .child(div().text_sm().child(cur.to_string()))
                    .child(step_btn("inc", I::Plus, cur + st))
                    .into_any_element()
            }
            C::Select { choices, .. } | C::Multiselect { choices, .. } => self.choice_pills(
                ix,
                &f.id,
                choices,
                matches!(f.control, C::Multiselect { .. }),
                &val,
                lang,
                cx,
            ),
            C::Text { .. }
            | C::LocalOrigin { .. }
            | C::Url { .. }
            | C::Color { .. }
            | C::Secret { .. } => self.inputs.get(&f.id).map_or_else(
                || div().into_any_element(),
                |(i, _)| Input::new(i).into_any_element(),
            ),
            C::Folder { .. } | C::File { .. } => {
                let is_file = matches!(f.control, C::File { .. });
                let shown: SharedString = val
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_owned().into())
                    .unwrap_or_else(|| t("settings.common.edit"));
                cap_btn_xs(
                    ElementId::Name(format!("es-pick-{ix}").into()),
                    CapsuleBtnVariant::Outline,
                    Some(if is_file {
                        I::FileArchive
                    } else {
                        I::FolderOpen
                    }),
                    shown,
                    move |_, w, cx| {
                        let rx = cx.prompt_for_paths(PathPromptOptions {
                            files: is_file,
                            directories: !is_file,
                            multiple: false,
                            prompt: None,
                        });
                        let (v3, f3) = (view.clone(), fid.clone());
                        w.spawn(cx, async move |cx| {
                            let picked = rx
                                .await
                                .ok()
                                .and_then(Result::ok)
                                .flatten()
                                .and_then(|v: Vec<PathBuf>| v.into_iter().next());
                            if let Some(p) = picked
                                && let Err(e) = cx.update(|_, cx| {
                                    v3.update(cx, |ed, cx| {
                                        ed.values
                                            .insert(f3, Value::String(p.display().to_string()));
                                        cx.notify();
                                    })
                                })
                            {
                                tracing::debug!("settings picker dropped: {e:#}");
                            }
                        })
                        .detach();
                    },
                )
                .into_any_element()
            }
            C::Button { action_id } => {
                let (eid, act) = (self.ext_id.clone(), action_id.clone());
                cap_btn_xs(
                    ElementId::Name(format!("es-btn-{ix}").into()),
                    CapsuleBtnVariant::Outline,
                    Some(I::Play),
                    label.to_owned().into(),
                    move |_, w, cx| {
                        crate::slot_host::run_palette_command_by_id(
                            eid.clone(),
                            act.clone(),
                            w,
                            cx,
                        );
                    },
                )
                .into_any_element()
            }
            C::Status { data_key } => {
                let text = data_key
                    .as_deref()
                    .and_then(|k| {
                        backend(cx)
                            .ext_host
                            .host_capabilities()?
                            .data_store()
                            .read_global(&self.ext_id, k)
                    })
                    .map_or_else(
                        || "-".to_owned(),
                        |v| v.as_str().map_or_else(|| v.to_string(), str::to_owned),
                    );
                Pill::tonal(text.into(), PillTone::Info).into_any_element()
            }
        }
    }
}

impl Render for ExtSchemaEditor {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = language();
        v_flex()
            .w_full()
            .gap_2()
            .children(self.schema.fields.iter().enumerate().map(|(i, f)| {
                let label = tr(&self.schema, f.label.resolve(&lang), &lang);
                let desc = f
                    .description
                    .as_ref()
                    .map(|d| tr(&self.schema, d.resolve(&lang), &lang));
                let ctrl = self.render_ctrl(i, f, &label, &lang, cx);
                v_flex()
                    .w_full()
                    .gap_1()
                    .p_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(row_between().child(div().text_sm().font_medium().child(label)))
                    .children(desc.map(|d| muted_xs(d, cx)))
                    .child(ctrl)
            }))
    }
}
