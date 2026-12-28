// One manual check and a related regression for each entry in pack-fields.
// Some tests cover a whole component. The manual check isolates the chosen setting.
export type FieldCheck = {
  crate: string
  test: string
  en: string
  'pt-BR': string
}
export const fieldChecks = new Map<string, FieldCheck>()

function check(keys: string, crate: string, test: string, en: string, br: string) {
  const record = { crate, test, en, 'pt-BR': br }
  for (const key of keys.split(' ')) {
    if (fieldChecks.has(key)) throw new Error('Duplicate field check for ' + key)
    fieldChecks.set(key, record)
  }
}

check('targets',
  'irori-extensions-ui', 'inferred_targets_do_not_turn_assets_into_theme_choices',
  'Check which slots offer this pack. Select it in one slot and check the other five.',
  'Veja em quais espaços o pacote aparece. Selecione um deles e confira os outros cinco.')
check('requires_features',
  'irori-packs', 'required_features_and_optional_unknowns_have_distinct_outcomes',
  'Check a copy with an unknown requirement. The checker should name the key before installation.',
  'Valide uma cópia com um requisito desconhecido. O verificador deve indicar a chave antes da instalação.')
check('seed.background seed.surface seed.foreground seed.accent',
  'irori-ui', 'desktop_pack_applies_vivaldi_tokens_and_respects_user_overrides_and_fallback',
  'Compare text, panels and the main action in a full preview. Cancel to recover your colors.',
  'Compare o texto, os painéis e a ação principal na prévia completa. Cancele para recuperar suas cores.')
check('seed.mode controls.prioritize_system_scheme desktop.controls.prioritize_system_scheme',
  'irori-ui', 'derived_pair_matches_the_legacy_three_derivations',
  'Switch the system between light and dark while following the theme. Check which choice wins.',
  'Alterne entre claro e escuro no sistema enquanto segue o tema. Confira qual escolha prevalece.')
check('seed.highlight bigpicture.seed.highlight',
  'irori-ui-bigpicture', 'shared_and_independent_highlights_reach_focus_without_changing_buttons',
  'Move focus between covers, then compare the focus outline with the action button.',
  'Mova o foco entre as capas e compare o contorno da seleção com o botão de ação.')
check('bigpicture.seed.background bigpicture.seed.surface bigpicture.seed.foreground bigpicture.seed.accent bigpicture.seed.mode',
  'irori-ui-bigpicture', 'independent_big_screen_palette_falls_back_to_shared_seed',
  'Preview both screens. Remove the independent seed in a copy to see the shared palette again.',
  'Confira as duas telas. Remova a paleta independente em uma cópia para rever as cores comuns.')
check('controls.coloring_mode desktop.controls.coloring_mode',
  'irori-packs', 'derives_distinct_palettes_across_all_four_coloring_modes',
  'Keep the same accent and compare the navigation bar and panels between modes.',
  'Mantenha a cor de destaque e compare a barra de navegação e os painéis entre os modos.')
check('controls.accent_from_game_art desktop.controls.accent_from_game_art',
  'irori-ui', 'game_accent_is_local_and_yields_to_the_active_surface_and_the_user',
  'Open a game with artwork. Compare Play or Install with and without a personal accent.',
  'Abra um jogo com arte. Compare Jogar ou Instalar com e sem uma cor de destaque pessoal.')
check('controls.accent_saturation_cap desktop.controls.accent_saturation_cap',
  'irori-packs', 'prioritize_system_scheme_and_game_art_accent_with_saturation_cap',
  'Compare a vivid accent at 0 and 1 using the same game.',
  'Compare um destaque de cor intensa com os valores 0 e 1 no mesmo jogo.')
check('controls.contrast_boost desktop.controls.contrast_boost',
  'irori-packs', 'contrast_boost_and_alpha_override_enforce_wcag',
  'Use low contrast colors in a copy. Compare text on the same background at both limits.',
  'Use cores de baixo contraste em uma cópia. Compare o texto no mesmo fundo nos dois extremos.')
check('desktop.buttons.primary_background desktop.buttons.primary_foreground desktop.buttons.secondary_background desktop.buttons.secondary_foreground',
  'irori-ui', 'desktop_shortcuts_change_painted_tokens_and_yield_to_direct_colors',
  'Compare a primary action and a secondary action in a dialog, including their labels.',
  'Compare uma ação principal e uma secundária em uma janela de diálogo, incluindo os rótulos.')
check('desktop.surfaces.popover desktop.surfaces.muted desktop.surfaces.border desktop.colors',
  'irori-ui', 'desktop_shortcuts_change_painted_tokens_and_yield_to_direct_colors',
  'Open a menu over the library. Compare the menu, muted rows and outlines with the previous theme.',
  'Abra um menu sobre a biblioteca. Compare o menu, as linhas discretas e os contornos com o tema anterior.')
check('desktop.surfaces.panel desktop.card.border',
  'irori-ui', 'desktop_surfaces_are_independent_and_scoped',
  'Compare a raised panel and an unfocused cover. Move focus to the cover, then discard the trial.',
  'Compare um painel elevado e uma capa sem foco. Mova o foco para ela e descarte a prévia.')
check('desktop.sidebar.background desktop.sidebar.foreground desktop.sidebar.border',
  'irori-ui', 'desktop_shortcuts_change_painted_tokens_and_yield_to_direct_colors',
  'Expand the sidebar. Check text and the dividing line beside an unselected item.',
  'Expanda a barra lateral. Confira o texto e a divisória ao lado de um item sem seleção.')
check('desktop.sidebar.style desktop.layout.sidebar_style',
  'irori-extensions-ui', 'pack_layout_switch_preserves_local_values_and_updates_live',
  'Expand the sidebar in a wide window. Reduce the width, then turn off the theme setting.',
  'Expanda a barra lateral em uma janela larga. Reduza a largura e desligue o ajuste do tema.')
check('desktop.card.density desktop.layout.card_density',
  'irori-library', 'pack_layout_grid_reflows_on_preview_and_restores_without_a_settings_write',
  'Keep the window width fixed. Count the covers in a row and navigate down one row before cancelling.',
  'Mantenha a largura da janela. Conte as capas de uma linha e desça uma linha antes de cancelar.')
check('desktop.card.radius desktop.card.hover_lift',
  'irori-ui', 'pack_layout_card_geometry_respects_local_choice_and_motion',
  'Move the pointer on and off a cover. Compare its corners and movement with reduced motion on.',
  'Passe o ponteiro sobre uma capa e retire. Compare os cantos e o movimento ao ativar a redução de movimento.')
check('desktop.geometry.typography_scale desktop.layout.typography_scale desktop.geometry.border_width',
  'irori-ui', 'pack_surface_scales_desktop_without_changing_tv_or_user_zoom',
  'Read a long label on a bordered panel. Switch to Big Screen and back without changing zoom.',
  'Leia um rótulo longo em um painel com borda. Entre e saia do Big Screen sem alterar o zoom.')
check('desktop.geometry.radius desktop.geometry.radius_lg desktop.layout.corner_radius_scale',
  'irori-ui', 'desktop_shortcuts_change_painted_tokens_and_yield_to_direct_colors',
  'Compare the small corner on a control and the large corner of its panel.',
  'Compare o canto pequeno de um controle e o canto maior do painel.')
check('desktop.glass.opacity desktop.glass.tint desktop.glass.blur_px',
  'irori-ui', 'pack_surface_preserves_contrast_and_reduced_transparency',
  'Open a floating panel over artwork, then turn on reduced transparency and reopen the panel.',
  'Abra um painel flutuante sobre uma imagem. Ative a transparência reduzida e reabra o painel.')
check('desktop.hero.backdrop desktop.hero.dim desktop.hero.blur_px desktop.hero.fit desktop.layout.hero_backdrop',
  'irori-ui', 'hero_media_honors_local_opt_out',
  'Open the same game twice. Compare the banner with the theme enabled and with your own background setting.',
  'Abra o mesmo jogo duas vezes. Compare o banner com o tema ativo e com a sua preferência de fundo.')
check('bigpicture.layout_preset bigpicture.carousel_density bigpicture.spotlight_height',
  'irori-bigpicture', 'pack_home_legacy_geometry_controls_change_current_layouts',
  'Follow the theme on Home. Compare the banner and count the covers before and after the change.',
  'Siga o tema na tela inicial. Compare o banner e conte as capas antes e depois da mudança.')
check('bigpicture.covers.shape bigpicture.covers.size bigpicture.covers.corners',
  'irori-ui-bigpicture', 'cover_style_focus_knobs_and_big_picture_prefs_override_precedence',
  'On a shelf, inspect the same cover before and after changing the local shape setting.',
  'Em uma prateleira, confira a mesma capa antes e depois de alterar a preferência local de formato.')
check('bigpicture.covers.expand_focused_cover',
  'irori-ui-bigpicture', 'shelf_focus_stays_in_the_reserved_input_and_scroll_slot',
  'Focus a cover with wide art in Shelves. Move away and return with reduced motion enabled.',
  'Em Prateleiras, selecione uma capa com arte horizontal. Saia dela e volte com movimento reduzido.')
check('bigpicture.focus.style bigpicture.focus.scale bigpicture.focus.border_width_px',
  'irori-bigpicture', 'pack_home_reserves_fixed_focus_space_and_reacts_to_local_overrides',
  'Move across the first and last covers with a controller. Check that focus stays visible at both edges.',
  'Navegue entre a primeira e a última capa com o controle. Confira se o foco permanece visível nas duas bordas.')
check('bigpicture.shelves bigpicture.home.rows bigpicture.home.rows[].shelf bigpicture.home.rows[].hidden',
  'irori-bigpicture', 'experimental_shelves_collapse_empty_groups_and_preserve_focus_on_reset',
  'Compare the row order with and without a provider. Check where focus goes when a row is empty.',
  'Compare a ordem das linhas com e sem provedor. Confira para onde vai o foco quando uma linha fica vazia.')
check('bigpicture.auto_accent',
  'irori-ui-bigpicture', 'all_four_auto_accent_modes_behave_distinctly_with_wcag_compliance',
  'Alternate between two games with different artwork. Compare the buttons and the background.',
  'Alterne entre dois jogos com artes diferentes. Compare os botões e o fundo.')
check('bigpicture.surface bigpicture.accent',
  'irori-ui-bigpicture', 'derives_bp_surfaces_from_theme_seed_and_enforces_wcag_clamping',
  'Compare the Home panel and selected action with the same game in focus.',
  'Compare o painel da tela inicial e a ação selecionada mantendo o foco no mesmo jogo.')
check('bigpicture.osk_key',
  'irori-ui-bigpicture', 'pack_key_color_reaches_character_keys_but_not_focus_or_actions',
  'Open search with a controller. Move from a letter to an action key and back.',
  'Abra a busca com o controle. Vá de uma letra até uma tecla de ação e volte.')
check('bigpicture.glass_opacity',
  'irori-ui-bigpicture', 'pack_glass_reaches_sheet_and_keyboard_safely',
  'Open search over a bright image. Compare the panel behind the keyboard at both limits.',
  'Abra a busca sobre uma imagem clara. Compare o painel atrás do teclado nos dois extremos.')
check('desktop.wallpaper.kind desktop.wallpaper.color desktop.wallpaper.stops desktop.wallpaper.angle desktop.wallpaper.fit desktop.wallpaper.opacity desktop.wallpaper.dim desktop.wallpaper.blur_px',
  'irori-library', 'pack_wallpaper_paints_seedless_and_clears_on_discard',
  'Compare the library background at a fixed window size. Discard the trial and check the original image.',
  'Compare o fundo da biblioteca sem redimensionar a janela. Descarte a prévia e confira a imagem original.')
check('bigpicture.background.kind bigpicture.background.color bigpicture.background.stops bigpicture.background.angle',
  'irori-bigpicture', 'pack_wallpaper_tv_gradient_honors_local_switch',
  'Open Home with the background switch on, then off. Keep the same game in focus.',
  'Abra a tela inicial com a opção de fundo ligada e depois desligada. Mantenha o foco no mesmo jogo.')
check('bigpicture.background.fit bigpicture.background.opacity bigpicture.background.dim bigpicture.background.blur_px',
  'irori-ui', 'backdrop_resolver_handles_solid_gradient_image_game_art_and_legibility',
  'Keep the same image on Home. Compare the crop and the readability of the title, then restore the original.',
  'Use a mesma imagem na tela inicial. Compare o recorte e a leitura do título e restaure o original.')
check('desktop.wallpaper.path bigpicture.background.path',
  'irori-packs', 'wallpaper_rejects_missing_invalid_or_linked_files_and_bounds_work',
  'Check a copy with and without the local image. Review the diagnostic and restore the file.',
  'Confira uma cópia com e sem a imagem local. Leia o diagnóstico e recoloque o arquivo.')
check('desktop.font bigpicture.font assets.fonts',
  'irori-ui', 'pack_typeface_follows_two_slots_without_leaking_into_local_choices',
  'Preview accents and numbers on both screens. Switch back to the system font on one screen.',
  'Confira acentos e números nas duas telas. Volte à fonte do sistema em apenas uma delas.')
check('assets.preview',
  'irori-extensions-ui', 'installed_thumbnail_appears_only_for_the_reviewed_revision',
  'Install the ZIP and open its details. Close and reopen the sheet after replacing the pack.',
  'Instale o ZIP e abra a ficha. Feche e reabra a ficha depois de substituir o pacote.')
check('desktop.palette bigpicture.theme',
  'irori-packs', 'external_palettes_apply_in_development_after_install_and_on_restart',
  'Check the v1 colors before installation, after restarting and after adding an inline palette in a copy.',
  'Confira as cores v1 antes de instalar, depois de reiniciar e após incluir uma paleta no manifesto de uma cópia.')
check('desktop.game_page.version desktop.game_page.header desktop.game_page.banner desktop.game_page.align desktop.game_page.inspector_percent desktop.game_page.stack_below_rem desktop.game_page.regions desktop.game_page.regions[].block desktop.game_page.regions[].hidden',
  'irori-game', 'optional_regions_preserve_actions_focus_and_native_recovery',
  'Open a game page. Narrow the window, reach Play by keyboard and check that Back returns to the library.',
  'Abra a página de um jogo. Estreite a janela, vá até Jogar pelo teclado e confira se Voltar retorna à biblioteca.')
check('bigpicture.home.version bigpicture.home.hero bigpicture.home.density',
  'irori-ui-bigpicture', 'home_regions_opt_in_and_explicit_user_fields_win',
  'Enable Home regions. Compare Cinema with your local layout, then disable regions to restore it.',
  'Ative as regiões da tela inicial. Compare Cinema com o seu layout e desative as regiões para restaurá-lo.')
check('desktop.overlay.version desktop.overlay.radius_rem desktop.overlay.accent desktop.overlay.typography_scale',
  'irori-bp-overlay', 'protected_controls_do_not_accept_theme_styles',
  'Open Quick Access in a game. Compare the panel with the protected return and confirmation actions.',
  'Abra o Acesso rápido em um jogo. Compare o painel com as ações protegidas de retorno e confirmação.')
check('desktop.transitions.version desktop.transitions.open desktop.transitions.close desktop.transitions.focus desktop.transitions.content',
  'irori-bp-overlay', 'single_shot_no_idle_loop_or_repeat',
  'Open Quick Access, switch panels twice and close it. Repeat with reduced motion enabled.',
  'Abra o Acesso rápido, troque de painel duas vezes e feche. Repita com movimento reduzido.')
check('options',
  'irori-packs', 'all_destinations_apply_in_composition_without_mutating_the_original',
  'Change a creator option. Reopen the pack, reset the field and check the original file.',
  'Altere uma opção do autor. Reabra o pacote, restaure o campo e confira o arquivo original.')
