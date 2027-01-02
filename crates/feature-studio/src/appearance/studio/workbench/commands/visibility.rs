use super::*;
pub(super) fn conditions(
    c: Conditions,
    make: impl FnMut(SharedString, Conditions) -> OptionButton,
) -> Row {
    condition_fields(c, false, make)
}

pub(super) fn condition_fields(
    c: Conditions,
    explicit: bool,
    mut make: impl FnMut(SharedString, Conditions) -> OptionButton,
) -> Row {
    let mut row = vec![];
    let mut field = |name: SharedString, slot: fn(&mut Conditions) -> &mut Option<bool>| {
        let mut next = c;
        let value = *slot(&mut next);
        *slot(&mut next) = options::cycle(value, &[true, false]);
        let label = if explicit {
            inspector::condition_label(name, value)
        } else {
            let flag = match value {
                None => "○",
                Some(true) => "✓",
                Some(false) => "×",
            };
            format!("{flag} {name}").into()
        };
        let mut button = make(label, next);
        button.active = value.is_some();
        row.push(button);
    };
    field(t("library.collection.icon_group.media"), |c| &mut c.media);
    field(t("addons.label.installed"), |c| &mut c.installed);
    field(t("game.header.achievements"), |c| &mut c.achievements);
    field(t("settings.addons.extensions"), |c| &mut c.provider);
    let name = t("addons.scene.block.game.play_with.portable");
    let mut portable = make(
        if explicit {
            inspector::condition_label(name, c.below_rem.map(|_| true))
        } else {
            name
        },
        Conditions {
            below_rem: c.below_rem.is_none().then_some(75),
            ..c
        },
    );
    portable.active = c.below_rem.is_some();
    row.push(portable);
    row
}
