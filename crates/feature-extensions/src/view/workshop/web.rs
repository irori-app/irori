//! Deferred, local-only data binding. Samples stay in the editor, outside the project.
use super::*;
use dx::visual::{MAX_SAMPLE, SAMPLE_BODY, Source, Target};
use gpui_kit::{
    Task,
    component::{StyledExt as _, input::Input},
};
use serde_json::Value;

#[derive(Default)]
pub(super) enum Example {
    #[default]
    Waiting,
    Missing,
    Text(String),
    Chart(Vec<u16>),
    Progress(f32),
}

fn preview_sample(source: &Source, body: &str) -> Example {
    let Ok(responses) = source.responses(body) else {
        return Example::Missing;
    };
    let Some(value) = responses
        .get(source.sample_url())
        .and_then(|v| v.pointer(&source.pointer))
    else {
        return Example::Missing;
    };
    match source.target {
        Target::Chart => Example::Chart(
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .filter_map(|n| u16::try_from(n).ok())
                .collect(),
        ),
        Target::Progress => Example::Progress(value.as_f64().unwrap_or_default() as f32 / 100.0),
        _ => Example::Text(
            value
                .as_str()
                .map(|s| s.chars().take(80).collect())
                .unwrap_or_else(|| value.to_string()),
        ),
    }
}

pub(super) struct Wires {
    uri: Entity<InputState>,
    pointer: Entity<InputState>,
    sample: Entity<InputState>,
    _subs: Vec<Subscription>,
    task: Option<Task<()>>,
    pub(super) example: Example,
}

impl Wires {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Studio>) -> Self {
        let uri = cx.new(|cx| InputState::new(w, cx).placeholder("https://example.org/data.json"));
        let pointer = cx.new(|cx| InputState::new(w, cx).placeholder("/data/score"));
        let sample = cx.new(|cx| InputState::new(w, cx).default_value(SAMPLE_BODY));
        let mut subs = Vec::new();
        for (i, field) in [&uri, &pointer, &sample].into_iter().enumerate() {
            subs.push(cx.subscribe_in(field, w, move |this, input, event, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let Some(source) = &mut this.recipe.source else {
                    return;
                };
                let value = input.read(cx).value();
                match i {
                    0 => source.endpoint = value.chars().take(1025).collect(),
                    1 => source.pointer = value.chars().take(201).collect(),
                    _ => {}
                }
                this.result = None;
                this.refresh_sample(cx);
                cx.notify();
            }));
        }
        Self {
            uri,
            pointer,
            sample,
            _subs: subs,
            task: None,
            example: Example::Waiting,
        }
    }
    pub(super) fn body(&self, cx: &App) -> String {
        let sample = self.sample.read(cx).value();
        if sample.len() > MAX_SAMPLE {
            return String::new();
        }
        sample.to_string()
    }
}

impl Studio {
    pub(super) fn sync_web(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.wires.task = None;
        if let Some(source) = &self.recipe.source {
            for (input, value) in [
                (&self.wires.uri, &source.endpoint),
                (&self.wires.pointer, &source.pointer),
            ] {
                if input.read(cx).value().as_ref() != value.as_str() {
                    input.update(cx, |v, cx| v.set_value(value.clone(), w, cx));
                }
            }
            self.refresh_sample(cx);
        }
    }
    fn refresh_sample(&mut self, cx: &mut Context<Self>) {
        self.wires.example = Example::Waiting;
        let Some(source) = self.recipe.source.clone() else {
            return;
        };
        let body = self.wires.body(cx);
        // Drop the prior task on edit. Never queue synchronous parsing in a view.
        let worker = backend(cx);
        self.wires.task = Some(cx.spawn(async move |this, cx| {
            // Dropping this task cancels the timer before submitting a blocking job.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            let value = worker
                .spawn_blocking(move || preview_sample(&source, &body))
                .await
                .unwrap_or_else(|err| {
                    tracing::debug!("Studio sample worker closed: {err}");
                    Example::Missing
                });
            if let Err(err) = this.update(cx, |s, cx| {
                s.wires.example = value;
                cx.notify()
            }) {
                tracing::debug!("Studio closed during sampling: {err}");
            }
        }));
    }

    pub(super) fn web_form(&self, source: &Source, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let importer = self.recipe.layout == Layout::Import;
        let targets = if importer {
            [
                (Target::Summary, "addons.canvas.summary"),
                (Target::Publisher, "addons.canvas.publisher"),
                (Target::Developer, "addons.canvas.developer"),
                (Target::Rating, "addons.canvas.rating"),
            ]
        } else {
            [
                (Target::Metric, "addons.canvas.metric"),
                (Target::Progress, "addons.canvas.progress"),
                (Target::Chart, "addons.canvas.chart"),
                (Target::Text, "addons.studio.text"),
            ]
        };
        let mut target_row = h_flex().flex_wrap().gap_1();
        for (target, key) in targets {
            let b = Button::new(key)
                .small()
                .tab_stop(true)
                .rounded(CAPSULE_RADIUS)
                .label(t(key))
                .disabled(self.busy);
            let b = if source.target == target {
                b.primary()
            } else {
                b.outline()
            };
            target_row = target_row.child(b.on_click(cx.listener(move |s, _, w, cx| {
                s.revise(
                    |r| {
                        if let Some(src) = &mut r.source {
                            src.select(target)
                        }
                    },
                    cx,
                );
                s.sync_web(w, cx);
            })));
        }
        let hint = if importer {
            t("addons.canvas.import_hint")
        } else {
            t("addons.canvas.request_hint")
        };
        let field = if importer {
            t("addons.canvas.field")
        } else {
            t("addons.canvas.mapping")
        };
        let mut form = v_flex()
            .gap_1()
            .min_w_0()
            .child(
                h_flex().gap_2().child(Pill::neutral("GET".into())).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.wires.uri).disabled(self.busy)),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .text_color(c.muted)
                    .child(hint),
            )
            .child(div().mt_1().text_sm().font_semibold().child(field))
            .child(target_row)
            .child(
                div()
                    .mt_1()
                    .text_sm()
                    .font_semibold()
                    .child(t("addons.canvas.jsonpath")),
            )
            .child(Input::new(&self.wires.pointer).disabled(self.busy))
            .child(
                div()
                    .mt_1()
                    .text_sm()
                    .font_semibold()
                    .child(t("addons.canvas.sample")),
            )
            .child(Input::new(&self.wires.sample).disabled(self.busy))
            .child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .text_color(c.muted)
                    .child(t("addons.canvas.sample_only")),
            );
        if !source.valid_pointer() || source.origin().is_err() {
            form = form.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .text_color(c.danger)
                    .child(t("addons.canvas.invalid")),
            );
        }
        form.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn web_preview_never_uses_missing_or_incompatible_data() {
        let mut source = Source::for_layout(Layout::Request).unwrap();
        assert!(matches!(preview_sample(&source,SAMPLE_BODY),Example::Text(t) if t=="84"));
        source.select(Target::Progress);
        assert!(
            matches!(preview_sample(&source,SAMPLE_BODY),Example::Progress(p) if p>0.83 && p<0.85)
        );
        source.select(Target::Chart);
        assert!(matches!(preview_sample(&source,SAMPLE_BODY),Example::Chart(v) if v.len()==6));
        assert!(matches!(preview_sample(&source, "{}"), Example::Missing));
        assert!(matches!(preview_sample(&source, "}"), Example::Missing));
    }
}
