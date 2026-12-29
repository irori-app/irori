use super::*;

#[test]
fn parses_optional_scope_prefixes() {
    assert_eq!(
        parse_input("  ,tema "),
        ParsedInput {
            scope: ScopeFilter::Settings,
            text: "tema",
            full: ",tema",
        }
    );
    assert_eq!(
        parse_input(">refresh"),
        ParsedInput {
            scope: ScopeFilter::Commands,
            text: "refresh",
            full: ">refresh",
        }
    );
    assert_eq!(
        parse_input("#rpg"),
        ParsedInput {
            scope: ScopeFilter::Categories,
            text: "rpg",
            full: "#rpg",
        }
    );
    assert_eq!(
        parse_input("Jogar Hades"),
        ParsedInput {
            scope: ScopeFilter::PlayIntent,
            text: "Hades",
            full: "Jogar Hades",
        }
    );
    assert_eq!(
        parse_input("play hades"),
        ParsedInput {
            scope: ScopeFilter::PlayIntent,
            text: "hades",
            full: "play hades",
        }
    );
    // Bare verb without a target stays a normal query.
    assert_eq!(parse_input("play").scope, ScopeFilter::All);
}

#[test]
fn scores_accents_bilingual_keywords_and_help_threshold() {
    let appearance = FoldedEntry::build(
        "Aparência",
        Some("Appearance"),
        &[SharedString::new_static("theme colors")],
        None,
        None,
    );
    let q_no_accent = Query::new("aparencia").unwrap();
    let q_english = Query::new("appearance").unwrap();
    let q_typo = Query::new("aparencai").unwrap();
    assert_eq!(
        score_entry(EntryKind::Page, &appearance, &q_no_accent),
        Some(6200)
    );
    assert_eq!(
        score_entry(EntryKind::Page, &appearance, &q_english),
        Some(6200)
    );
    assert_eq!(
        score_entry(EntryKind::Page, &appearance, &q_typo),
        Some(2000)
    );

    let setting = FoldedEntry::build(
        "Atalho do iniciador rápido",
        Some("Quick launch shortcut"),
        &[SharedString::new_static("hotkey")],
        Some("Usa o portal do desktop para registrar o atalho."),
        Some("Uses the desktop portal to register the shortcut."),
    );
    // 2-char query never matches help text.
    assert_eq!(
        score_entry(EntryKind::Setting, &setting, &Query::new("po").unwrap()),
        None
    );
    // 3+ char query matches help text strictly below a game title match.
    let help_score =
        score_entry(EntryKind::Setting, &setting, &Query::new("portal").unwrap()).unwrap();
    assert_eq!(help_score, 2400);
    assert!(help_score < 4000);
}

#[test]
fn cycles_scopes_and_preserves_query_text() {
    assert_eq!(ScopeFilter::All.cycle(true), ScopeFilter::Settings);
    assert_eq!(ScopeFilter::Settings.cycle(true), ScopeFilter::Commands);
    assert_eq!(ScopeFilter::Commands.cycle(true), ScopeFilter::Categories);
    assert_eq!(ScopeFilter::Categories.cycle(true), ScopeFilter::All);
    assert_eq!(ScopeFilter::All.cycle(false), ScopeFilter::Categories);

    assert_eq!(rewrite_scope("hades", ScopeFilter::Settings), ",hades");
    assert_eq!(rewrite_scope(",hades", ScopeFilter::Commands), ">hades");
    assert_eq!(rewrite_scope("> hades", ScopeFilter::Categories), "#hades");
    assert_eq!(rewrite_scope("#hades", ScopeFilter::All), "hades");
    assert_eq!(rewrite_scope("", ScopeFilter::Settings), ",");
    assert_eq!(rewrite_scope(",", ScopeFilter::All), "");
}
