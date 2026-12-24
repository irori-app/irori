use super::*;

fn out(id: &str, current: bool) -> AudioOutput {
    AudioOutput {
        id: id.into(),
        name: format!("{id} speakers"),
        current,
    }
}

#[test]
fn names_the_output_in_use() {
    crate::register_catalogs();
    let ready = Outputs::Ready(vec![out("a", false), out("b", true)]);
    assert_eq!(output_name(&ready).as_str(), "b speakers");
    let none_current = Outputs::Ready(vec![out("a", false)]);
    assert_eq!(
        output_name(&none_current),
        t("bigpicture.overlay.output_unavailable")
    );
    assert_eq!(
        output_name(&Outputs::Failed("pactl is missing".into())),
        t("bigpicture.overlay.output_unavailable")
    );
    assert_eq!(output_name(&Outputs::Loading).as_str(), "…");
}

#[test]
fn switches_where_the_overlay_does() {
    assert_eq!(
        SWITCHES_OUTPUT,
        irori_core::overlay_support::Support::current().available,
        "Big Picture offers the overlay's output switching on the same systems"
    );
}
