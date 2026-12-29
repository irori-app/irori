//! Fixed surfaces have two authored inputs. Desktop treats inset as a higher-priority
//! row gap, whereas the overlay consumes both inputs independently.
use super::{properties::limit_button, *};

impl Inspector<'_> {
    pub(super) fn fixed_spacing(
        &self,
        spec: scenes::SpacingSpec,
        facts: Facts,
        owner: bool,
    ) -> Row {
        let root = self.resolved;
        let block = root.first_of_kind(spec.block).unwrap_or(root);
        let layer = |node: &Node| {
            node.responsive(facts, self.variant)
                .map(|v| v.0)
                .unwrap_or_else(|| node.style.overlay(node.variant_style(self.variant)))
        };
        let root_gap = layer(root).gap;
        let inset = layer(block).inset;
        let spacing = spec.resolve(root_gap, inset);
        let padding = owner && spec.padding.is_some();
        let (range, current) = match (owner, spec.padding) {
            (true, Some(range)) => (range, spacing.padding),
            _ => (spec.gap, spacing.gap),
        };
        let gap_key = if spec.block == Kind::Rows {
            "settings.addons.layout.radius"
        } else {
            "settings.hud.layout.spacing_label"
        };
        let inset_key = "addons.scene.inset";
        let label = t(if padding { inset_key } else { gap_key });
        let field = |s: Style| if owner { s.inset } else { s.gap };
        let write = |request| {
            if owner {
                Style {
                    inset: request,
                    ..self.style
                }
            } else {
                Style {
                    gap: request,
                    ..self.style
                }
            }
        };
        let mut value = self.value(format!("{label} · {current} rem"), write(None), |s| {
            field(s).is_some()
        });
        let source = if !owner && spec.padding.is_none() && inset.is_some() {
            Some(if spec.block == Kind::Rows {
                super::label(spec.block)
            } else {
                t(inset_key)
            })
        } else if self.variant.is_none() {
            let node = if owner { block } else { root };
            node.responsive(facts, None)
                .and_then(|(_, source)| match source {
                    geometry::Source::Automatic(name)
                        if field(node.variant_style(Some(name))).is_some() =>
                    {
                        Some(variants::label(name))
                    }
                    _ => None,
                })
        } else {
            None
        };
        if let Some(origin) = &source {
            value.origin = Some(origin.clone());
        } else if owner && !padding && inset.is_none() && root_gap.is_some() {
            value.origin = Some(super::label(root.kind));
        }
        if let Some(request) = field(self.displayed).filter(|&n| n != current) {
            value.hint = Some(format!("{label} · {request} → {current} rem").into());
        }
        let step = |increase| {
            let sign = if increase { "+" } else { "−" };
            if let Some(origin) = &source {
                let mut b = OptionButton::new(sign, Action::ReadOnly, false);
                b.error = Some(origin.clone());
                return b;
            }
            let next = range.adjust(current, increase);
            if current == next {
                limit_button(increase, current, " rem")
            } else {
                self.set(sign, write(Some(next)))
            }
        };
        vec![step(false), value, step(true)]
    }
}

impl Inspector<'_> {
    /// These hosts project arbitrary requests to three visual sizes. Offer
    /// one button per actual result, including a reset to the inherited tier.
    pub(super) fn size_tiers(&self, hero: bool) -> Row {
        use irori_core::settings::Density;
        use irori_packs::home::{HomeSizing, Step};
        let field = |s: Style| if hero { s.height } else { s.gap };
        let request = field(self.displayed);
        let write = |v: Option<f32>| {
            if hero {
                Style {
                    height: v,
                    aspect: if v.is_some() { None } else { self.style.aspect },
                    ..self.style
                }
            } else {
                Style {
                    gap: v,
                    ..self.style
                }
            }
        };
        let (key, values) = if hero {
            ("addons.studio.height", [8., 12., 16.])
        } else {
            ("addons.studio.density", [0.25, 0.75, 1.25])
        };
        let mut row = vec![self.value(t(key).to_string(), write(None), |s| field(s).is_some())];
        for value in values {
            let (name, active) = if hero {
                let step = HomeSizing::hero_step(Some(value));
                let key = match step {
                    Step::Small => "settings.option.density.compact",
                    Step::Standard => "bigpicture.perf.standard",
                    Step::Large => "settings.option.density.spacious",
                };
                (t(key), step == HomeSizing::hero_step(request))
            } else {
                let density = scenes::cards::density(value);
                (
                    crate::labels::density(density),
                    density
                        == request
                            .map(scenes::cards::density)
                            .unwrap_or(Density::Comfortable),
                )
            };
            let mut b = if active {
                OptionButton::new(name, Action::ReadOnly, true)
            } else {
                self.set(name, write(Some(value)))
            };
            b.active = active;
            if active && let Some(authored) = request {
                b.hint = Some(format!("{} · {authored} rem", t(key)).into());
            }
            row.push(b);
        }
        row
    }
}
