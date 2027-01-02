# Reproducing the scene checks

> Theme Studio in 1.7.1 edits and exports desktop designs only. Big Screen,
> Quick Access and overlay examples below describe the shared pack format.
> The desktop editor does not offer these targets. The native Big Screen
> interface retains its existing 1.7.1 behavior.

Use the same toolchain, feature selection, machine, fonts, driver and power mode on both revisions. Preserve the original profile. Use an independent output directory for each build or copy executables out with independent inodes. Record SHA-256 before and after measurement. Never benchmark a hard link into a Cargo target directory.

## Generate a control matrix and replay the sample packs

Use a fresh output folder. The matrix is a test of the two halves of an edit, including the reset. The example reopens the installed result in a child process using a temporary profile.

```sh
out=$(mktemp -d)
cargo test --locked --profile ci -p irori-ui-studio --lib registered_scene_matrix -- --nocapture --test-threads=1 > "$out/inspector.log" &&
    sed -n 's/^.*SCENE\t//p' "$out/inspector.log" > "$out/controls.tsv"
cargo run --locked --profile ci -p irori-packs --example scene_projects -- "$out/projects" --measure
```

Read `controls.tsv` by surface, block and field. The example column gives a real inspector request. An empty override inherits from the next applicable source. Consult the [native limits and event recipients](SCENES.md) for host defaults. The test rejects out-of-range inputs, repeats the projection without media and checks that clearing the change restores the source scene. It uses the editable registry, including new destinations that adopt an existing template.

- **projection** means a resolved rectangle, order or fixed spacing changed. **constraint** uses a second case, for example a 5% column at its minimum width. The example includes the initial constraints.
- **host order** checks the native Settings group order. **host-owned** marks a block without an editable geometry control in this sample. A protected control may still be visible.
- **playback** checks that a valid event produces matching prepared and projected playback. A group offers the union of its children's events.

Each project TSV records logical pixel bounds, reading order, focus rank (zero for non-interactive roles), authored text and the winning variant. It exercises 16, 24 and 32 px fonts, including one pixel on either side of 75 rem at 16 px. The comparison requires exact equality at equal scale. The saved slot must resolve on both desktop and Big Screen after process restart. Removing the pack must leave default slots and no installed pack. These are deterministic scene checks. Verify rendered text, clipping, actual focus, hit regions and transitions separately with GPUI and a real device.

## Local checks

From the repository root, run these commands. Use the merge base of the target branch in place of BASE_SHA. A contributor adding a screen can run the first command without a base to get immediate feedback.

```sh
python3 .github/scripts/check_theme_surfaces.py
python3 .github/scripts/check_theme_surfaces.py --base BASE_SHA
python3 -m unittest discover -s .github/scripts -p 'test_*.py'
python3 .github/scripts/check_architecture.py
python3 .github/scripts/pr_rules.py --check-i18n
cargo fmt --all -- --check
cargo test --locked --profile ci -p irori-packs --lib
cargo test --locked --profile ci -p irori-ui-studio --lib appearance::
cargo test --locked --profile ci -p irori-game --lib game_page_prefs_tests
cargo test --locked --profile ci -p irori-bigpicture --lib pack_home::
cargo test --locked --profile ci -p irori-bp-overlay --lib optional_artwork
cargo test --locked --profile ci -p irori-bp-overlay --lib held_direction
cargo test --locked --profile ci -p irori-ui-studio --lib off_overrides_group_motion
cargo check --locked --profile ci -p irori --no-default-features
cargo run --locked -p irori-packs --example scene_projects -- ./new-scene-samples
```

Use process isolation for the settings suite, for example `cargo nextest run --locked -p irori-settings`. Its backend shares a temporary settings directory inside a test process. Use a Cargo target directory below a workspace containing Cargo.toml for source-build detection. Run [the schema editor checks](../tests/editor/README.md) with the pinned Bun version and run `bun run scripts/check-addons.ts` in website.

The surface inventory is generated from feature declarations. A screen using an existing template must appear in the generated list, the common preset tests and the export loop without a Studio change. The PR rules compare against the base. For a new property add a native assertion proving its effect, including disabling it, and a preview assertion. Schema and registry checks alone cannot detect a host that reads but ignores a value.

## Game details and actual size

```sh
cargo test --locked --profile ci -p irori-ui-kit --lib components::overview
cargo test --locked --profile ci -p irori-ui-studio --lib inspect_game_at_target_size -- --test-threads=1
cargo test --locked --profile ci -p irori-game --lib game_scene_renders_achievements -- --test-threads=1
```

Try Orion with a fictional, uninstalled game, a cover and a banner. Compare 960 × 600 and 1280 × 800 at 16 px, 1280 × 800 at 24 px, and 2520 × 1080 at 20 px. Select Details, then use Layout preview and 1:1. Inspect the title, primary action, tabs, cards, timeline and inspector. Toggle installation, increase the text scale and pan both ways. Verify that the selected block remains reachable and that clicking the tab illustration selects Details. Check that closing preview restores the shell font size. Keep the app, drafts and user settings separate from benchmark profiles.

Compare positions relative to the scene root. For fit mode multiply distances by the target width divided by the measured canvas content width. For 1:1 check the root width directly. Record discrepancies larger than one logical pixel including wrapping, font metrics and density. Compare focus and interactions on the installed game page separately. The sample has no functional secondary actions. Captures in a software renderer do not validate input latency or power use on a handheld.

Em português, repita as quatro combinações de largura e fonte com o mesmo jogo e o mesmo idioma. Confira a ordem de Detalhes e Configurações com e sem instalação. Teste o deslocamento nos dois eixos em 1:1 e volte à visão geral. Compare a posição a partir da raiz da composição, desconte a escala da miniatura e investigue diferenças acima de um pixel lógico. Na página real, confira o foco, as ações e a presença de um único resumo de conquistas. Registre separadamente o que foi simulado.

## Orion walkthrough

Run from the workspace root with a disposable profile.

```sh
cargo test --locked --profile ci -p irori-ui-studio --lib orion_from_blank_with_controller -- --test-threads=1
```

GPUI dispatches simulated controller actions to visible, enabled controls. Text uses simulated keyboard input. Project controls use pointer clicks and simulated file dialogs. The test checks focus, cancellation and correction, linked component offsets, the portable width, reduced motion, the draft round trip and the installed ZIP. A fresh loader must reproduce both scene data and the prepared layout. Test relaunch, real file dialogs, IME and hardware input separately.

**Em português** — O roteiro Orion usa controle, teclado, cliques e diálogos simulados. Confere o foco, o cancelamento e a correção de texto, a posição das cópias, a largura portátil, o movimento reduzido, a reabertura do rascunho e a cena recompilada do ZIP instalado. Ainda é preciso testar o reinício do aplicativo, os diálogos reais, métodos de entrada e controles físicos.

### Reordering and text layers

```sh
cargo test --locked --profile ci -p irori-packs --lib scenes::motion::layout
cargo test --locked --profile ci -p irori-game --lib game_scene_moves_only_after_reorder -- --test-threads=1
```

The clock tests cover entry, movement in both directions, interrupted and small moves, retained controls and policy changes. The GPUI test checks the host cue and native action before and after reduced motion. For Orion, check the two caption positions at 53, 60, 80 and 140 rem. Overlay a caption on the title to verify the warning. On the native page record the actual root font size after drawing. The root can replace a temporary window override. At 1280 px with a 24 px root, expect the portable cover width of 25% after subtracting the gap.

Em Orion, confira as duas legendas em 53, 60, 80 e 140 rem. Aproxime uma delas do título até ver o aviso de sobreposição. Confirme a fonte efetiva depois de desenhar a janela. Com 1280 px e raiz de 24 px, a capa portátil deve ocupar 25% da largura após descontar o intervalo. Em Compacto, troque a capa de lado duas vezes em sequência. Confira se o efeito para e se a ação principal continua disponível. Repita com movimento reduzido.

## Host checks

1. On a 1280 × 800 window with a 16 px rem, set the menu Links maximum to 24 rem. Check the 384 px menu, switch to System and check the native 450 px panel. Press Back. Disable the layout and reopen the menu to check native sizing. Hold and reverse the directional pad. Selection must not replay the menu entry.
2. Start a game with an artwork block conditional on installation. Repeat with the opposite installation state. Check the skip action and status remain visible. Enable system reduced motion and check closing leaves no fading splash.
3. Offer an achievement with no picture. Verify the trophy when allowed, hide the artwork, then restore it. Keep the title throughout. Disable achievement notifications separately and check the host does not open.
4. In Showcase, select the cover, Page, Off. The group animation should still run on the other blocks. Reset this event. The inherited rule applies again. Switch to a different event and verify the preview follows the event highlighted by the controls.

The generated cases compare a visible inset or shared width change, native style, profile disable and reset for every declared role. They also compare group motion on the sample and host projection. Prove the actual widget behavior separately with GPUI bounds, focus and accessibility assertions.

### Prove the native spacing is applied

Run these tests on a clean profile. The Studio test measures the first two rows of each rail and the horizontal inset at five widths and three scales. The shell test measures actual navigation and settings controls, including group order, before and after removing the pack. The menu test checks the protected System tab as well. Each spacing assertion allows one logical pixel for rounding.

```sh
cargo test --locked -p irori-packs --lib rail_spacing
cargo test --locked -p irori-ui-studio --lib rail_spacing
cargo test --locked -p irori-bp-overlay --lib optional_artwork
cargo test --locked -p irori-ui-studio --lib every_registered_preview
cargo test --locked -p irori --bin irori native_rail_
cargo test --locked -p irori-bigpicture --lib menu_uses_profile_bounds
```

In a disposable checkout only, replace `.gap(rems(nav_gap))` in the shell sidebar with `.gap(rems(0.25))`. Leave the theme lookup intact. The lightweight screen registry should still pass. The native test must fail with `desktop.navigation gap` on the zero-gap case. Restore the line and rerun the test. Adding an inherited destination requires a policy. A destination using an existing editable template also needs a native consumer and an effect test. Regenerate the index and reference. Neither case requires a Studio screen list. Never expose a confirmation through an editable policy.

Em uma cópia descartável, fixe o intervalo da barra em 0,25 rem e mantenha a leitura do tema. O registro de telas continua válido. O teste do shell deve acusar `desktop.navigation gap` quando o tema pedir zero. Restaure a linha e repita. Para uma tela herdada, declare a política. Para uma editável que reutiliza um modelo, ligue o consumidor nativo e comprove o efeito. Regenere o índice e a referência. Confirmações permanecem protegidas.

## Measurement

1. Build both revisions with the same profile and strip flags. Record binary bytes and compressed sizes separately from samples and source. Use clean, temporary profiles for each run. Warm up once and alternate A/B then B/A for at least five pairs.
2. Use `IRORI_SAMPLE_GAMES=300 cargo test --profile ci -p irori-extensions-ui --lib preview_cycle_timings -- --ignored --nocapture --test-threads=1`. Repeat at 0 and 1000. Save the IRORI_PREVIEW records. They measure the catalogue preview with the authoring UI closed. Report median and p95 for 30 measured cycles after five warm-ups. Click-to-draw, redraw and discard have separate timers. Wall time in a simulated input handler is not physical display latency.
3. Run `measure_big_screen_inventory` in irori-ui-bigpicture, `measure_catalog_update_index` in irori-extensions-ui and `measure_share` in irori-packs with the same flags. Exclude warm-ups. Compare cold registration with subsequent navigation for 0, 1, 10 and 100 packs.
4. Open the Studio with the same fictional title, choose Compact, move the cover, select Expressive, play, discard and close. Check the sheet is released. Repeat 30 times after five warm-ups. Record resident and anonymous memory, textures, GPU memory, child processes and open descriptors. Record the CPU time and number of frames during 60 seconds idle with the editor open, then closed. A simulated dispatcher parked in a test cannot establish wattage or real compositor behavior.
5. Compare enabled layout and motion, layout only, and both off. On the reference device use fixed brightness, refresh rate and power limit. Record frame p95 and button-to-first-visible-response p95 separately. Target 16.7 ms at 60 Hz. Repeat after suspend and resume. Report any sustained growth or repeatable difference above baseline noise before release.

## Visual and accessibility matrix

| Scenario | How to check | Expected behavior |
| --- | --- | --- |
| Responsive breakpoints | 960×600, 1280×800, 1920×1080, 2520×1080 and 2560×720, each at 100, 150 and 200 percent. Repeat in light and dark and a long language. | The canvas reports the intended content width and zoom. No inaccessible controls. Test 1280 usable pixels at 16 and 18 px/rem across the 75 rem boundary. |
| Native comparison | Use equal sample data, root size, font, motion time and usable width. Remove only editor chrome. Record host and preview bounds and focus order. | Investigate any difference over 1 logical pixel. A schematic preview cannot establish parity. |
| Dynamic content | Remove the art, achievements or active provider and change install status. Use an empty library. | No orphan focus or duplicate play button. Static controls stay usable. |
| Motion | Test each event at start, midpoint, interruption and completion. Reverse direction while holding a button. Delay an older image response. | The last selection wins. No stale callback or delayed command. |
| Recovery | Cancel a trial, repeat and keep it. Kill the process during a disposable trial and reopen. Start in safe mode. | The last confirmed look remains available. No new permission and no lost archive. |
| Profile isolation | Save a different side and intensity for desk, handheld and TV. Switch, restart, reset an override and compare archive hashes. | Each opt-in survives independently. No secrets, paths, accounts or profile names in a ZIP. |
| Access | Use keyboard, mouse, controller, touch where available and a platform screen reader. Toggle reduced motion mid-event and enable contrast and opaque surfaces. | Focus and hit targets stay aligned. Critical controls never disappear. |

Repeat native launch, recovery and accessibility on Linux, Windows, macOS and physical Steam Deck. Save OS version, display scale, hardware and driver. Have five first-time users create, export and reimport independently with the guide. Record times, questions, errors and abandonments. At least four should finish in five minutes. Ask three independent authors to create distinct designs, compare widths, edit motion and restore a saved project without JSON. Repeat with new participants after usability fixes.

## Virtualized grids and focus

Run the following GPUI and geometry checks with a disposable profile. The first uses 1,000 in-memory games and verifies the next row, pointer selection on its second cover and the absence of the last offscreen cover. The second checks geometry with a theme and after restoring defaults. The third checks the same visible pair of installed and uninstalled games through a live scene change and the user's store badge preference.

```sh
cargo test --profile ci -p irori-bigpicture --lib themed_grid_pointer_and_vertical_focus
cargo test --profile ci -p irori-bigpicture --lib scene_library_spacing
cargo test --profile ci -p irori-library --lib focus_view_renders_store_badges
cargo test --profile ci -p irori-ui-bigpicture --lib scene_library_keeps_one
cargo test --profile ci -p irori-bigpicture --lib tile::scene_tests
```

For a manual pass, allow store badges and put two games with different installation states next to each other. Toggle the example's installed condition on Badges and switch off layout. Check the native presentation returns. Navigate across Home collections, installed games and contributed shelves with distinct Select rules. Hold a direction and release it. The next distinct input should play its own effect, with no animation replay on idle. Repeat using reduced motion. Compare the real device to the test view, especially at 200% zoom.

## Cover geometry regression

The registered Desktop and Big Screen features expose pure row measurements through `DesktopCards` and `ScreenCards`. Keep host-specific calculations in their native layout modules. Avoid reading a game collection, opening a store or retaining a window in these callbacks. Studio obtains the target rem from the selected surface, resolves the plan before fitting the panel, subtracts an inset once and draws at most 64 sample covers. This cap does not affect the library.

```sh
cargo test --locked --profile ci -p irori-bigpicture --lib scene_library_spacing_controls_draw_and_navigation_together
cargo test --locked --profile ci -p irori-library --lib pack_layout_grid_reflows_on_preview_and_restores_without_a_settings_write
cargo test --locked --profile ci -p irori-packs --lib studio_clips_real_columns_without_charging_insets_twice
cargo test --locked --profile ci -p irori-ui-studio --lib target_width_uses_one_zoom_and_an_exclusive_portable_breakpoint
```

For Big Screen, the second unfocused square cover has a two-rem inset and gap. Compare its rendered bounds in the GPUI window with the provider's prediction within one logical pixel, then turn the layout off and verify navigation. For Desktop, use the measured body width with the drawer closed, change density during preview and compare column count and tile width after layout settles. Run the display matrix again if the provider, fit transform, typography or insets change. These checks exercise the callback and representative bounds. Full screenshot comparison requires identical content, font, usable area and scaling on both surfaces.

## CI coverage for an added screen

Run these tests locally before and after registering a route or an internal section.

```sh
python3 -m unittest discover -s .github/scripts -p test_theme_surfaces.py
python3 -m unittest discover -s .github/scripts -p 'test_ci*.py'
cargo test --locked --profile ci -p irori-ui-studio --lib every_registered_preview_renders_and_restores
cargo test --locked --profile ci -p irori-ui-studio --lib rail_buttons_change_the_native_measurement
cargo test --locked --profile ci -p irori-packs --lib scenes::rail
```

The picker test obtains its list from the generated offline catalog, in place of platform-specific feature startup. Every editable destination automatically joins the five sizes at 100%, 150% and 200%. The test measures GPUI bounds and the available controls, restores the draft and compares profile slots. For each rail it also compares the drawn region to the host projection. A separate edit test goes from the default to each adjacent width and back through the actual inspector commands.

Keep the feature's own integration test for its real window, controller behavior and recovery. The generated fixture does not initialize every native feature or compare GPU screenshots. Raw GPUI entry points, missing registrations and discarded lookups are reviewed separately from geometry. Activating required checks in repository branch rules is a separate administrative action.

## Appearance profiles

Run with an isolated home. These checks use temporary packages and a simulated GPUI window.

```sh
cargo test --locked --profile ci -p irori-extensions-ui --lib slots_prefs -- --test-threads=1
cargo test --locked --profile ci -p irori-services --lib settings::tests -- --test-threads=1
```

1. Open the same installed theme in Mesa, Portátil and Sofá. Change one cover override, switch profiles and cancel. Compare the settings on disk and the installed manifest.
2. Repeat, apply and reopen. Check the other two profiles, the default value and the system motion preference. A profile can retain a custom intensity such as 35%. Reset the side without changing density or intensity.
3. In a second window change the current look before confirming the first dialog. Confirm the conflict leaves the second edit intact. Verify a failed write leaves the list unchanged. Start a trial between drawing and clicking a layout switch. Discard should leave the saved look intact.
4. On hardware check the full screen list, scrolling, focus, touch and return from editing a screen at handheld size and with large text. Record assistive technology and power measurements separately.

## Checking scene properties

Run these checks in a disposable profile. The first compares the prepared preview to game geometry after each independent edit, a JSON round trip and a reset. The second measures the actual GPUI stage, banner and primary action. The third exercises the inspector for linked grids, stacks and single-column projects.

```sh
cargo test --locked --profile ci -p irori-packs --lib scenes::tests::properties
cargo test --locked --profile ci -p irori-game --lib decorative_offsets_use_the_rendered_stage
cargo test --locked --profile ci -p irori-ui-studio --lib workbench::commands::tests
```

For a negative control, in a disposable checkout only, change the grid's column count to a constant two in `crates/packs/src/scenes/geometry.rs`. The first command should fail with `desktop.game/grid: columns had no visible effect`. Restore the expression and repeat. Keep the route inventory checks too. The geometry test exercises game layouts and cannot verify an unrelated host's drawing code.

Para verificar a pilha na página do jogo, use Cinema, proporção 1,8 na pilha e recuo de 1 rem. Ajuste o banner para 8 rem de altura e mova-o entre 0%, 50%, 100% e 0%. O banner deve percorrer o espaço interno disponível e voltar ao início. A ação principal deve conservar sua posição. Em Compacto, envolva a capa em uma linha com um único item e troque o lado. A coluna inteira deve mudar de lado em tela larga. Teste também um projeto em coluna sem divisão lateral e confira a ausência dessa escolha no perfil.

## Linked components and controller focus

Run the scene property checks above, then exercise the inspector with keyboard or controller input.

```sh
cargo test --locked --profile ci -p irori-ui-studio --lib portable_controller_steps
```

1. Link the Compact cover and edit its Portable instance. Change only alignment. Verify the maximum stays at 7 rem. Change the shared limit and confirm the instance follows. Override just the limit locally, reset that field and detach the instance. Check size and alignment after reopening the draft.
2. Start at zero inset. Focus plus and confirm twice without moving. Expect 0.5 rem and two undo steps. Repeat at the upper limit with minus. Confirm that visibility reset leaves other fields intact.
3. Center a smaller Cinema banner in its stack with both coordinates unset. Expect 50% on each axis. Change X to 55%, then reset it. Y should stay at 50%. Align to End and decrease Y once. Expect 95%.
4. Repeat at 960 × 600, with larger text and in a light theme. Compare the inherited labels, field focus and reset action. A software-rendered capture cannot verify physical controls or a screen reader.

Com controle, pressione duas vezes o botão de aumentar o recuo a partir de zero. O valor deve chegar a 0,5 rem. Desfaça as duas etapas. Em Portátil, mude o alinhamento da capa vinculada e confira a largura máxima herdada de 7 rem. Em Cinema, centralize o banner sem definir as coordenadas. Ao aumentar X uma vez, confira X em 55% e Y em 50%.

## Project sources and copy permission

Use an empty test profile. Install two local visual packs. Give one a v2 manifest with `allow_remix` set to true and omit the field from the other one. Keep their palettes visibly different. Record settings and both manifest hashes before starting.

```sh
cargo test --locked --profile ci -p irori-packs --lib share::studio -- --test-threads=1
cargo test --locked --profile ci -p irori-ui-studio --lib project_sources_keep -- --test-threads=1
```

1. Select a different pack on each side. Open Project and compare the restricted side to Aurora. Switch the two sources and repeat in Share appearance. Compare the ZIP to the allowed layout, palette and motion. Check that file references, profile names and the permission flag are absent. With both sides restricted, expect two built-in appearances.
2. Enable just layout, just motion, then both. Check that motion alone retains only surface rules. Compare Current with Copy theme. In the latter, remove or update a pack before selecting it. If permission is gone, the current draft must stay intact.
3. Start each model from Project, then change only one surface in Layout. Clear the name, request another model and confirm without moving the focus. The original edits should remain. Repeat with the keyboard and a physical controller at handheld size.
4. Inspect the first and last entries of a long copy list. Verify wrapping, ID hints and accessible labels. Save and reopen a draft, export it, and check the original hashes and settings. Run the hardware matrix separately.

No perfil de teste, combine um tema com autorização de cópia e outro sem ela. Inverta os lados e confira o aviso, a alternativa Aurora e as escolhas locais. Compare Projeto e Layout, cancele uma substituição e verifique se o rascunho anterior continua intacto. Repita com controle e com teclado.

## Test a theme update and return to the original

```sh
cargo test --locked --profile ci -p irori-packs --test scene_releases
cargo test --locked --profile ci -p irori-ui-studio --lib project_release_steps
```

The first suite reads legacy packs, rejects unsupported requirements before installation and recreates the pack reader and serialized settings in two fresh directories. The second drives the Project panel with simulated inputs, checks target sizes and compares the review to the ZIP. Test a full application restart separately on the target system.

1. In a disposable profile, install Solstice `0.1.0` with layout enabled. Save a Portable look with motion off. In Desk, choose cover on the right and intensity 25. Keep both ZIPs and your backup outside the profile.
2. Try importing `0.2.0` over the same ID. Expect a conflict with the original unchanged. Cancel. Only in this disposable profile, explicitly remove the old pack, install the other ZIP and select it again. The update withdraws the side option. Expect the author's order and intensity 25 in Desk. Portable uses the new default intensity 40 with motion still off.
3. Repeat the explicit switch back. Check the restored side and both looks after restarting. Repeat in a fresh directory starting with the newer version. For a real library, test the ZIP and the recovery copy in isolation before making any changes.

**Troca e recuperação em um perfil descartável.** Guarde os dois ZIPs e a cópia de segurança fora do perfil. Comece com Solstice `0.1.0`. Ative o layout. Salve Portátil com movimento desligado e Mesa com capa à direita e intensidade 25. A tentativa de importar `0.2.0` sobre o mesmo ID deve falhar mantendo o original. Cancele. Só no perfil descartável, remova a versão instalada, importe o outro ZIP e selecione o tema novamente. Em Mesa confira a ordem definida pelo autor e a intensidade 25. Em Portátil o novo padrão é 40 e o movimento continua desligado. Repita a troca de volta e confira a posição da capa e os dois perfis após reiniciar. Repita em uma pasta vazia começando pelo ZIP mais recente. Os testes acima recriam os leitores e simulam entradas. O reinício do aplicativo exige uma sessão gráfica.

## Compare two scene revisions

1. Run `cargo test --locked -p irori-ui-studio comparison_uses_the_project_origin_and_live_scenes` in a fresh test profile. Start a complete Compact project while the active appearance has no scenes. Apply Cinema only on the game page. Check the cover under Before in both Layout and Compare. Only After should have a banner.
2. On a 960 × 600 display, use the directional pad to scroll both samples and move to another screen. Go back with the opposite direction. Undo, redo, open the palette, then return to Layout. The chosen block and the project should remain unchanged.
3. Reset the composition. Compare should still offer the original scene. The edited side should identify classic regions. With no compositions on either side, verify the palette choices for the enabled scope.
4. Use the portable target and zoom to inspect line wrapping. Confirm both sides show the same target in pixels, use the original and current typography respectively and do not invoke real game actions. Reopen the saved draft, compare again, test the ZIP locally and confirm that the installed profile remains active.

Em português, abra **Compacto** e troque apenas a página do jogo para **Cinema**. Confira a capa em **Antes** e o banner em **Depois**. Use o direcional para rolar e trocar de tela, desfaça, refaça e confira as duas paletas. Restaure a página e confirme o aviso **Regiões clássicas** só no lado restaurado. Repita com texto ampliado, reabra o rascunho e teste o ZIP sem alterar o perfil ativo.

### Checking redraws in Compare

Run `cargo test --locked -p irori-ui-studio comparison_reuses_only_unchanged_samples`. Warm up the view for three frames. Request five ordinary draws at the same size. The surrounding sheet can redraw while the samples reuse the last measured frame. Then scroll, resize, notify the display settings, undo and leave Compare. Check that the first three actions update the view and that undo and exit release the old pair. For a visual check, compare both samples after a full window refresh with their pixels after the five ordinary draws. Repeat in light mode, with larger text, on a narrow screen and with one side reset to classic regions.

Report forced refreshes separately. GPUI deliberately redraws nested views on a full refresh. The elapsed time in a test process cannot establish hardware frame rate, input latency or idle power.

Em **Comparar**, aqueça a tela por três quadros. Capture uma imagem após a atualização completa da janela e outra após cinco desenhos comuns sem mudar o conteúdo. As duas devem coincidir. Role as amostras, redimensione a janela e mude a escala do texto. Confira se as duas colunas acompanham cada mudança. Desfaça uma edição, saia e volte à comparação. Verifique se as versões antigas foram liberadas e o perfil continua intacto. Registre à parte os tempos de atualização completa e de desenho comum. Meça fluidez, latência e consumo no aparelho.

## Project commands and assistive technology

Run `cargo test --profile ci --locked -p irori-ui-studio --lib project_commands_keep` with a disposable profile. It clicks after five ordinary draws. It covers inserting the copy chooser above the version controls, wrapping through 100 themes, cancelling a replacement with the controller and leaving the page. It checks the accessibility tree when the window is actively building one.

1. Open Project at 960 × 600. Toggle permission to restore files, select Minor, open the list of themes and go back one from the first entry. Press Patch. Confirm that the edited version is 0.2.1 and the selection belongs to the new row. Open a different starter, cancel replacement and check the project again.
2. Repeat with a screen reader attached. In Project confirm that the controls retain their names, click and focus actions without moving the pointer or resizing. Check the version read aloud before and after changing it. Navigate to Layout, Compare and back. Test attaching and disconnecting the reader while the editor stays open. Record keyboard focus and announcements separately from the visible selection.
3. For an instrumented run, check `Window::is_a11y_active()` in the frame. Compare the node roles, names and actions from `Window::debug_a11y_tree_json()` on an initial full refresh, three ordinary draws and a final refresh. A stable number of tab stops alone can hide missing buttons. Use fictional data and keep raw debug trees private.
4. For performance tests run without an active reader and verify that state before sampling. Measure unchanged draws, moving the focus followed by a draw, and full refreshes separately. Alternate revisions, discard warm-up, and use separate build outputs for each accessibility configuration. Frame data from an instrumented test cannot establish physical input latency.

### Projeto com tecnologia assistiva

Execute o teste acima em um perfil descartável. Abra Projeto em 960 × 600. Alterne a permissão de restaurar arquivos, escolha Melhoria e abra a lista de temas. Volte um item a partir do primeiro, escolha Correção e confira 0.2.1. Inicie outro modelo, cancele a substituição com o controle e confira se a edição foi preservada.

Repita com um leitor de tela. Confira nomes, ações e o número anunciado depois de cada alteração. Passe por Layout e Comparar e volte. Conecte e desconecte o leitor com o Studio aberto. Registre a fala e o foco do teclado separadamente. Para a verificação automatizada, compare os nomes e as ações da árvore do primeiro quadro, de três desenhos comuns e de uma atualização completa. A contagem de paradas de tabulação pode permanecer igual mesmo quando faltam botões.

Confirme se o leitor está ativo em cada ensaio e separe os diretórios de compilação. Para medir o desenho sem leitor, confira o estado da janela antes de começar. Registre separadamente desenho comum, navegação seguida de desenho e atualização completa. Use dados fictícios e mantenha os registros detalhados da árvore no ambiente de teste.

### Stable text when selection moves

Capture the first draw immediately after each of Page Down, Right, Enter and Up, then compare each with five additional ordinary draws at the same size. Check 960 × 600, 1280 × 800, 1440 × 900 and 1920 × 1080 with localized labels. At double pixel density a different layout origin can move text by one physical pixel even when the button bounds remain identical. Include changed and unchanged rows.

Em Projeto, capture o primeiro desenho após Page Down, Direita, Enter e Cima. Compare cada captura com a imagem após cinco desenhos comuns sem outra entrada. Examine também o texto dentro dos botões. A posição das bordas pode continuar igual mesmo quando as letras se deslocam um pixel físico.

## Simple mode and controller reachability

Run in a disposable profile. The first group checks density cycling, independent resets, inherited highlights and nested scrolling. The second test exercises the existing keyboard shortcut, drag, undo, redo and archive review.

```sh
cargo test --locked --profile ci -p irori-ui-studio --lib orion::simple
cargo test --locked --profile ci -p irori-ui-studio --lib studio_composition_undo
```

Test at 960 × 600, 800 × 600, 1280 × 800 and 720 × 480. In Compact, select the root, move to the last command and go up to Density. Check that the selected button is fully visible in the inspector and the dialog, above the footer. The caption alone does not establish visibility. Return to the first command. Scroll manually and check that an idle frame does not pull the view back. Repeat with a physical controller and a screen reader. The automated tests use simulated input.

**Em português** — Com o perfil de teste, abra Compacto e escolha a linha principal. Vá até o último comando e suba para Densidade. Confira o botão inteiro acima do rodapé, inclusive quando a linha quebrar. Passe por todas as densidades duas vezes. O botão deve continuar selecionado quando o espaçamento voltar a aceitar edição. Volte ao primeiro comando. Role manualmente e confira se o painel permanece na posição escolhida. Repita com controle físico e leitor de tela. Os testes automatizados usam entrada simulada.

## Layout commands after an ordinary redraw

Run `cargo test --locked --profile ci -p irori-ui-studio --lib layout_commands_reuse_only_unchanged_controls`. From Compact, choose Cinema, undo and redo. Switch between Simple and Advanced at 960 × 600 and 1440 × 900. Open Compare. Verify the project is unchanged by switching modes. Repeat with a screen reader connected.

The command rows use the same measured view as Project. Changing the available size, scale, font, theme, action, label or enabled state requires a fresh measurement. Moving focus onto a menu button reactivates the whole menu so the dialog can bring the current button into view. The inspector and its drag targets remain live. When accessibility is active, all command rows must rebuild their accessible controls on every frame. The test checks this branch only when the window reports active accessibility. A simulated tree cannot validate spoken feedback.

**Conferência manual.** Em Compacto, escolha Cinema. Desfaça e refaça. Mude o tamanho da janela e alterne entre Simples e Avançado. Abra o seletor de telas e volte. Confira os nomes, a indicação de seleção e o estado de Desfazer e Refazer com o leitor de tela. Use as setas para sair do menu e voltar a ele. Confira se o controle escolhido permanece visível e se cada confirmação aplica uma única alteração.

## Compact advanced layout

Run `cargo test --profile ci -p irori-ui-studio --lib orion::compact`. At 720 × 480, walk to the last inspector control, switch areas with the triggers and return with Page Down. Check both the command and its scroll offset. At 800 × 600, enter the tree with the D-pad and select a block by pointer. Select the title on the canvas and follow it back through the inspector. Widen the window with the field still focused.

For a large type check, set the theme's font size to 24 px at 1280 × 800 and verify the effective rem **after** drawing. The root reapplies the theme during render. A window override alone can leave the actual controls at 16 px. Pan the 1:1 preview, switch twice and check that the offset survives. At 2560 × 720 and 32 px per rem, check that the canvas stays visible above the footer. Repeat on hardware with touch, a controller and a screen reader.

**Conferência manual.** Em 720 × 480, vá até o último ajuste do inspetor. Alterne entre as áreas com os gatilhos e retorne com Page Down. Confira foco e rolagem. Em 800 × 600, entre na árvore com o direcional e selecione um bloco com o mouse. Clique no título na prévia e volte à árvore pelo inspetor. Aumente a janela com o campo em foco.

Em 1280 × 800, configure a fonte do tema em 24 px. Confira o tamanho efetivo depois do desenho. A janela reaplica a fonte do tema durante a renderização. Desloque a prévia em escala 1:1 e confirme que o deslocamento permanece ao mudar de área e voltar. Em 2560 × 720 e 32 px por rem, confira se a prévia permanece visível acima do rodapé. Repita em aparelho físico com toque, controle e leitor de tela.

## Pointer and directional edits

Run the focused tests with a disposable profile.

```sh
cargo test -p irori-ui-studio --lib orion::moves -- --test-threads=1
```

1. On the Compact game page, drag the resize handle across several values. Check that the temporary drawing changes while the document and installed profile stay unchanged. Compare the cover bounds before and after releasing at the same point. Verify one undo and one redo.
2. Return to the starting point, press Escape, use Back, release outside the canvas and change modes in separate attempts. Check selection, width and the absence of a stale guide. Drag a parent onto a descendant. Reject the cycle without changing the selection.
3. Move actions above the cover. Verify the projected order before releasing. Repeat with directional controls. Hold Confirm at the first and last positions and check the reason shown. Move the cover to another column, resize it, hide it and reset visibility alone.
4. Wrap a row in a column and a grid. Check spacing, padding, alignment, aspect and width limits. Duplicate a decorative layer. Try duplicating a unique block and hiding an essential one. Check the disabled controls and their reasons.

Em um perfil descartável, compare o desenho durante o arraste com o resultado ao soltar. Repita com Esc, Voltar, retorno à origem, troca de modo e soltura fora da área. Confirme uma única entrada por gesto aceito e nenhuma por cancelamento. Pelo direcional, teste limites de ordem, mudança de coluna, largura e restauração da visibilidade. Confira as explicações ao tentar duplicar uma ação nativa ou esconder um bloco obrigatório. Eventos simulados não substituem a validação com controle físico.

## Responsive preview and authored conditions

Run the Studio viewport cases and the pack property cases with a disposable profile.

```sh
cargo test --locked -p irori-ui-studio --lib orion::viewport
cargo test --locked -p irori-packs --lib scenes::tests::properties
```

- At 16 px per rem and 100% zoom, step across 1199, 1200 and 1201 px. Confirm the actual positions of the cover column and details. Repeat with a larger font and use the effective width in rem.
- Switch between a 32:9 preset and a 16:10 preset at the same typed width. Drag the slider after typing. Cancel an invalid value and check focus at 720 × 480. A size change must preserve the prepared scene, undo stack and active profile.
- Clear and reapply the last style of a named variant. Switch back to automatic preview. Hide media, then test missing achievements, an uninstalled game and a disabled provider separately. Confirm that only the corresponding fact changes.
- Check the physical controller, assistive reader and final host in a graphical session. Simulated GPUI events and fictional content alone do not establish usability or frame time on a handheld.

Em um perfil de teste, repita os passos de [mudança de layout](SCENES.md) usando os botões de um pixel e o controle deslizante. Cancele uma largura inválida e confira a volta do foco em 720 × 480. Restaure e reedite uma variante personalizada. Simule separadamente a ausência de mídia, a falta de conquistas, o jogo desinstalado e o provedor desativado. Confira a tela final com controle físico e leitor de tela antes de concluir o aceite.

## Interrupted previews and game switches

1. In Advanced mode, select the cover and give it an expressive selection effect. In Motion, play slowly and pause. Change tabs, save the draft or hide the window. Reopen Motion. The sample stays at rest until a new request. Pause while stopped must leave it stopped.
2. In Big Screen, switch games, reverse direction before the 80 ms artwork delay and then change tabs. Focus must move immediately. The final game owns the art. Delayed replies must not revive a transition. Try two games with the same artwork, one with no art and a slow image.
3. Enable reduced motion in the middle of a switch. The old layer must be gone on the next draw. Turning effects on again must not repeat the previous event. The cache may keep warm images under its own budget.
4. Repeat on a real display with the window hidden, minimized and after system sleep. Record the compositor and the visibility and power notifications actually received. A virtual visibility event cannot prove OS sleep delivery. On Linux the GPUI power listener depends on the host configuration.

Run each command with a disposable profile. Use separate processes for tests that share the Big Screen backend if needed.

```sh
cargo test -p irori-ui-studio --lib orion::playback -- --test-threads=1
cargo test -p irori-game --lib game_scene_moves_only_after_reorder
cargo test -p irori-bigpicture --lib -- view::hero::tests:: view::backdrop::tests:: --test-threads=1
python3 .github/scripts/check_theme_surfaces.py
```

### Interromper e retomar

1. Em Avançado, selecione a capa. Na aba Movimento, aplique Seleção e Expressivo. Reproduza devagar, pause e troque de aba. Repita ocultando a janela e salvando um rascunho. Ao voltar, a prévia deve aguardar um novo pedido. Pausar com a prévia parada mantém a capa em repouso.
2. No Big Screen, mude de jogo, inverta a direção antes de 80 ms e troque de aba. Confira o foco imediatamente e a arte após o carregamento. Repita com arte igual, ausente ou lenta. A imagem atrasada não pode reiniciar o efeito.
3. Ative movimento reduzido durante uma troca e desative em seguida. A camada anterior deve sair no próximo desenho. O cache pode manter imagens para uso futuro. Confira a retomada em aparelho físico e anote quais notificações o sistema enviou.

### Keeping the reference current

The surface check follows the scene fields of the offline schema. Document each new field once in the [field contract](SCENES.md#field-contract), with its range, fallback, scope, cost and example. A shared row may list fields with identical constraints. The check catches missing, duplicate, unknown and incomplete entries. Review the actual host behavior separately, including any stricter native bounds.

## Timeline regression

Run `cargo test --locked -p irori-ui-studio --lib timeline -- --test-threads=1`. The controller test edits a key, switches modes, reuses timing on another event, synchronizes two recipients in Compact and verifies undo, redo and unchanged settings. The transfer test checks an event with a smaller time budget. Also run `off_overrides_group_motion` and `cargo test --locked -p irori-packs --lib keyframes`. In the sample Orion package the cover reaches 80% progress at 45% and holds until 65%. Verify both endpoints and the middle with frozen playback.

## Candidates for new destinations / Candidatos a novos destinos

Check the [generated inventory](SURFACES.md) before adding a route. This is an assessment of existing hosts and sample tasks. No usage telemetry or independent creator survey was available. Record the first obstacle and abandoned task with each volunteer's consent. Prioritize repeated requests with a reproducible example and an input or accessibility fallback.

| Candidate / Candidato | Current policy / Política atual | Evidence needed before changing it / Evidência para mudar |
| --- | --- | --- |
| Search and results / Busca e resultados | Library results use their parent Library. The search field stays native. Quick launch inherits. | Measure typing latency, empty results and focus on return. Medir digitação, resultado vazio e foco ao voltar. |
| Collections / Coleções | Library content uses Library. Pickers and confirmations keep native controls. | Demonstrate selection and stable scrolling with a large filtered collection. Verificar seleção e rolagem com muitos itens filtrados. |
| TV game details / Detalhes na TV | The screen.game.* and screen.details.* destinations inherit. | Show a repeated need beyond Hero and shelves. Preserve Play, Back and input order. Demonstrar demanda e manter Jogar, Voltar e a ordem de foco. |
| Common headers / Cabeçalhos | Inherit the parent policy. The Home caption is an existing host slot. Protected dialogs keep native chrome. | Test long translations, narrow widths and safe actions. Conferir textos longos, telas estreitas e ações protegidas. |

A list or header inside a screen needs no new Studio tab. A new destination with an existing template needs a declaration, native binding and effect test. Add a Studio primitive only for a new editing operation. Keep permissions, recovery, session actions and sensitive confirmations protected.

Comece pelo [inventário gerado](SURFACES.md). A avaliação considera os controles atuais e tarefas de exemplo. Ainda falta observar criadores independentes. Registre a primeira dificuldade e o ponto de abandono com autorização. Uma nova tela pode herdar a política ou reutilizar um modelo com vínculo e teste de efeito. Apenas uma operação nova de edição exige um controle novo no Studio. Permissões, recuperação, ações de sessão e confirmações sensíveis permanecem protegidas.

## Composition and screen coverage

1. Run the registered screen matrix and `add_all_registered_screens_is_non_destructive_and_one_undo` in irori-ui-studio. Check the count against the editable registry in the selected scope. Add a missing screen to a partial draft and undo. An already customized destination must retain its own controls and animation.
2. Open Galeria at 960, 1280 and 1920 pixels. Inspect the merged cover cell and the two-column details area. Move the foreground horizontally and vertically. Verify the action remains reachable with keyboard and controller after narrowing and restoring the window. Repeat with missing art and larger text. The GPUI test `moving_a_native_stack_within_a_grid_keeps_controls_clear` exercises the same adapter with synthetic content.
3. In Bolso, unlink the information instance. The visible content must remain information. Undo and update the shared inset. Verify both instances see it. The editor must reject an unknown role, a second title and a replacement reserved for another screen.
4. Compare Órbita at 0 and 100 percent depth with motion on and off. Reset to automatic and choose a different explicit user layout. Stop on a cover, hide and resume the window. Check navigation and input with a real controller on the target device. The editor shows representative shelves. The application displays one active carousel at a time.
5. Inspect entry with two marked tracks and different local curves. Compare forward, reverse and synchronized starts. Confirm one undo per group edit. Inspect the exact key position as well as one sample on either side, with and without a property channel.
