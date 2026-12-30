use super::*;
pub(super) fn conditions(
    c: Conditions,
    make: impl FnMut(SharedString, Conditions) -> OptionButton,
) -> Row {
    condition_fields(c, false, make)
}

pub(super) fn condition_fields(
    mut c: Conditions,
    explicit: bool,
    mut make: impl FnMut(SharedString, Conditions) -> OptionButton,
) -> Row {
    let mut row = vec![];
    macro_rules! field {
        ($key:expr,$name:ident) => {{
            let v = c.$name;
            c.$name = match v {
                None => Some(true),
                Some(true) => Some(false),
                Some(false) => None,
            };
            let name = t($key);
            let label = if explicit {
                inspector::condition_label(name, v)
            } else {
                let flag = match v {
                    None => "○",
                    Some(true) => "✓",
                    Some(false) => "×",
                };
                format!("{flag} {name}").into()
            };
            let mut b = make(label, c);
            b.active = v.is_some();
            row.push(b);
            c.$name = v;
        }};
    }
    field!("bigpicture.activity.tab.media", media);
    field!("bigpicture.mods.tab.installed", installed);
    field!("bigpicture.activity.tab.achievements", achievements);
    field!("settings.addons.extensions", provider);
    let name = t("addons.scene.block.game.play_with.portable");
    let mut portable = make(
        if explicit {
            inspector::condition_label(name, c.below_rem.map(|_| true))
        } else {
            name
        },
        Conditions {
            below_rem: if c.below_rem.is_some() {
                None
            } else {
                Some(75)
            },
            ..c
        },
    );
    portable.active = c.below_rem.is_some();
    row.push(portable);
    row
}
