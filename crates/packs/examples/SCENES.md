# Theme Studio • layouts and motion

[Desktop game image precedence, examples and migration](DESKTOP_IMAGES.md)


> Theme Studio in 1.7.1 edits and exports desktop designs only. Big Screen,
> Quick Access and overlay examples below describe the shared pack format.
> The desktop editor does not offer these targets. The native Big Screen
> interface retains its existing 1.7.1 behavior.

[Guia em português](#experimentar-em-português) · [Screen policies](SURFACES.md) · [Packaging](THEME_STUDIO.md) · [Offline schema](../src/pack-v2.schema.json)

[Desktop card components and three complete projects](desktop-components/README.md)

## Try it in English

For a complete theme, open **Project** and choose Blank, Cinema, Compact or Showcase. To change just one screen, use its starter in **Create → Styles**. See [how Current and Copy theme work](THEME_STUDIO.md#which-starting-point-should-i-use).

1. Save your current look in Settings, Appearance, Packs, Appearance profiles. Keep your preferred icon and sound packs selected explicitly. Choose a new profile name for the experiment.
2. Open Theme Studio or run `irori --theme-studio`. Enter a public name in Project. In Customize, choose the Desktop game page and Compact. Open Create. The change stays in the draft. Choose the cover and Right. Drag the bottom corner to resize it in Simple or Advanced. A single Undo reverses the gesture. Use the width minus and plus controls without a mouse.
3. Open Motion, choose Select, Expressive and Play. Try quarter speed or pause. Stop returns to the final frame. Off blocks the inherited effect for the selected block and event. Reset restores inheritance without changing the other rules. To reduce effects throughout the application, turn on reduced motion in Appearance. Test missing media and a narrower viewport in Layout preview. Inspect the width in rem next to the active block.
4. Save a new draft for future changes. Choose **Try now**. Request layout and motion **separately** for the game page, then choose **Install and mix**. Review the resources and choose **Apply**. Open a game. Verify the play or install button, Back and focus with your usual input device. Save the profile again if you want the new choices in that snapshot.
5. To revert, turn off either switch, restore the previous profile or select the built-in theme. Cancel an unconfirmed trial with Discard. If startup fails, launch `irori --safe-mode` and use the recovery controls. Leave the ZIP intact for diagnosis.

**Change one value in Simple.** Select the column with the cover. Press + beside Width once to change 30% to 35%. Select Order and increase it to 1. The column moves after its sibling. Press the Order value marked ↺ to clear just this priority. The width remains 35%. Smaller priorities come first. Ties keep the tree order. The arrow commands move the block in the tree and clear its local base priority. Use Undo to reverse a move.

**Keep a setting for later.** Cover side pins the entire branch. Density temporarily controls root spacing. The affected row shows the source in place of the stepper. Use ↺ beside Cover or Density to use the underlying layout again. Each such reset also removes that option from the choices exposed to users. A stored profile can apply its own value only while an author exposes that option. Auto means the option is absent. Visibility has a separate reset. Clearing an explicit width returns to inherited or automatic sizing. Use Undo to recover its previous number.

**Trace a selection highlight.** In Showcase, select the row with the cover. In Motion choose Select and Subtle. Select the cover. The source is now the row. Choose Expressive on the cover and replay. Reset that event to recover the row's highlight. The Advanced panel adds the target ID. Off explicitly blocks inheritance. Conditions and system preferences such as reduced motion can still prevent playback.

**Compare local profiles.** Open Appearance profiles. Current shows the active choices. Select a saved profile, then expand the game page. Switch layout and motion independently. If the author offers them, choose a cover side, density or intensity. The Default button shows the author's value and clears only that override. Select the same page again to return to the screen list. Apply saves the edited list and activates the selected look. Cancel drops every pending edit, even after switching tabs. Reduced motion takes priority over the profile.

**Inspect at actual size.** On the Desktop game page, select Details in the tree and open Layout preview. Select Not installed, then the 1:1 button. Use the direction buttons, the scroll wheel or a touchpad to examine the cards. With a controller or keyboard select a direction and confirm it. Fit to window restores the overview. The percentage changes text scale and layout. The 1:1 button only changes the view. Neither action edits the project.

The sample uses a fictional game. Overview and Extras are part of the picture. Choose the block to select it, without opening another tab or starting a game. The side panel stacks below the main area when the block has less than 58 rem. Below 42 rem the summary cards also stack. Try 1280 px at 100% and 150% with a 16 px font, then use 960 px at 150%. Additional metadata, artwork, play history and platform integrations can change the final height. Include an Achievements block where you want the summary to appear in a composition. Its dedicated tab stays under the application's control.

For the Big Screen menu, select Links. Use the width buttons or the handle in Advanced. Both work in rem. The buttons move by 0.5 rem. Existing percentage and minimum or maximum requests still load. A direct width edit replaces those requests with a single width. Use Undo to recover the previous values or reset the width to inherit the default. The host keeps the rail between 24 and 36 rem when space permits. The System tab and confirmations keep their native layout. On Desktop the main rail accepts 11 to 20 rem and Settings accepts 15 to 23 rem, subject to available space. A collapsed sidebar takes priority.

In the Compact layout, changing Links also resizes Shortcuts. Even in Advanced, the host sets the rail height. The inset control belongs to Links or Groups. In Settings, Start and End select between the two native group orders. Return and recovery stay in place. The sample uses fictional labels.

On the game page, choose the top-level group, set width to 75% and align it to the center in Advanced. At 80 rem of usable space, the group occupies 60 rem with 10 rem on either side. List views that control their own width do not expose this handle. Use density and spacing to change how many covers fit.


## Experimentar em português

Para criar um tema completo, abra **Projeto** e escolha Em branco, Cinema, Compacto ou Vitrine. Para mudar só uma tela, use o modelo em **Criar → Estilos**. Veja [como funcionam Atual e Copiar tema](THEME_STUDIO.md#como-escolher-o-ponto-de-partida).

1. Em Configurações, Aparência, Pacotes, salve o visual atual em Perfis de aparência. Se quiser preservar ícones e sons, escolha os respectivos pacotes nos campos próprios. Crie um perfil para o teste.
2. Abra Theme Studio ou execute `irori --theme-studio`. Dê um nome público em Projeto. Em Personalizar, escolha Desktop, Página do jogo e Compacto. Abra Criar. Selecione a capa e clique em Direita. No modo Simples ou Avançado, arraste a alça no canto inferior. Desfazer reverte o gesto inteiro. Também é possível usar os botões de largura.
3. Em Movimento, escolha Seleção, Expressivo e Reproduzir. Experimente ¼ de velocidade, Pausar e Parar. Desativado bloqueia o efeito herdado para o bloco e o evento selecionados. Redefinir recupera a herança e mantém as outras regras. Em Prévia do layout, teste uma largura menor e retire a arte. Observe a largura útil em rem e a regra ativa. Para limitar os efeitos em todo o Irori, ative movimento reduzido em Aparência.
4. Salve um rascunho novo. Escolha **Experimentar agora**. Marque layout e movimento **separadamente** para a página do jogo, escolha **Instalar e combinar**, confira os recursos e clique em **Aplicar**. Abra um jogo e confira Jogar ou Instalar, Voltar e o foco. Atualize o perfil se quiser guardar essas escolhas nele.
5. Para desfazer, desative um dos controles por tela, volte ao perfil anterior ou restaure o tema integrado. Em uma prévia temporária, Descartar recupera a seleção anterior. Se o aplicativo falhar na abertura, use `irori --safe-mode` e os controles de recuperação. Se exportou um ZIP, guarde-o para diagnóstico.

No menu do Big Screen, selecione Links. Use os botões de largura ou a alça no modo Avançado. Ambos usam rem. Os botões ajustam a largura em passos de 0,5 rem. Temas com largura em porcentagem e limites em rem continuam funcionando. Ao editar a largura, o Studio substitui esses valores por uma única medida. Use Desfazer para recuperá-los ou redefina a largura para herdar o padrão. O menu ocupa de 24 a 36 rem quando há espaço. Sistema e confirmações preservam o visual nativo. No Desktop, a barra principal aceita de 11 a 20 rem e Configurações de 15 a 23 rem. Em janela estreita, o espaço disponível e o recolhimento da barra têm prioridade.

**Ajustar um valor no modo Simples.** Em Compacto, escolha a coluna que contém a capa. Pressione + em Largura para passar de 30% para 35%. Aumente Ordem para 1. A coluna passa para depois da coluna vizinha. Pressione o valor de Ordem marcado com ↺. A largura continua em 35%. Números menores aparecem primeiro. Em caso de empate vale a ordem da árvore. Os comandos de mover alteram a árvore e limpam a prioridade local da base. Use Desfazer para reverter a mudança.

**Guardar uma escolha para depois.** O lado da capa fixa a posição do grupo inteiro. A densidade controla temporariamente o espaçamento da raiz. Nesses casos, o painel mostra a origem do valor no lugar dos botões de ajuste. Use ↺ ao lado de Capa ou Densidade para voltar ao layout anterior. Essa restauração também remove a respectiva opção oferecida ao usuário. Uma preferência do perfil só se aplica enquanto o autor oferece a opção. Auto indica que a opção está ausente. A visibilidade tem restauração própria. Limpar a largura explícita recupera a medida herdada ou automática. Use Desfazer para recuperar o número anterior.

**Ver a origem do destaque.** Em Vitrine, escolha a linha que contém a capa. Em Movimento, selecione Seleção e Discreto. Escolha a capa. A linha aparece como origem. Selecione Expressivo na capa e reproduza. Redefina esse evento para recuperar o realce da linha. O painel Avançado também mostra o identificador de origem. Desativado bloqueia a herança. As condições e as preferências de acessibilidade ainda podem impedir a reprodução.

**Compare os perfis locais.** Abra Perfis de aparência. Atual mostra as escolhas em uso. Selecione um perfil salvo e abra Página do jogo. Ative Disposição e Movimento separadamente. Se o autor oferecer essas opções, escolha o lado da capa, a densidade ou a intensidade. O botão Padrão mostra o valor do autor e restaura apenas aquele ajuste. Selecione a mesma página para voltar à lista de telas. Aplicar salva as alterações na lista e ativa o perfil selecionado. Cancelar descarta todas as edições pendentes, mesmo após alternar entre perfis. Reduzir movimento tem prioridade sobre o perfil.

**Ver em tamanho real.** Na página do jogo no Desktop, selecione Detalhes na árvore e abra Prévia do layout. Escolha Não instalado e depois Ampliar 1:1. Use os botões de direção, a roda do mouse ou o touchpad para examinar os cartões. Com teclado ou controle, escolha uma direção e confirme. Ajustar à janela recupera a visão geral. A porcentagem muda a escala do texto e pode reorganizar os cartões. O botão 1:1 altera apenas a visualização. Nenhuma dessas ações modifica o projeto.

A amostra usa um jogo fictício. Visão geral e Extras fazem parte da imagem. Clicar ali seleciona o bloco, sem abrir uma aba ou iniciar um jogo. A coluna lateral passa para baixo quando o bloco dispõe de menos de 58 rem. Abaixo de 42 rem os cartões de resumo também ficam empilhados. Experimente 1280 px a 100% e 150% com fonte de 16 px. Depois tente 960 px a 150%. Metadados, arte, histórico de partidas e integrações podem mudar a altura final. Na composição, adicione o bloco Conquistas onde quiser exibir o resumo. O Irori continua controlando a aba dedicada.

Em Compacto, a largura de Links também vale para Atalhos. O Irori define a altura da barra mesmo no modo Avançado. Ajuste o recuo em Links ou Grupos. Em Configurações, Início e Fim alternam entre as duas ordens de grupos que a tela oferece. As ações de retorno e recuperação continuam no lugar. Os textos da prévia são exemplos.

Na página do jogo, selecione o grupo principal, defina 75% de largura e centralize no modo Avançado. Em uma área útil de 80 rem, o grupo ocupa 60 rem e deixa 10 rem de cada lado. A alça de largura fica oculta em listas que ocupam toda a área disponível. Use densidade e espaçamento para ajustar quantas capas cabem.

## Build a fourth design from blank

Use the Desktop game page. Simple and Advanced edit the same project. Choosing another starter replaces the selected screen in the undo history. Use **Classic regions** for the earlier game page and Home fallback. Page Up returns from that editor. Select a node on the canvas or in the tree. With the inspector focused use Up and Down for rows, Left and Right for items, and Enter or the controller confirm action to activate.

1. Select Blank, Advanced, Layers. Choose Title and wrap it in a row. Select Title again and wrap it in a stack. Select the stack and add Banner. The stack has one foreground group. Decorative layers stay behind it.
2. Select the stack in Layers. Add a layer and name it Orion. Link it. Open its details, enter a component name, license and credits, then duplicate the linked instance. In Design switch to the shared definition and move it to 5% horizontally. Both copies follow. Leave shared editing and move the second instance one step to 10%. Only that copy changes. Unlink it in Layers, then undo to keep both connected.
3. Select the row and add Cover after the stack. In Design set the width to 30%. Select the portable variant and decrease the width once. It inherits 30% and now overrides only the width at 25%. On wide displays the canvas temporarily narrows for the portable edit. Return to the base or open Preview to see the original display size. In Preview try 1280 pixels at 100% and 150%. With a 16 px root those correspond to 80 and about 53 rem. The portable rule starts below 75 rem.
4. Select the cover. In Motion choose Select, Expressive. Leave the page event unset. Replay at quarter speed, then check the stationary cover with reduced motion. Expose intensity at 75%. Keep cover side unset to retain the order you chose. Switch to Simple and back. The animation should remain in the project.
5. Save a draft, reopen it and review it. Verify the ZIP using the commands below. Install it into an empty profile and return to the same game after restarting. If a saved draft contains future fields, save a private copy before excluding them for export.

**Keep the game title readable.** New text layers start at 30% width. In a stack with a banner, the first caption starts at 75% of the remaining height. A second caption can use 50%, including when you duplicate a linked layer. The vertical position of that copy is local. The X and Y percentages refer to the space left after sizing the layer. X has no effect at full width. If the preview flags two IDs, select one of them in Layers. Adjust its width or position and check both wide and narrow layouts. This warning compares rectangles. It does not change existing packages or block intentional overlaps.

In the details form, type with a keyboard. Controller Up and Down cycle through the fields. Press Enter or Confirm to save, Escape or Back to discard only the form. A blank layer caption removes the label. Component name, license and credits are required. Each field accepts up to 80 letters, numbers, spaces or characters from `+.,_&()'-`. Avoid two consecutive periods. A rejected edit keeps the form open.

### Quarto projeto sem editar JSON

1. Na página do jogo no Desktop, escolha **Em branco**, **Avançado** e **Camadas**. Envolva o título em uma linha. Selecione o título de novo e envolva em uma pilha. Adicione um banner à pilha.
2. Selecione a pilha e adicione uma camada. Dê a ela o nome Orion. Vincule a camada, preencha nome, licença e créditos e duplique a instância. No painel de design, ajuste a posição horizontal da definição compartilhada para 5%. As duas cópias acompanham o ajuste. Saia da edição compartilhada e avance um passo na segunda cópia. Só ela deve passar para 10%. Desvincule e desfaça para manter o vínculo.
3. Selecione a linha e adicione uma capa depois da pilha. Ajuste a largura para 30% na base. Na variante portátil, diminua a largura uma vez. Ela começa nos 30% herdados e salva apenas o ajuste de 25%. Em telas largas, a área de edição fica temporariamente mais estreita. Volte à base ou abra a prévia para recuperar as dimensões escolhidas. Confira a prévia com 1280 pixels a 100% e a 150%. Com fonte base de 16 pixels, o segundo caso ativa a variante portátil abaixo de 75 rem.
4. Na capa, adicione somente **Seleção** e **Expressivo**. Reproduza a um quarto da velocidade e confira se a capa fica parada com movimento reduzido. Ofereça intensidade de 75% e deixe o lado da capa sem definição para conservar a ordem manual. Passe para o modo Simples e volte ao Avançado. A animação deve continuar no projeto.
5. Salve, reabra, revise e confira o ZIP. Instale em um perfil vazio, reinicie e volte ao mesmo jogo.

**Mantenha o título legível.** Uma nova camada de texto ocupa 30% da largura. Na pilha com banner, a primeira legenda começa em 75% da altura livre. A segunda pode ocupar 50%, inclusive ao duplicar uma camada vinculada. A posição vertical dessa cópia é local. X e Y usam o espaço que sobra depois de dimensionar a camada. Com a largura em 100%, mudar X não desloca o texto. Se a prévia apontar dois IDs, selecione um deles em Camadas, ajuste largura ou posição e confira as duas variantes. O aviso compara os retângulos. Você pode manter a sobreposição como escolha visual. A leitura de pacotes antigos preserva as posições originais.

No formulário, use o teclado para digitar. No controle, use as setas para cima e para baixo para trocar de campo. Enter ou Confirmar salva. Esc ou Voltar descarta só o formulário. Uma legenda vazia remove o texto da camada. Nome do componente, licença e créditos são obrigatórios. Use até 80 caracteres por campo, com letras, números, espaços ou `+.,_&()'-`. Evite dois pontos seguidos. Em caso de erro, corrija o texto no próprio formulário.

## Align a group

Open Advanced, choose a stack and insert two text layers in Structure. Keep them at different heights. In Design choose the first layer and **Select multiple**, then repeat on the second. Shift-click also toggles a mark. The tree shows checkmarks. Choose an X or Y anchor. The inspector groups changes into one Undo. Column children support horizontal alignment. The selection lives only in the editor and is cleared when changing screens or modes. An alignment that would overlap captions is rejected. Separate the labels on the other axis and retry.

## Alinhar um grupo

No modo Avançado, selecione uma pilha e insira duas camadas de texto em Estrutura. Mantenha as alturas diferentes. Em Design, selecione a primeira camada e use **Seleção múltipla**. Repita na segunda. Com o mouse, Shift + clique também marca e desmarca. A árvore indica as escolhas. Selecione uma posição X ou Y. Um único comando Desfazer reverte o alinhamento inteiro. Elementos de uma coluna permitem alinhamento horizontal. As marcas ficam no editor e são limpas ao trocar de tela ou modo. Se o alinhamento sobrepuser duas legendas, ele será recusado. Separe os textos no outro eixo e tente novamente.

## Files and recovery

Run from the repository root. Use a new output directory each time. The example generator uses the editor commands, reopens the drafts, installs each ZIP in a temporary profile and compares all prepared screens after recreating the service. It never publishes anything.

```sh
cargo run --locked -p irori-packs --example scene_projects -- ./studio-samples
irori pack check ./studio-samples/community.orion.irori-pack.zip --hub
irori pack check ./studio-samples/community.cinema.irori-pack.zip --json
```

| Input | Handling |
| --- | --- |
| Existing v1 or v2 pack | Earlier layout and styling continue to work. A v2 scene is optional by default. |
| Draft v1 | Open the old project and save to a different file. The writer emits v2. |
| Draft v2 | The scene map is private until review. Unknown optional data stays in the draft and blocks export until explicitly omitted. |
| Optional malformed field | Inspect diagnostics at the affected scene path. The host can retain valid layout when motion fails. |
| Required composition or motion | Declare a minimum compatible version and a key such as `scenes.desktop.game.composition.v1` in `requires_features`. An unsupported requirement rejects the pack. |
| Missing provider or empty content | Check media, achievements and provider conditions. The native host owns focus recovery and essential actions. |
| No authoring UI | Installed compatible themes remain readable. No editor is created in this configuration. |

Activation, profile names, private paths, credentials and extension permissions do not belong in the scene document. The existing internal pack options keep their original scope. The new per-screen choices are stored with the local appearance profile. The default opt-in for both layout and motion is off.

## Scene reference

The `scenes` property is a map keyed by an editable [destination ID](SURFACES.md). Each entry can contain `composition`, `motion` and optional author defaults. This example is a fragment for a Desktop v2 manifest.

```json
{
  "scenes": {
    "desktop.game": {
      "composition": {
        "version": 1,
        "root": {
          "id": "root", "kind": "column",
          "children": [
            {"id": "title", "kind": "title"},
            {"id": "actions", "kind": "actions"},
            {"id": "info", "kind": "information"}
          ]
        }
      },
      "motion": {
        "version": 1,
        "rules": [
          {"event": "page", "target": "title", "effect": "rise", "duration_ms": 140, "intensity": 60}
        ]
      },
      "options": {"intensity": 60}
    }
  }
}
```

Each node has a stable ID, a kind and optional style, conditions, variants and children. Containers are row, column, grid and stack. On the game page you can position a stack foreground or its decorations within bounds. Dimensions use rem except percentages, aspect and counts. The last matching automatic variant overlays the base. A selected variant and then local preferences override that result under host limits. `from_rem` includes the boundary and `below_rem` excludes it. Conditions can also check media, installation, achievements and provider availability.

The reader limits each project to 32 scenes, a composition to 16 reusable definitions, a resolved tree to 64 nodes and six levels, a stack to three decorations and one foreground group, and a motion document to 64 rules. Cycles, unsupported blocks and hiding essential controls fail validation. Components contain a root, name, positive version, license and credits. Instances reference the component key inside the composition. Scripts, commands and arbitrary paths have no scene role.

| Event | Allowed effects besides none | Total limit in ms |
| --- | --- | --- |
| page | fade, rise, slide, sequence | 320 |
| move | shift | 200 |
| select | tint, lift, scale | 140 |
| switch | dissolve, fade | 240 |
| menu | slide, fade | 180 |
| quick_access | fade, tint | 100 |
| achievement | fade, rise, spring | 300 |
| launch | dissolve, cinema | 320 |

The limit includes delay and the last staggered item. Only sequences stagger. Damped easing is reserved for achievements. Native interactive controls convert movement to a stationary highlight to keep the hit area aligned. Use the per-screen switch to turn off motion independently.

### Scope of this candidate

The game page renders native blocks in the resolved layout. Home and library reuse their existing shelves, card metrics and virtualization. Navigation, settings, notices, launch, menus and Quick Access retain native hosts and consume selected properties. The authoring canvas uses fictional data and shares geometry and timing. Host-specific projections are partial. Verify each change in the application, especially nested groups and transitions outside the game page. The comparison illustrations are not pixel references. System dialogs, authentication and destructive controls remain protected.

[Validation and measurement](SCENE_TESTING.md)

## Property lookup for scene readers

**Minimum reader for every row** • A scene-aware preview, pack manifest 2 and version 1 of each included composition or motion document. The executable version alone cannot identify support. No stable release number has been assigned. For an essential capability, declare the destination key in `requires_features`. For optional scenes, provide the classic page or Home regions for older readers.

**Como usar a tabela** • Encontre o destino na primeira tabela e depois o campo pelo nome usado no JSON. Os limites são os do leitor da prévia. A interface nativa pode aplicar um limite menor. O custo indica o trabalho que a alteração provoca, sem prometer um tempo de quadro. Em telas protegidas, os comandos permanecem sob controle do Irori.

### Destinations and native limits

Use only an editable key from [the registry](SURFACES.md). An event in this table is legal in the document. A host can translate it into a stationary highlight or keep its native behavior. Test the result on the destination. Unlisted geometry has no guaranteed effect outside the game page.

| Destination | Required roles | Supported layout and native constraints | Events accepted |
| --- | --- | --- | --- |
| `desktop.stats` | information, rows | Activity overview. Move the summary before or after the rhythm and milestones row. Root gap from 0 to 3 rem. | page |
| `desktop.downloads` | information, rows | Transfer statistics and active jobs. Root gap from 0 to 3 rem. Alerts and native actions always remain available. | page |
| `desktop.emulators` | information, rows | Emulator overview and native platform/catalog tabs. Host owns filters, search and actions. | page |
| `desktop.wine-prefix` | information, rows | Games and tools of a Wine prefix. Host owns settings, actions and confirmations. | page |
| `desktop.game` | title, actions, information | Full flow, optional banner, cover, logo, media, achievements, extensions and decorative layers. Text and actions retain room to grow. | page, move, select, switch |
| `screen.home` | installed | Shelf order and visibility, hero, continue_playing, collections, extensions. Root gap selects density. Hero heights below 9 or above 14 rem request small or large. Row and grid stacking can change the native arrangement. | page, move, select, switch |
| `desktop.library` | cards | Native virtual grid, root spacing, optional badges and information. The host owns filter controls. | page, move, select, switch |
| `screen.library` | cards | Native grid, root spacing and card inset. Density affects the size category. | page, move, select, switch |
| `desktop.navigation` | links | Native rail 11–20 rem, default 13.75. Row spacing 0–0.65 rem, default 0.25. Links inset overrides root gap. | page, move, select |
| `desktop.settings` | groups | Native rail 15–23 rem, default 17.5. Row spacing 0–0.75 rem, default 0.125. Groups inset overrides root gap. End swaps Setup and Data. | page, move, select |
| `overlay.menu` | links | Rail 24–36 rem, default 28.125 subject to viewport margins. Independent link inset 0.5–1.5 rem, default 1.0625. Root gap 0–1 rem, default 0.375. | menu, select |
| `drawer.root` | rows | Rows inset overrides the root gap for the **corner radius** (0–0.9 rem, default 0.82 with the stock look). Hit boxes and focus stay fixed. | quick_access |
| `window.achievement` | notice | 380 px card. Horizontal Notice inset 0.5–1.5 rem, default 1. Root gap 0.25–1.5 rem, default 0.75, between the optional 3 rem artwork and text. Missing images use an icon. Hiding artwork removes the gap. | achievement |
| `screen.launch` | title | Optional artwork follows the game being launched. The host retains the title. | launch |

Activity, Downloads, Emulators and Wine prefix details share the Dashboard template. The root accepts a column or row, either native section first and a gap of 0 to 3 rem. A row stacks below the chosen `stack_below_rem` threshold with an effective minimum of 84 rem of usable content width. Turning off layout restores the native arrangement. Motion is a separate option. Each preview uses sample data and a subset of the native components.

### Which block receives the event?

Select a block in **Motion**. Groups offer the events used by at least one child. A shortcut points to the receiving block if the selected one has no event of its own. Importing and exporting still preserves older assignments. A block rule takes priority over its enclosing groups, from nearest to farthest, then the surface.

- In Game, page entry and movement apply to individual blocks. Use Cover for selection and Banner for switching artwork.
- On Home, use Hero for page entry and artwork changes. Shelf movement and selection belong to the respective shelf.
- In both libraries, choose Cards for all four events. In desktop navigation use Links. Settings uses Groups.
- Big Screen menu links and shortcuts each support entry and selection. Quick Access uses Rows. Achievement and Launch offer their entry event on both native blocks.

To reorder game blocks or Home shelves, drag a block in the tree or use the adjacent move buttons. The Home hero stays above the shelves. In a stack, decorations can trade places behind the interactive foreground. The other destinations keep their host-defined ordering. Home and desktop Library show the three density choices the host draws. A gap below 0.6 rem selects Compact and one above 1 rem selects Spacious. The middle range selects Comfortable. Big Screen Library keeps numeric gap and inset controls. In Settings, align Groups to the end to swap the two middle groups.

### Spacing and recovery

In Create, pick Navigation or Settings. Select the root and adjust spacing with the arrows. In Advanced, select Links or Groups to set an override. The root shows the winning value and the reason its arrows are unavailable. Select the override value with ↺ and confirm to inherit the root again. When a responsive rule wins, switch to the named variant before resetting its value. Choosing End on Groups swaps the two middle groups and preserves the side of the panel.

Steps are 0.125 rem for spacing and 0.0625 rem for the independent Big Screen menu inset. Navigation includes a final step from 0.625 to 0.65. To test an older request, enter 4 in `root.style.gap` in a copy of the navigation example. Expect 0.65 on the control. Opening the document keeps the stored 4. Pressing minus writes 0.625. Undo restores 4. Changing the menu inset leaves spacing untouched. System and confirmations always keep native metrics.

### Espaçamento e recuperação

Em Criar, escolha Navegação ou Configurações. Selecione a raiz e ajuste o espaçamento com as setas. No Avançado, selecione Links ou Grupos para substituir esse valor. A raiz indica qual valor venceu e por que as setas estão inativas. Confirme o valor com ↺ no bloco que fez a substituição para voltar a herdar da raiz. Se a regra vencedora for responsiva, abra a variante indicada antes de restaurar. Em Grupos, Fim troca os dois grupos centrais e mantém a barra no mesmo lado.

O passo é de 0,125 rem no espaçamento e de 0,0625 rem no recuo independente do menu de tela grande. Para testar um pedido antigo, use 4 em `root.style.gap` numa cópia do exemplo de navegação. O controle deve exibir 0,65. Abrir mantém o 4 salvo. Diminuir grava 0,625. Desfazer recupera 4. No menu, alterar o recuo mantém o intervalo entre linhas. Sistema e confirmações preservam as medidas nativas.

### Focus and selection in desktop sidebars

Set Move to a visible effect and Select to Off on Links in Navigation, then repeat on Groups in Settings. Move the pointer onto an inactive row or focus its control. The row can highlight. Activate it and the selection stays still. Reverse both choices to highlight just the activation. Page covers entry into the sidebar or Settings page. Turning on reduced motion during a highlight cancels it. Turning it off again waits for a new action.

### Foco e seleção nas barras laterais do desktop

Em Links de Navegação, escolha um efeito visível para Mover e desligue Selecionar. Repita em Grupos de Configurações. Passe o ponteiro sobre uma linha inativa ou dê foco ao controle. A linha pode ganhar destaque. Ative a linha e a seleção deve ficar parada. Inverta as duas escolhas para destacar apenas a ativação. Página controla a entrada na barra ou na página de Configurações. Ligar movimento reduzido interrompe o destaque e desligar novamente aguarda uma nova ação.

### Desktop layouts by context

[Prisma](prisma-library.json) is a complete desktop.library scene. Use its cards.layouts array with the matching node IDs. The first rule targets the favourites filter. The other examples select Arcade, Linux, then an ordinary grid. The Preview canvas uses the unfiltered layout. Use the desktop with `--pack-dev` to test real filters, game data, pointer input and perspective. This is a code-authored extension of the card format. Earlier versions may fall back to native cards.

### Field contract

Read `node`, `component`, `style`, `variant`, `conditions` and `rule` as the object names in the [offline schema](../src/pack-v2.schema.json). For example, `style.gap` can occur inside `root.style` or a variant's `style`. Examples in the last column are field values or short instructions. A required field has no default. A value in rem uses the destination font size after scaling. The Studio's preview zoom leaves that width unchanged.

**Precedence and cost** • Read and expand the component definition before applying instance overrides. Equal variant names with equal conditions merge compatible fields. Resolve base style, the last matching automatic variant, a selected variant and local choices in that order. Earlier matching automatic variants contribute no fields. If combining variants is invalid, apply the selected variant to the base. Only exposed options accept local overrides. Native constraints, accessibility settings and protected controls always take precedence.

| Field | Unit and range | Missing value | Scope, cost and example |
| --- | --- | --- | --- |
| scenes | Map of up to 32 destinations | Native UI | Read once per pack, e.g. `desktop.game` |
| scene.composition | Object, version 1 | Native layout | All destinations, expand and measure the tree in the example above |
| search.anchor | auto, top, center, bottom, left, right | auto | Anchor results within the window |
| search.clear | Boolean | false | Remove trigger background |
| search.height | 16–24 | 20 | Trigger height in tenths of a rem |
| search.lines | 0 or 12–36 | 0 | Results height in rem, zero for auto |
| search.look | standard, icon, compact, expanded | standard | Trigger style |
| search.outline | Boolean | true | Draw trigger border |
| search.preview | Boolean | true | Allow a preview in wide results |
| search.results | 0 or 24–68 | 0 | Results width in rem, zero for auto |
| search.trigger | center, left, right, sidebar, bottom | center | Place the search trigger |
| search.width | 8–52 | 24 | Preferred trigger width in rem |
| snapshots.desk | Object | Required | Saved desktop preferences |
| snapshots.rows | 1–3 | Required | Saved row count |
| snapshots.tiles | Array | Required | Saved tiles |
| tiles.layout | Object | Optional | Place and style this tile |
| widgetDesk.images | Optional desktop game media | Absent | Only game representations, independent of wallpaper and search trigger |
| widgetDesk.stage | Optional [desktop stage](stage/README.md) | Absent | Positions the real collection and widget regions |
| widgetStage.layers | Unique pane names | Empty | Back to front ordering. |
| widgetStage.overlap | Boolean | false | Allow intentional intersections. |
| widgetStage.transitions, widgetStage.finishes | Maps keyed by pane | Empty | Use widgetTransition and widgetFinish per pane. |
| widgetFinish.material | native, solid, glass, frost, acrylic, raised, gradient, metal, pixel, custom | native | Uses palette colors. |
| widgetFinish.opacity | 0–100 | 85 | Surface alpha percentage. |
| widgetFinish.corners | Four integers 0–12 | [4,4,4,4] | Clockwise from top left. |
| widgetFinish.inset, widgetFinish.depth | 0–8 | 1, 2 | Padding and shadow. |
| widgetFinish.angle | 0–359 | 135 | Gradient direction in degrees. |
| widgetFinish.border, widgetFinish.accent, widgetFinish.inner | Boolean | true, false, false | Outline, tint, inset shadow. |
| widgetTransition.duration, widgetTransition.delay | 100–1200, 0–500 | 300, 0 | Milliseconds. |
| widgetTransition.curve, widgetTransition.axis | linear/ease_out/smooth/spring, auto/fade/left/right/up/down/zoom | linear, auto | Easing and entrance direction. |
| widgetTransition.intensity, widgetTransition.repeat | 0–150, 1–3 | 100, 1 | Percent strength and cycles. |
| shelf.format | auto, square, portrait, wide, hero, round, large | auto | Card shape. |
| shelf.artwork | gameImage | auto | Preferred artwork. |
| shelf.installed, shelf.on_hover | Boolean | false | Installation badge and hover animation. |
| shelf.matte | 0–4 | 0 | Inset around the image. |
| shelf.transition | widgetTransition | Absent | Card animation settings. |
| shelf.console | consoleStyle | Absent | Optional dashboard treatment. |
| consoleStyle.columns | 2–6 | 4 | Target columns, limited by available space. |
| consoleStyle.banner_span | 0–columns | 0 | Selection banner columns, zero inherits tile span. |
| consoleStyle.dots, consoleStyle.raised, consoleStyle.halo | Boolean | false | Surface pattern, elevation, focus ring. |
| consoleStyle.immersive | Boolean | false | Hide the desktop rail in the Library. |
| consoleStyle.social_header | Boolean | false | Place the friends widget in the header. |
| consoleStyle.compact_player, consoleStyle.resume_icon | Boolean | false | Album layout and game badge. |
| widgetStage.panes | Map of collection, left, right, top, bottom, banner | Empty | Each rectangle is [x, y, width, height] in integer percentages. Overlap requires explicit opt-in. |
| widgetStage.rail | native, top, bottom, floating, compact | native | Floating includes shortcuts on wide windows. Compact starts with the sidebar collapsed in the library. |
| widgetStage.presentation | native, console, cinema, minimal, arcade, dashboard | native | Optional desktop behavior. See [the five examples](stage/README.md) for the matching widgets, media and layouts. |
| widgetStage.entrance | native, cascade, panorama, curtain | native | Desktop page entrance and regional choreography. Honors motion preferences. |
| widgetStage.mask | native, round, arch, cut | native | Tile corners and region frames |
| widgetStage.shadow | Boolean | false | Elevation shadow |
| widgetStage.gradient | Boolean | false | Theme-based shading, suppressed for reduced transparency or high contrast |
| widgetStage.follow_orbit | Boolean | false | Drive the feature, background and selection data from the active carousel |
| widgetStage.links | Up to 12 destination-to-source tile IDs | Empty | Reuse parts while keeping independent placement. No chains. |
| widgetStage.timing | Region names to delays in milliseconds | Empty | 0–350 per region, otherwise stagger by 45 ms |
| widgetDesk.shelf | Optional desktop library recipe | Absent | See [Library layouts](LIBRARY_SHELF.md). Applies to desktop grid mode only |
| shelf.recipe | classic, icons, panel | classic | Switch between the existing library, icon pages or mixed pages |
| shelf.effect | outline, zoom, glow, lift, swing | outline | One selection cue, respecting reduced motion |
| shelf.gap | Integer 0 to 4 | 2 | Gap between cells |
| shelf.radius | Integer 0 to 6 | 3 | Corner radius step |
| shelf.titles | Boolean | false | Label game icons as well as the heading |
| shelf.tint | Boolean | false | Tint the background with the theme accent |
| shelf.highlights | Boolean | true | Use local activity and favorites for larger games on the panel |
| shelf.playback | inherit, still, hover, focus, visible | inherit | Requested playback of the local artwork within the global setting |
| shelf.economy | Boolean | false | Request at most one moving art slot on the current page instead of four |
| images.source | auto, cover, banner, square, logo, icon, text | auto | Inherit the native slot behavior in auto mode |
| images.size | small, medium, large | medium | Relative icon size inside the existing box |
| images.slots | Up to 32 identifiers mapped to a source | Empty | Card recipe before surface key before source |
| images.transparent | Boolean | false | Leave the icon background clear |
| images.cover_fallback | Boolean | false | Use available cover if the game has no icon |
| images.title | Boolean | false | Include game title in a sufficiently large icon box |
| widgetLayout.image | Optional source | Absent | Explicit widget choice wins over recipes and defaults |
| widgetDesk.kit | Desktop authoring object | Absent | See the [working panel](desktop-author.json) |
| widgetKit.namespace | Stable identifier up to 64 bytes | Required in kit | Use your pack ID. Give every tile a stable ID to opt into three-way overrides |
| widgetKit.params | Up to 24 unsigned integers, 0 to 65535 | Empty | Name a query threshold or use {param.days} in text |
| widgetKit.styles | Up to 16 named styles | Empty | Reuse native frame and finish tokens |
| widgetKit.labels | Up to 24 translation tables with an en fallback | Empty | Resolve by locale then base language |
| widgetKit.components | Up to 32 node ID to recipe ID entries | Empty | Use one library recipe per strip, spotlight or orbit. An authored orbit keeps placement and opacity with a flat card |
| styles.frame | Same as widgetLayout.frame | off | Frame for native covers |
| styles.fit | cover, contain, fill | cover | Bitmap fit |
| styles.finish | plain, accent, outline | plain | Tile background or border |
| tiles.id | Unique ASCII identifier up to 64 bytes | Absent | Used to merge a personal edit with the next version |
| parts.binding | Optional desktop object | Native | Attach local data, actions, text or portable media |
| widgetBinding.query | One bounded query | Source rules | Filter, sort, aggregate and limit visible games |
| widgetBinding.template | Library recipe ID | Native | Render each game in a bound strip |
| widgetBinding.format | Up to 180 characters | Native | Format typed fields on the selected game or each item |
| widgetBinding.style | Style ID | Absent | First part selects the tile style |
| widgetBinding.label | Label ID | Title | Localized heading |
| widgetBinding.empty | Up to 180 characters | Native | Alternative when the result is empty |
| widgetBinding.loading | Up to 180 characters | Native | Alternative until the first projection |
| widgetBinding.unavailable | Up to 180 characters | Native | Alternative for a missing provider or unresolved parameter |
| widgetBinding.focus | Boolean | false | Follow pointer entry on bound game items |
| widgetBinding.follow | Boolean | false | Read the local selection on the same visible page and zone |
| widgetBinding.click | details, stats, select, next, inspect, toggle | details | Native destination, local selection or advance on a bound row |
| widgetBinding.bar | Boolean | false | Include achievement completion where available |
| widgetBinding.series | Boolean | false | Show a provider's optional array of up to 28 counts |
| widgetBinding.png | Base64 still PNG up to 9 KiB and 512 by 512 | Absent | Inline a portable image in a media part |
| widgetBinding.mount | Destination node ID | Absent | First part can place a top tile in library space or a game tile in a simple game data slot |
| widgetBinding.min_rem, widgetBinding.max_rem | Unsigned integer | 0 | Inclusive measured tile width bounds. Zero removes a bound |
| widgetDesk.frames | Map of up to 32 rules | Empty | Game key takes priority over runner ID |
| widgetDesk.grid | Boolean | false | Use explicit 2D positions |
| widgetDesk.pages | Up to six strings | Empty | Custom page labels |
| widgetDesk.search | Object | Optional | Desktop command palette |
| widgetDesk.vertical | Boolean | false | Stack page tabs on wide panels |
| widgetLayout.cell | 0–35 or null | null | Preferred cell on a six-column board |
| widgetLayout.fit | cover, contain, fill | cover | Image scaling |
| widgetLayout.folder | String | Empty | Group tiles under a collapsible name |
| widgetLayout.frame | off, platform, installed, logo, gradient | off | Artwork treatment |
| widgetLayout.height | 1–3 | 1 | Tile row span |
| widgetLayout.locked | Boolean | false | Reserve position before placing other tiles |
| widgetLayout.motion | Boolean | false | Opt in to automatic motion where allowed |
| widgetLayout.page | 0–5 | 0 | Page index |
| widgetLayout.zone | top, bottom, left, right, sidebar, game, banner, home | top | Choose the desktop region |
| widgets.desk | Object | Optional | Dashboard preferences |
| widgets.snapshots | Array | Empty | Up to three non-recursive versions |
| scene.widgets | Desktop library panel | None | Render in the configured desktop regions |
| widgets.version | Integer 1 | Required | Reject unsupported versions |
| widgets.rows | Integer 1–3 | Required | Cap the visible height and scroll additional rows |
| widgets.tiles | Array of up to 12 tiles | Required | Follow document order |
| tiles.finish | plain, accent or outline | plain | Use the current palette |
| tiles.span | Integer 1–3 | Required | Clamp to the available columns |
| tiles.parts | Array of 1–3 blocks | Required | Stack in order |
| parts.source | Named source from the schema | Required | Project local data |
| parts.title | Up to 48 characters | Localized source | Override the heading |
| parts.value | Up to 128 characters | Empty | Set a literal or lookup key |
| parts.filter | Named filter from the schema | all | Select or sort games in this block |
| parts.hide_empty | Boolean | false | Collapse an empty block |
| scene.cards | Desktop library or game, version 1 | Native content | Optional visual templates for native controls |
| cards.layouts | Up to 12 ordered library layouts | Empty | Apply the first matching context. Keep a final unconditional rule for other filters |
| boardLayout.when | Layout scope | All filters | Combine the supplied selectors with AND |
| layoutScope.platform | OS key or selected system ID | Any | Match the active platform filter (linux, windows, osx, browser) or emulated system |
| layoutScope.collection | Collection key | Any | Match favourites, an eXo collection or an authorized extension collection key |
| layoutScope.category | Name or smart category ID | Any | Match a selected category, including combined filters |
| layoutScope.min_width | 0 to 512 rem | Any | Minimum usable width after navigation |
| boardLayout.view | grid or list | Scene deck | Native focus mode and automatic layout retain priority |
| boardLayout.areas | Up to 12 IDs with [x,y,width,height] fractions | Native flow | Cover every widget and the single cards node. Reject overlaps and out-of-bounds rectangles. Fall back as a unit on narrow screens |
| boardLayout.orbit | One orbit | Native shelf | Replace one existing shelf with a bounded interactive carousel |
| orbit.node | Shelf node ID | Required | Recent, installed or favourites shelf with two or more items |
| orbit.initial | State ID | Required | Initial pose, also used if a previous state disappears during reload |
| orbit.states | 1 to 6 named poses | Required | Share the current item between poses |
| orbit.steps | Up to six steps, total at most 600 ms | Immediate | Play once on input. Reduced motion and disabled motion apply the final pose directly |
| orbitPose.path | Four [x,y,z] points | Required | Cubic path in normalized XY with Z from 0 to 3. Scale by 1/(1+z) |
| orbitPose.width | 0.08 to 0.75 | Required | Fraction of shelf width before projection |
| orbitPose.height | 0.1 to 1 | Required | Fraction of available height above the controls |
| orbitPose.visible | 3, 5, 7 or 9 | Required | Limit drawn items without duplicating games |
| orbitPose.turn | -65 to 65 degrees | 0 | Y rotation at either end with perspective on cached art |
| orbitPose.roll | -45 to 45 degrees | 0 | Rotate the path around the viewport centre in screen space |
| orbitPose.on | Event to state mapping | Stay | Each transition must reference a declared state |
| on.next, on.previous | State ID | Stay | Advance or rewind the selection and change pose |
| on.toggle | State ID | No toggle | Show the view switch button for this pose |
| orbitStep.ms | 16 to 600 | Required | Duration of this segment in milliseconds |
| orbitStep.to | 0 to 1.25 | Required | Cumulative progress. Values above 1 overshoot. End at 1 |
| orbitStep.bezier | Four fractions | Required | Control points x1,y1,x2,y2. Invert X to obtain Y at elapsed time |
| cardPart.layer | Object | None | Optional properties of a desktop card part |
| cardLayer.at | Two fractions | [0,0] | Relative position from an existing stack anchor in the remaining free space before rem offsets |
| cardLayer.bind | publisher, genre, platform, minutes, percent, developer, title or year | Original field | Supply local text to a text part. Missing data hides that part |
| cardLayer.every, cardLayer.either | Up to eight tests combined | Empty | Require all tests in every and at least one in nonempty either, alongside when |
| cardLayer.opacity | 0 to 1 | 1 | Set part opacity |
| cardLayer.scale | 0.25 to 2 | 1 | Scale child box within its parent. Root size belongs to the host |
| metricTest.field | minutes, year, progress or width | Required | Read local data or parent width in rem. A missing field fails even ne |
| metricTest.op | eq, ne, lt, le, gt or ge | Required | Compare two numbers directly |
| metricTest.value | 0 to 10000000 | Required | Right operand |
| cards.version | Integer 1 | Required | Schema revision, independent of a recipe's release |
| cards.definitions | Map of up to 16 recipes | Required | At most 64 parts across definitions, 24 per card and six levels |
| cards.bindings | Map by destination | Empty | One active definition per destination |
| bindings.list, bindings.grid | Binding | Native row or tile | Replace the title cell or tile media, keeping the native context menu |
| bindings.feature, bindings.details, bindings.shelf | Binding | Native library regions | The board supplies dimensions and navigation |
| bindings.game | Binding | Native data widget | Used by a desktop playtime widget |
| cards.sections | Map of game page section providers | Ordered slots | Only previously authorized contributions can render |
| sections.first, sections.second, sections.third | Extension ID | Positional | Pin one game_page_section by provider in the corresponding widget |
| cards.sequences | Map of up to eight rules | Empty | Use target card, no shared cover, with select, switch or page timing |
| cardBinding.use_id | Local identifier | Required | References one recipe in the current scene |
| cardBinding.values | Public overrides | Recipe defaults | Changes are local to this destination |
| cardRecipe.name, cardRecipe.author, cardRecipe.license | Public text, 1–80 characters | Required | Preserve attribution in the gallery and exports |
| cardRecipe.version | Integer 1–65535 | Required | Component release shown before binding |
| cardRecipe.provider | Extension ID | All cached providers | Filter the game_card_badge slot by provider |
| cardRecipe.controls | Unique list of up to four parameters | Empty | Expose only these options in the inspector |
| cardRecipe.defaults | Initial values | Empty | Merged with binding overrides at render time |
| cardRecipe.root | One visual part | Required | Missing conditional root uses native content |
| cardRecipe.on | Map of trigger to local sequence | Empty | One active animation per visible cell |
| on.focus, on.selection, on.state | Sequence identifier | None | Focus takes priority over selection, then installation state |
| cardValues.reverse | Boolean | False | Reverse horizontal rows, keeping native keyboard order |
| cardValues.accent | Boolean | True | Use the current theme's accent |
| cardValues.badges | Boolean | True | Show a provider badge when available |
| cardValues.gap | 0–2 rem | Local gap | Override container spacing on this instance |
| cardPart.kind | row, column, stack, cover, title, developer, store, status, time, year, star, badge, progress, icon | Required | At most one cover and one badge, no executable content |
| cardPart.children | Array | Empty for leaves | Groups require children. A stack permits one base and three anchored overlays in paint order |
| cardPart.role | primary, secondary, accent, label | Primary title or secondary text | Use label for a contrasting backdrop |
| cardPart.shape | portrait, square, wide | Wide | Only valid on cover |
| cardPart.width, cardPart.height | 0.5–100 rem | Flexible or intrinsic text height | Host clips to its measured bounds |
| cardPart.percent | Integer 1–100 | Automatic | Alternative to width, relative to the inner parent |
| cardPart.gap, cardPart.inset | 0–2 rem | 0.25 gap, 0 inset | Only groups accept gap |
| cardPart.anchor | top_left, top_right, bottom_left, bottom_right | None | Required on each extra layer in a stack |
| cardPart.x, cardPart.y | −16 to 16 rem | Zero | Inward offsets from the chosen corner |
| cardPart.stack_below | Integer 1–512 rem | Never | Turn a narrow row into a column |
| cardPart.when | Predicate | Visible | Use up to 16 signals, no scripts |
| when.all, when.any, when.not | Arrays of signals | Empty | All required, at least one if provided, then exclusions |
| when.from, when.below | Integer 1–512 rem | Unbounded | Parent width, inclusive lower and exclusive upper limits |
| style.art | none, tide, summit, dawn, lines, dots | None | Decorative game layer |
| style.deck | auto, grid, list | Auto | Native library collection view |
| style.title_links | Up to six unique shortcuts with left, center or right zones | Sidebar and default search placement | On desktop navigation links only. Use `[{"link":"search","zone":"center"}]` to center search. |
| style.dock | start, end, top, bottom | Start | Horizontal placement only on navigation |
| style.legend | native, above, below, overlay, hidden | Native | Position captions in collections or shelves |
| style.mirror, style.search_first | Boolean | False | Library card orientation and toolbar priority |
| style.picture | native, portrait, square, banner | Native | Shape of a library image |
| style.region | feature, details, recent, favourites, installed, space | Required on library widgets | Select a native content region |
| style.rounding, style.stroke | 0–24 and 0–3 pixels respectively | Native | Finish a game page component |
| style.separate | Boolean | False | Separate game details from information |
| style.spotlight | off, top, left, right | Off | Highlight a selected game in the collection |
| style.tone | plain, subtle, accent, ink | Plain | Native game theme color |
| style.widget | Native game widget | Playtime | Choose a data widget, native panel or first, second or third extension slot |
| scene.motion | Object, version 1 | Native timing | All destinations, validate the event list before playing |
| scene.options | Object with up to three controls | No overrides | Expose a choice only where supported, e.g. `{"intensity":50}` |
| composition.version, motion.version | Integer 1 | Required | Independent read checks, e.g. 1 in each document |
| composition.root | Container node | Required | All layouts, measure a `column` with the required roles |
| composition.components | Local ID map, up to 16 | Empty | Expansion counts each use, e.g. a definition keyed by `tag` |
| compositionV2.version | Integer 2 | Required | Selects the freeform v2 scene compiler across Desktop and Big Screen |
| compositionV2.root | Freeform v2 node tree | Required | Up to 256 nodes and depth 12 mapped directly to Taffy and GPUI |
| compositionV2.state | Map of up to 16 bool or enum keys | Empty | Reactive local scene state mutated by native actions |
| compositionV2.drawer | Optional drawer spec | Absent | On-demand full-library drawer for orbit, wheel, or hero layouts |
| drawerV2.id | Unique ID, 1 to 80 bytes | Required | Identifier for the full-library drawer |
| drawerV2.kind | virtual_grid or virtual_list | virtual_grid | Virtualized collection rendered inside the drawer |
| drawerV2.trigger_label_key | Optional label string, 1 to 80 bytes | Native label | Custom label key for the drawer trigger |
| nodeV2.id | Unique ID, 1 to 80 bytes | Required | Stable node identifier used by focus_neighbors and diagnostics |
| nodeV2.kind | Freeform v2 node kind enum | Required | Container (`row`, `column`, `grid`, `stack`, `drawer`), virtual collection, or native widget |
| nodeV2.children, nodeV2.layers | Arrays of up to 256 children or 8 stack layers | Empty | Stacks accept either `layers` or `children`; leaves reject both |
| nodeV2.columns, nodeV2.rows | Up to 16 grid tracks (`fr`, `rem`, `percent`, `auto`, `min_max`) | Empty | Taffy grid template tracks on `grid` containers |
| nodeV2.z_index | Integer -128 to 127 | 0 | Explicit Z-order for layers inside a `stack` |
| nodeV2.anchor | fill, top_left, top, top_right, left, center, right, bottom_left, bottom, bottom_right | fill | Layer placement anchor inside a `stack` |
| nodeV2.inset | Inset object in rem | Absent | Explicit stack layer offsets |
| insetV2.top_rem, insetV2.right_rem, insetV2.bottom_rem, insetV2.left_rem | Number -64 to 256 rem | 0 | Per-edge stack layer inset |
| nodeV2.backdrop_blur_rem, nodeV2.blur_rem | Number 0 to 256 rem | 0 | Backdrop or artwork blur radius |
| nodeV2.vignette | none, bottom_heavy, top_heavy, left_heavy, right_heavy, radial_vignette | none | Gradient legibility vignette over artwork layers |
| nodeV2.pointer_events | auto or passthrough | auto | Pointer routing for HUD overlays over media |
| nodeV2.gap_rem, nodeV2.padding_rem, nodeV2.width_rem, nodeV2.height_rem, nodeV2.max_width_rem, nodeV2.max_height_rem | Number 0 to 256 rem | Auto | Box sizing and spacing in logical rem |
| nodeV2.grow | Number 0 to 16 | 0 | Flex grow factor inside `row` or `column` |
| nodeV2.source, nodeV2.fallback | Media binding string, 1 to 80 bytes | Native artwork | Primary and fallback media keys (e.g. `game.hero`, `game.cover`) |
| nodeV2.primary_only | Boolean | false | Show only the primary action button on `actions` widgets |
| nodeV2.query | Collection query object | Filtered library | Backing source and sort order for virtual collections |
| collectionQueryV2.source | filtered_library, all_games, installed, favourites, recent, continue_playing, collection, platform, tag, extension | filtered_library | Game collection source |
| collectionQueryV2.sort | title, recent_then_title, playtime_desc, release_year_desc, critic_score_desc, added_desc | Native sort | Sort order applied to the virtual collection |
| collectionQueryV2.filter_tag, collectionQueryV2.filter_platform, collectionQueryV2.filter_collection, collectionQueryV2.extension_provider | Optional filter strings | Absent | Scoped filter or extension provider key for the collection query |
| nodeV2.orbit | Virtual orbit configuration | Defaults | Geometry and curve for `virtual_orbit` |
| orbitV2.visible | Integer 3 to 21 | 9 | Number of simultaneously visible orbit cards |
| orbitV2.follow_selection | Boolean | true | Sync orbit focus with active selection |
| orbitV2.curve | arc, wheel, coverflow, ribbon | arc | 2D/perspective path curve for `virtual_orbit` |
| orbitV2.card_width_rem, orbitV2.card_height_rem | Number 4 to 32 rem | 9.5 and 13.5 | Orbit card dimensions in logical rem |
| orbitV2.focus_scale | Number 1 to 1.6 | 1.18 | Scale factor applied to the focused orbit card |
| nodeV2.extension_slot | Extension slot binding | Required on `extension_slot` | Named `irori-ext-host` widget slot mounted in the tree |
| extensionSlotV2.provider, extensionSlotV2.slot | Lowercase ASCII IDs (max 64 and 48 bytes) | Required | Extension ID and named slot key |
| extensionSlotV2.fallback_text | Optional string up to 180 chars | Collapse empty | Muted fallback label when the extension is absent or disabled |
| nodeV2.on_press | Native state or shell action | None | Action dispatched by `button` or trigger nodes |
| nodeV2.label | Portable text, 1 to 80 chars | Native label | Display label for a v2 `button` |
| nodeV2.when | Pre-compiled expression string, 1 to 512 chars | Always visible | Visibility predicate over `game.*`, `library.*`, `session.*`, `options.*`, and `state.*` |
| nodeV2.variants | Up to 16 reactive variant rules | Empty | Style and visibility overrides evaluated against live interaction and viewport facts |
| variantRuleV2.focused, variantRuleV2.hovered, variantRuleV2.selected, variantRuleV2.running, variantRuleV2.installed | Boolean predicates | Ignore | Interaction and game-state match predicates |
| variantRuleV2.from_rem, variantRuleV2.below_rem | Integers 0 to 512 and 1 to 512 rem | Unbounded | Viewport width breakpoint bounds |
| variantRuleV2.aspect_min | Number 0.25 to 6 | Unbounded | Minimum viewport aspect ratio |
| variantRuleV2.input_mode | pointer or gamepad | Any | Active input mode predicate |
| variantRuleV2.when | Pre-compiled expression string | Always true | Additional expression predicate for the variant |
| variantRuleV2.visible | Boolean | Inherit | Override node visibility when variant matches |
| variantRuleV2.opacity | Number 0 to 1 | 1 | Override node opacity when variant matches |
| variantRuleV2.scale | Number 0.5 to 2 | 1 | Override visual scale when variant matches |
| variantRuleV2.blur_rem | Number 0 to 256 rem | Inherit | Override blur radius when variant matches |
| nodeV2.focus_neighbors | Explicit 2D neighbor map | Geometric fallback | D-pad and keyboard focus overrides |
| focusNeighborsV2.up, focusNeighborsV2.down, focusNeighborsV2.left, focusNeighborsV2.right | Sibling node IDs, 1 to 80 bytes | Geometric fallback | Target node ID for each directional move |
| node.id | Unique ID, 1–80 bytes after expansion | Required | Resolve references once, e.g. `main-rail`. Reserve `surface` for events. |
| node.fills | Up to 16 native role substitutions | Empty | On instances, map a definition leaf ID to an allowed role, e.g. body to information. |
| node.kind | One schema role allowed on the destination, container, layer or instance | Required | Selects the renderer, e.g. `row` |
| node.style | Style object | Inherited or native | Measure the resolved block, e.g. `{"gap":0.5}` |
| node.when | Conditions object | Always | Test all supplied facts together, e.g. `{"installed":true}`. Keep essential roles reachable. |
| node.variants | Up to 8 entries per expanded node | Empty | Check matching rules on layout, e.g. a `wide` variant |
| node.children | Node list, 64 nodes total and 6 levels after expansion | Empty | Measure siblings in stable order. A stack allows one content group and up to three decorations. |
| node.component | Existing definition ID, 1–80 bytes | No link | Childless instance only, expand `tag` locally. Cycles fail. |
| node.caption | Portable text, 1–80 characters | No caption | Layer only, paint a label such as `New` |
| component.name, component.license, component.credits | Portable text, 1–80 characters each | Required | Read metadata once, e.g. `Rating`, `MIT`, `Studio` |
| component.version | Integer 1–65535 | Required | Read revision on import, e.g. 2 after editing the definition |
| component.root | Node | Required | Expand at each instance, e.g. a decorative layer inside a stack |
| variant.name | Unique ID per node, 1–80 bytes | Required | Select a local variant by key, e.g. `wide` |
| variant.when | Conditions object | Required | Evaluate when resolving layout, e.g. `{"from_rem":75}` |
| variant.style | Sparse style object | Required | Recalculate affected geometry, e.g. `{"width_percent":35}` |
| conditions.from_rem, conditions.below_rem | Integers 0–512 inclusive lower bound and 1–512 exclusive upper bound | Unbounded on omitted side | Nodes, variants and rules, compare usable width. Use 75 as a shared breakpoint. |
| conditions.media, conditions.installed, conditions.achievements, conditions.provider | Boolean per fact | Ignore fact | Nodes, variants and rules, test host data. Use `media: false` for missing artwork. |
| style.badge | caption, star, title, installation, achievements | caption | Game layer only, e.g. installation uses the live host status |
| style.hidden | Boolean | Visible when present | Omit optional blocks from layout, e.g. true for media |
| style.order | Integer −128 to 127 | 0 | Stable sibling sort, e.g. −1 first. Exposed cover position can override order. |
| style.align | start, center, end, stretch | Start | Place a measured block, e.g. center a narrow cover |
| style.gap | 0–4 rem | 0.75 in flow | Space children, e.g. 0.5. Exposed density wins at the root. |
| style.inset | 0–4 rem | 0 | Reduce inner bounds, e.g. 1 on a row |
| style.width_percent | Integer 5–100 percent | Share remaining room or fill column | Measure flow width, e.g. 30 on a side rail |
| style.min_width, style.max_width | 1–160 rem, minimum at most maximum | Available bounds | Constrain width, e.g. max 16 on cover. Native rails clamp again. |
| style.height | 1–120 rem | Host measurement | Reserve height, e.g. 12 for a banner |
| style.aspect | Width divided by height, 0.25–5 | Host measurement | Compute height, e.g. 0.667 on a cover. Omit height. |
| style.columns | Integer 1–6 | 2 | Divide grid tracks, e.g. 3. Native card lists own their column count. |
| style.stack_below_rem | Integer 20–240 rem | Stack when space runs out | Reflow row or grid, e.g. 75 |
| style.x_percent, style.y_percent | Integers 0–100 percent of spare space | Alignment or 0 | Position direct game stack children in bounds, e.g. 25 and 50. Artwork may need decoding. |
| options.details | Boolean | No control | Both libraries, false suppresses optional information. True still respects conditional visibility. |
| options.filter_label | Boolean | Native icon | Desktop Library with Filters. True adds its label from 86 rem of body width. Active counts and narrow screens always take priority. |
| options.carousel_depth | Integer 0 to 100 | Native Home layout | Choose a flat wheel at 0 or increase depth, e.g. 65. Explicit user layout wins. |
| options.caption | full, title, hover, none | User preference | Desktop Library, e.g. title reserves one line below covers. Hover includes keyboard focus. |
| options.row_size | compact, medium, large | User preference | Desktop Library, e.g. large increases the native row and thumbnail together. |
| options.cover_right | Boolean | No control | Game only, true orders the cover branch last |
| options.density | compact, comfortable, spacious | No control | Game, Home and Library, remeasure root gap at 0.25, 0.75 or 1.25 rem respectively |
| options.intensity | Integer 0–100 percent | No control, full authored strength | Scale effect amplitude, e.g. 50 halves it |
| motion.rules | List of up to 64 rules | Required | Validate unique event and target pairs. Use an empty list for no authored effects. |
| rule.event, rule.target, rule.effect | Destination event, expanded ID or surface, effect from event table | Required | Resolve block, nearest enclosing group, then surface. Try select, cover, scale. |
| rule.duration_ms | Integer 0 to event limit in ms | Required | Frames while active, e.g. 120 for select. Zero skips playback. |
| rule.delay_ms, rule.stagger_ms | Nonnegative integers in ms within event budget | 0 | Defer start, e.g. 10 delay and 8 between sequence items. Only sequences stagger. |
| style.cell_min | 4 to 80 rem | Absent | Game grid only. Fit as many tracks as possible up to columns. Use 16 for four columns at 80 rem with gap 1. |
| style.grid_column | Integer 1 to 6 | First clear column | Start a named game grid area at column 2. Clamp on reflow. |
| style.grid_row | Integer 1 to 64 | First clear row | Start a named game grid area at row 2. Advance on conflict. |
| style.row_span | Integer 1 to 6 | 1 | Occupy consecutive rows, e.g. 2 for a cover. |
| style.span | Integer 1 to 6 | 1 in adaptive grids | Direct game grid child. Wrap before spanning the next row. Clamp to available columns. |
| style.pivot_x, style.pivot_y | Integer 0 to 100 | Same as anchor | Item origin in percent. The original position over spare space is unchanged when unset. |
| style.offset_x, style.offset_y | −32 to 32 rem | 0 | Nudge a game stack child after resolving its anchor. Use −0.5 for the trailing edge. |
| style.shift_x, style.shift_y | Integer −100 to 100 | 0 | Add a percentage of the reference width or height before the rem offset. |
| style.pin_banner | Boolean | false | A game layer can use its sibling banner. Missing banner falls back to the padded stack. |
| rule.shared_cover | Boolean | false | Immediate unconditional game cover Page rule. Use one ready portrait per endpoint. A missing image produces a static swap. |
| rule.channels | Array of 0 to 5 unique properties | Empty | Game artwork only. Maximum 24 explicit tracks per document. Six intermediate keys per track, 384 total including recipes. |
| motionChannel.property | x, y, scale, opacity or tint | Required | Overrides the recipe for the named property. Use x with amount −80 to travel 0.8 rem. |
| motionChannel.amount | X/Y ±200 hundredths of a rem, scale ±15%, opacity 0 to 100%, tint 0 to 25% | Required | Offset from rest. Opacity is the part to subtract from full opacity. |
| motionChannel.start, motionChannel.end | Integer percentages 0 to 100, start less than end | Required | Hold the initial value until start. Reach rest by end, including a shorter lane. |
| motionChannel.shape | linear, ease_out, smooth, spring, steps 1 to 24 or bezier with four coordinates 0 to 100 | ease_out | Default easing for each segment on a property. Use the editor to change each coordinate. |
| motionChannel.keys | Up to 6 ordered keyframes | Empty | Local percentage inside the track. Equal progress values hold the pose. |
| rule.keyframes | Ordered array of up to 6 points | Empty | Optional v1 reader extension. One inline copy at activation. Readers that reject unknown fields fall back to the native motion. |
| keyframes.ease | linear, ease_out or smooth | Inherit track | Shape the segment ending at this point, e.g. smooth. |
| keyframes.at | Increasing integer 1 to 99 | Required per point | Percent of duration after delay, e.g. 25. Endpoints are implicit. |
| keyframes.value | Integer 0 to 100 | Required per point | Effect progress in percent, e.g. 70. Repeated values hold. Lower values reverse. |
| rule.curve | linear, ease_out, smooth, damped | ease_out | Sample easing per active frame, e.g. smooth on select. Only achievements accept damped. |
| rule.intensity | Integer 0–100 percent | Required | Scale the visual effect, e.g. 60 on tint. Zero skips playback. |
| rule.gate | Optional non-recursive predicate over host facts | Unrestricted | All three groups must pass in addition to when. |
| gate.all | Up to eight distinct facts | [] | Require every fact, e.g. ["focus","selected"]. |
| gate.any | Up to eight distinct facts | [] | If set, require at least one, e.g. ["provider","installed"]. |
| gate.not | Up to eight distinct facts | [] | Each must be known false, e.g. ["media","loading"]. |
| rule.when | Conditions object | Always | Check at event time, e.g. `{"media":true}` for an art switch |

IDs use dot-separated segments starting with a lowercase ASCII letter, followed by lowercase letters, digits or hyphens. Portable text is nonblank, uses letters, digits, spaces or `+.,_&()'-` and excludes `..`. In a motion-only scene use `surface`, since there are no expanded block IDs.

### Which value am I editing?

Select a block in Advanced. **Auto** leaves the measurement to layout. The origin beside a number identifies a default, the base block, a shared component or this instance. **Portable** identifies the narrow variant. Choose **↺** on an explicit value to remove only that override. The visibility reset keeps the size and alignment. A disabled minus or plus marks a limit. On a stack, an unset coordinate follows alignment. Center starts at 50% on each axis and End starts at 100%. Setting X keeps Y independent.

In Compact, link the cover, switch to Portable and align a single instance to the end. Its maximum width still follows the component's 7 rem. Change that width in the shared definition and switch back to the instance to see the new limit. A local value takes priority until you reset it. For variants with the same name and condition, the instance overrides only the fields it defines. For compatibility, a different condition or an invalid combined style retains whole-variant replacement. Use distinct names for independent conditions.

### De onde vem esse valor?

Selecione um bloco no modo Avançado. **Auto** deixa o cálculo da medida a cargo do layout. A indicação ao lado do número identifica o padrão, a base, o componente compartilhado ou a instância que você selecionou. **Portátil** indica a variante estreita. Para voltar a herdar um valor, use **↺** ao lado dele. Restaurar a visibilidade mantém o tamanho e o alinhamento. Os sinais de menos e mais ficam desativados nos limites. Na pilha, um eixo sem posição definida acompanha o alinhamento. Centro parte de 50% e Fim de 100%. Alterar X preserva Y.

Em Compacto, vincule a capa, selecione Portátil e alinhe uma instância ao fim. A largura máxima continua em 7 rem, definida pelo componente. Altere essa largura na definição compartilhada e volte à instância para conferir o novo limite. Um valor local prevalece até você restaurá-lo. Quando duas variantes têm o mesmo nome e condição, a instância substitui apenas os campos que definir. Por compatibilidade, uma condição diferente ou uma combinação inválida de estilos mantém a substituição da variante inteira. Use nomes distintos para condições independentes.

### Test the breakpoint a pixel at a time

In **Compact**, select the column containing the cover. Open **Advanced** and choose **Wide**. Press + next to Width once. The new width is 35% on wide screens. The base stays at 30% and Portable at 100%. The editor also lists custom variant names from the project. Use Base for structural changes. A variant only holds style overrides. Resetting the last field on a custom rule preserves the author's condition.

Open the layout preview to leave the forced selection. Choose 1280 at 100%, then select the width in pixels and enter 1199. Press +1 twice. With a 16 px rem the 75 rem boundary is at 1200 px. Watch the header change from **Auto · Portable** to **Auto · Wide**. If your font size or zoom differs, use the displayed width in rem. The slider and the ±1 and ±16 buttons keep the last preset's aspect ratio. Enter an integer between 320 and 5120 or choose a preset to change the ratio. Simulation settings stay out of the project and its undo history.

### Testar a mudança de layout a cada pixel

Em **Compacto**, selecione a coluna que contém a capa. Abra **Avançado**, escolha **Ampla** e pressione + uma vez em Largura. A coluna passa a ocupar 35% nas telas largas. A base mantém 30% e a versão Portátil, 100%. O painel também mostra os nomes de variantes que vieram no projeto. Use Base para mudar a estrutura. A variante guarda ajustes de aparência. Ao restaurar o último valor de uma regra personalizada, a condição criada pelo autor continua disponível.

Abra **Prévia do layout** para voltar à escolha automática. Escolha 1280 a 100%, selecione a largura em pixels e digite 1199. Pressione +1 duas vezes. Com 16 px por rem, o limite de 75 rem fica em 1200 px. Observe a mudança de **Auto · Portátil** para **Auto · Ampla**. Se a fonte ou o zoom mudar, confira a largura em rem no cabeçalho. Arrastar o controle ou usar os botões de ±1 e ±16 mantém a proporção do último tamanho escolhido. Digite um inteiro de 320 a 5120 ou escolha um tamanho pronto para mudar a proporção. A simulação fica fora do projeto e do histórico de edição.

### Moving the cover

On a composed Desktop game page, select Compact, enable the cover side option and set an expressive **Shift** rule for the cover in Motion. Save, install and enable layout and motion. Change the side in Appearance. The page switches to the new layout immediately. The cover starts up to 0.35 rem toward the previous location and settles within 200 ms. It does not cross the entire page. The cue starts only after a position change. Repeated moves within 200 ms cancel it. Live controls use tint only. Reduced motion stops the current cue without replaying it later.

Na página do jogo no Desktop, escolha **Compacto**, disponibilize a escolha do lado da capa e selecione **Movimento**, **Deslocar** e **Expressivo** para a capa. Salve, instale e ative layout e movimento. Em Aparência, troque o lado da capa. A página adota a nova organização imediatamente. A capa aparece até 0,35 rem na direção da posição anterior e se acomoda em até 200 ms. O efeito só começa quando a posição muda. Outra mudança em menos de 200 ms o interrompe. Os controles interativos recebem apenas uma mudança de cor. Reduzir movimento para o efeito sem repeti-lo depois.

**Where does the cover go?** The closest row or grid with at least two children determines which group moves. In Compact, the cover and actions stay together even if you wrap the cover in a row of its own. A vertical column alone has no side choice. An older project can keep its saved choice until you add a split or clear that option. On a narrow screen, a split can become a single column. Check both widths.

**Qual parte muda de lado?** A primeira linha ou grade acima da capa com pelo menos dois itens determina o grupo que se move. Em Compacto, a capa e as ações continuam juntas mesmo se você envolver a capa em uma linha só dela. Em uma coluna sem divisão lateral, a escolha fica indisponível. Um projeto antigo pode guardar a preferência até você criar uma divisão ou remover a opção. Em telas estreitas, uma divisão pode virar uma única coluna. Confira as duas larguras.

### Positioning a decoration

Select a banner or a decorative layer directly inside a stack. In Advanced, 0% puts the decoration at the start of the available space and 100% aligns its far edge with the inner edge of the stack. At 50% it is centered. The percentage uses the space left after insets and the decoration's size. If the art fills the stack, reduce its size before positioning it. A stack overlays its children, so it has no spacing control. Use a row or column for gaps.

Selecione um banner ou uma camada decorativa diretamente dentro de uma pilha. No modo Avançado, 0% encosta a decoração no início, 50% centraliza e 100% alinha a outra ponta à borda interna da pilha. O cálculo desconta os recuos e o tamanho da decoração, inclusive quando a proporção define a altura da pilha. Se a arte preencher a pilha, diminua seu tamanho antes de mover. Para separar itens com espaçamento, use uma linha ou coluna.

### Missing art and a conditional transition

Select Cover, Motion, Select and the installed condition. In the preview switch from a populated to an empty game. An unavailable action or missing image must never be needed to leave the page. To hide optional media when missing use `"when":{"media":true}`. Keep a text title and the native action outside the conditional group.

For example, `{"event":"select","target":"cover","effect":"scale","duration_ms":160,"intensity":80}` is invalid because selection ends within 140 ms. Set the duration to 120 and add `"when":{"installed":true}`. Repeat with reduced motion. In a JSON editor the schema provides type hints. Run the CLI check for event budgets, allowed targets and fallbacks.

Em Movimento, selecione a capa, escolha Seleção e condicione o efeito ao jogo instalado. O limite de Seleção é 140 ms. Se a duração de 160 ms gerar erro, use 120 ms e deixe o atraso em zero. Compare a prévia normal com o estado vazio. Para mídia ausente, condicione apenas a mídia à presença de arte. Preserve o título em texto, Jogar ou Instalar e Voltar.

## Library cards and Home shelves

On Desktop, choose game artwork for the Library background. Enable motion for the Library and add a Switch rule to Cards or the surface. Try a 120 ms linear dissolve with a 20 ms delay for installed games. Move between two games with different artwork. The destination game determines the condition. The selection changes immediately. Holding a direction skips repeated fades. A static wallpaper replaces game artwork. Reduced motion removes the outgoing image even during a fade.

On Big Screen, set the Library root gap and the inset of Cards. The same metrics drive drawn rows, pointer targets, visible ranges and gamepad columns. To keep covers focusable, the grid limits gaps to 0.25–4 rem and at most a quarter of the available grid height. The horizontal inset cannot exceed 4 rem or 10% of the width between the gutters. Compact layouts reserve room for the title and filters.

Use an installed condition on Badges to distinguish two adjacent games. Desktop can hide store, compatibility, tag and extension badges. Information controls optional metadata. Big Screen applies Information to the focused game's details and Badges to its achievement pill. Live status and the title remain available. Turning layout off restores the native roles. A user's hidden store badges stay hidden.

On Home, the Select event follows the displayed shelf, including Continue playing, Installed, collections and extension shelves. A local shelf with no matching role takes the surface rule. Move controls short vertical list displacement. Holding a direction cancels the movement and selection effects. Disabling Select never substitutes Move.

## Cartões da Biblioteca e prateleiras da Home

No Desktop, escolha a arte do jogo como fundo da Biblioteca. Ative o movimento da Biblioteca e adicione o evento de troca (`switch`) aos cartões ou à superfície. Experimente uma dissolução linear de 120 ms com atraso de 20 ms para jogos instalados. Alterne entre dois jogos com artes diferentes. A condição usa o jogo de destino. A seleção muda imediatamente. Ao manter o direcional pressionado, as trocas rápidas pulam o efeito. Um papel de parede fixo substitui a arte. O movimento reduzido descarta a imagem anterior mesmo durante a transição.

No Big Screen, altere o espaço do grupo principal da Biblioteca e o recuo de Cartões. O desenho, a seleção pelo ponteiro e a navegação pelo controle usam a mesma grade. O espaço fica entre 0,25 e 4 rem e ocupa até um quarto da altura útil da grade. O recuo lateral fica limitado a 4 rem e a 10% da largura entre as margens. A tela compacta reserva espaço para título e filtros.

Nos selos, use a condição de jogo instalado para distinguir duas capas vizinhas. No Desktop, a regra pode ocultar loja, compatibilidade, etiquetas e selos de extensões. Informações controla os metadados opcionais. No Big Screen, essas regras afetam os detalhes do jogo em foco e o selo de conquistas. O título e o estado da operação continuam disponíveis. Desligue o layout para restaurar a apresentação nativa. A preferência de ocultar lojas continua valendo.

Na Home, Seleção segue a prateleira visível, inclusive em Continuar jogando, Instalados, coleções e extensões. Uma prateleira local sem bloco correspondente usa a regra da tela. Mover controla o deslocamento vertical curto da lista. Segurar uma direção interrompe os efeitos. Desligar Seleção impede que o movimento de rolagem seja usado como efeito de foco.

## Checking how many covers fit

In **Create**, choose **Big Screen · Library** and start with **Compact**. Open the preview controls. Choose 1280 at 100%, then increase the zoom to 200%. The header gives the simulated width, height and effective width in rem. With a base of 16 px, the available width goes from 80 to 40 rem. Try 2520 for 21∶9 or 2560 for 32∶9. The plus and minus buttons keep this aspect ratio. A rule with `below_rem` of 75 stops matching at exactly 75 rem.

The sample row uses the native spacing and resting cover sizes. On Desktop, set the width of the Library body after the sidebar. The example uses your default card size and shape with the drawer closed. On Big Screen, set the display width. Change the Home or Library spacing to see how density affects each row. Use **Empty**, **Loading** and **Error** to check what remains without a selected game. The illustrations are fictional. Check hover expansion, actual titles, user overrides and scrolling in the separate test profile.

## Conferir quantas capas cabem

Em **Criar**, escolha **Big Screen · Biblioteca** e comece com **Compacto**. Abra **Prévia do layout**, escolha 1280 a 100% e aumente o zoom para 200%. O cabeçalho mostra largura, altura e largura útil em rem. Com base de 16 px, a área passa de 80 para 40 rem. Use 2520 para 21∶9 ou 2560 para 32∶9. Os botões de mais e menos preservam a proporção escolhida. Uma condição `below_rem` de 75 deixa de valer ao chegar a 75 rem.

A fileira de exemplo usa o espaçamento e o tamanho das capas em repouso da interface. No Desktop, informe a largura do conteúdo da Biblioteca depois da barra lateral. O exemplo usa o tamanho e o formato padrão das suas capas com a gaveta fechada. No Big Screen, use a largura da tela. Mude o espaçamento da Home ou da Biblioteca para ver o efeito da densidade na fileira. Experimente os estados vazio, carregando e erro. As ilustrações são fictícias. Confira a expansão da capa, os títulos reais, as preferências específicas e a rolagem no perfil de teste.

### Compound animation conditions

The optional gate on a motion rule accepts a single level of groups. The names are fixed, with no expressions or author code. For example, this gate requires media and at least one of installation or provider availability. A loading game suppresses the animation.

```json
{"gate":{"all":["media"],"any":["installed","provider"],"not":["loading"]}}
```

An absent or empty group imposes no restriction. Signal names may appear once per group. Import rejects a repeated signal, a nested group, a mandatory fact that must also be absent, or alternatives that are all impossible under the exclusions and the base `when`. The inspector and player ask the same rule about the same facts. Evaluation stops at the first failed check. No expression runs in the frame sampler.

- `media`, `installed`, `achievements` and `provider` follow the existing scene facts.
- `focus` and `selected` refer to the receiving card or shelf interaction. The desktop library reads the active and selected flags separately. Big Screen reports its focused tile and distinguishes moving from selecting.
- `loading` reports pending desktop game metadata in a composed page. Use the Loading sample to preview it.
- `wide` compares the viewport aspect ratio with 16∶9, inclusive. The preview uses the target size, independent of editor zoom.

Unavailable new signals are unknown. Neither a positive test nor an exclusion succeeds on an unknown signal. A different known true alternative can still satisfy the any group. A failed local rule never invokes an ancestor as a substitute.

### Reusable game badges

Open the **Placar** example from the generated `components` directory. Pick the star in the game page preview. Its caption, installation state and achievement count are three instances of a single decoration. Change a shared default in Advanced. Check the version and instance count and inspect the other two labels before saving. The two local content overrides keep their own meaning. Unlink one, change the shared definition again, then undo twice.

The game page accepts `style.badge` on a layer inside a stack. A linked instance and a width variant can override the value. Reset to inherit. The host supplies the text and approved icons. No expression, account field, arbitrary image URL or click action is accepted.

| Value | Content |
| --- | --- |
| `caption` | Original text, the default for existing layers |
| `star` | A star with the author's caption |
| `title` | Current game title and controller icon |
| `installation` | Installed or missing, from the current game |
| `achievements` | Unlocked and total, with a proportional bar. Partial results show only the unlocked count. An unknown value shows a dash |

Changing the content does not move the block or give it focus. Leave enough room for translations. A narrow badge truncates within its own bounds. Check the long-text sample, the no-achievements sample and a narrow window. The Studio uses fictional values. The game page reads its existing game state and counts achievements when a result arrives.

### Selos reutilizáveis na página do jogo

Abra o rascunho **Placar** na pasta `components` dos exemplos. Escolha a estrela na prévia. Os três selos usam o mesmo componente. No modo Avançado, selecione a definição compartilhada, confira a versão e o número de instâncias e mude a largura. As instâncias com conteúdo próprio mantêm os indicadores de instalação e conquistas. Desvincule uma delas, mude a definição novamente e desfaça as duas operações.

Em uma camada dentro de uma pilha, escolha legenda simples, legenda com estrela, título, instalação ou conquistas. A seta de restauração volta ao valor herdado. O Studio mostra dados fictícios. No jogo, um traço indica ausência de dados. Se a lista for parcial, o selo mostra a quantidade desbloqueada e omite a porcentagem. O selo não captura foco nem executa ações. Confira o texto longo e a janela estreita antes de exportar.

### Estante · library display controls / exibição da biblioteca

Generate the examples and open `components/Estante.irori-draft`. Choose Desktop → Library and select the cards. Set the cover caption and list row size separately. The small row under the covers demonstrates the list setting. At 86 rem of usable width the filter icon can also have text. Narrow layouts preserve the icon, and active filters show a count. The details switch affects optional metadata on both libraries. It never removes a task in progress or exposes a hidden field. The grid continues to reserve uniform rows when a condition varies per game.

Gere os exemplos e abra `components/Estante.irori-draft`. Em Desktop → Biblioteca, selecione Cartões. Escolha a legenda da capa e a altura da linha separadamente. A linha sob as capas mostra como fica o modo Lista. “Aa ≥ 86 rem” acrescenta o nome ao ícone de filtros quando há espaço. Filtros ativos mostram a quantidade. Na tela grande, a opção Detalhes também controla os dados secundários. O progresso de operações e os avisos continuam visíveis.

To try these settings outside Studio, install the Estante ZIP locally, choose the corresponding Library layout in Appearance, and change one preference. Default on that row restores the author's choice. Turning off layout restores the original tab settings. Check a narrow window, keyboard focus on a Hover caption, and both List and Grid before sharing.

Para testar fora do Studio, instale o ZIP da Estante localmente. Em Aparência, ative o layout da Biblioteca e altere uma opção. Padrão na linha recupera o valor do autor. Desligar o layout recupera as preferências originais da aba. Confira a janela estreita, o foco do teclado na legenda por aproximação e os modos Lista e Grade antes de compartilhar.

### Captions on Big Screen / Legendas na tela grande

On Home, a visible text layer shares the heading with native tabs. At launch, wrap the root in a stack in Advanced, add a layer and edit its caption. Short labels fit best. Visible captions appear in tree order, separated by a middle dot. The host keeps the status message, shortcuts, focus and input. Captions truncate when space runs out. Use the Game template for freely positioned decoration.

Na Home, a legenda divide o cabeçalho com as abas nativas. Na abertura, use o modo Avançado para envolver a raiz numa pilha, adicionar uma camada e editar a legenda. Use textos curtos. O Irori reúne os textos visíveis na ordem da árvore, separados por um ponto central. Os avisos, atalhos, foco e comandos continuam sob controle do aplicativo. Quando falta espaço, a legenda é abreviada. Para posicionar decorações livremente, use o modelo da página do jogo.

## R26 local preview · desktop game

Start with [Galeria](scene_projects/layout/galeria.json), [Orbita](scene_projects/layout/orbita.json) or [Bolso](scene_projects/layout/bolso.json).
These files contain the value of `scenes["desktop.game"]`. In the local kit use the
corresponding draft to open a full project. Save a copy before changing an old theme.

1. Open Create, choose the desktop game page and enable Advanced. Change the grid minimum
   and a direct child's span. A narrow grid wraps automatically. Actions stay in normal flow.
2. Select a stack decoration. Drag the four-way handle, hold Shift to lock the smaller
   movement or Alt to skip snapping. The inspector also accepts directional selection and
   confirmation. Its 0.0625 rem increment equals one logical pixel at 16 px per rem.
3. Select Cover, Motion, Page entry, then the timeline. Add X, scale and opacity. Try end
   times of 100%, 95% and 60%. Use the fixed time buttons to inspect the result. The
   shared cover switch connects the library to the game. Test that route in the running app.
4. To test rejection, change a lane to start 70, end 40. The interval is invalid.
   Set end to 90. Check the archive with `irori pack check THEME.zip --hub`.
5. A shared cover uses a page entry without delay, stagger, conditions or gates.
   It owns the native entry instead of the local recipe. Prefer a different artwork
   target for simultaneous tracks. Clearing motion, reducing motion or hiding the window
   skips travel. The studio sample alone cannot validate a route change.

## Prévia local R26 · página de jogo

Abra uma cópia do rascunho Galeria, Orbita ou Bolso. Os três arquivos JSON acima
contêm somente a cena da página do jogo. Para editar o projeto inteiro, use o rascunho.

1. Em Criar, escolha a página do jogo e ative Avançado. Ajuste a célula mínima da grade
   e as colunas ocupadas pelo filho direto. Em janelas menores as células passam para
   a linha seguinte. As ações permanecem no fluxo da página.
2. Selecione um selo na pilha. Arraste a alça ✥. Shift trava o eixo de menor movimento.
   Alt ignora o encaixe. As setas ou o controle navegam pelos ajustes do inspetor.
   Confirme para alterar o valor e use o botão central para restaurar a propriedade.
3. Para encostar o selo à direita, use X em 100%, pivô X em 100% e deslocamento X
   de −0,5 rem. Com 16 px por rem, isso deixa 8 px de margem. A referência opcional
   é o banner da mesma pilha. Sem ele, a referência volta a ser o interior da pilha.
4. Em Movimento, selecione Capa, Entrada na página e a linha do tempo. Adicione X,
   escala e opacidade. Finalize em 100%, 95% e 60%. A opacidade informa quanto retirar
   da imagem no início. O valor 80 deixa 20% visível. Os pontos intermediários usam
   o tempo local de cada faixa. Valores iguais de progresso mantêm a pose.
5. Para a capa compartilhada, escolha a entrada da capa sem atraso nem condições.
   O botão Cartões ↔ Capa liga as duas telas. Confira no aplicativo com layout e movimento
   ligados. A travessia tem prioridade na entrada. Para combinar efeitos, use o banner
   ou o selo como segundo alvo. Sem imagem pronta ou com movimento reduzido a troca é direta.
6. Para testar um erro, coloque início em 70 e fim em 40 numa cópia do JSON. Mude o fim
   para 90 antes de salvar. Verifique o pacote com `irori pack check TEMA.zip --hub`.

Os campos novos são opcionais no leitor da R26. Para distribuir a leitores antigos,
prepare um pacote separado sem eles. O piloto inclui alternativas da R24 e da R25.

### Composição, movimento e telas

- **Galeria**. Abra a árvore da página do jogo. Em Avançado, selecione a capa. Experimente Linha, Coluna, Linhas ocupadas e Colunas ocupadas. Cada área usa o ID do filho direto da grade. A primeira linha e a primeira coluna valem 1. Se duas áreas ocuparem a mesma célula, a segunda desce. Reduza a janela para ver a reorganização.
- Selecione o grupo `controls` dentro da pilha `deck`. Mova a alça ou ajuste X e Y. A posição se limita à área livre. Para criar espaço, diminua a largura do grupo ou aumente a altura da pilha. Uma pilha aceita um grupo interativo acima de até três decorações. Para mover mais de um controle de forma independente, use uma pilha por área da grade.
- **Bolso**. Abra Camadas e selecione `information`. A instância usa o componente Ficha e substitui o conteúdo de `body`. O título e a ficha compartilham o estilo. Para recriar esse exemplo, vincule o título, selecione as informações e escolha o componente no painel. Só aparecem trocas compatíveis. O editor protege os papéis obrigatórios, inclusive ao restaurar uma substituição.
- **Órbita**. No Big Screen, selecione Instalados, Coleções ou a raiz do Início. Experimente Plano, Leve, Profundo ou Máximo. A profundidade vale para a tela inteira. Zero mantém as capas planas. O botão de restauração devolve o layout ao tema. Se o perfil já fixou um layout, volte ao automático. Ative o movimento separadamente. Esquerda e direita trocam a capa. Para trocar a coleção, use cima e baixo. A prévia representa uma fileira com dados fictícios.
- Na linha do tempo, adicione um ponto à faixa ou a uma propriedade. Use ↝ para escolher a curva que chega a esse ponto. Marque dois alvos compatíveis do mesmo evento. Use ↘ ou ↗ para escalonar na ordem da árvore ou na inversa. A duração pode encolher para caber no evento. A transição compartilhada de capa fica fora desse grupo.
- Expanda o seletor de telas e use **Adicionar telas restantes**. O número indica quantas telas editáveis ainda faltam no escopo. Um único Desfazer reverte a inclusão. Projetos completos não exibem o botão. Telas protegidas e telas que recebem apenas as cores do tema continuam sob controle do aplicativo.

### Authoring across screens

In Advanced, pick a direct child of a game grid. Its ID names the area. Combine row and column starts with both spans. Requested cells have priority over automatic placement. On collision the later area moves down. A stack in each cell gives its native foreground an independent X and Y range without overlapping other controls. Native text may expand a row.

Link a native leaf from Layers and reuse it on a different leaf. Bolso demonstrates a shared card with a local content slot. The editor validates each replacement against the expanded roles on that screen. Select Installed, Collections or the Home root to adjust depth for the entire screen in [Órbita](scene_projects/layout/orbita-home.json). Clear the option to restore the regular layout. On a timeline, choose a curve for each incoming segment, mark compatible targets and use the arrows to sequence their starts. Reduced motion skips the wheel animation.

Expand the destination list to add missing screens in one undoable edit. The command reads the same registry as the application, respects the chosen scope and preserves existing work. Native menu, navigation and overlay hosts keep their focus rules. New editable screens must pass the registry matrix, including rendering a prepared layout and applying a motion track. Earlier readers need separate packages without the new fields.

### Desktop library widgets

Use the [Soft Console manifest](soft-console/manifest.json) for a complete example.
In `desk.shelf.console`, set `columns` (2–6, default 4) and `banner_span` (0–columns, zero keeps the tile width).
The switches default to false. Use `dots`, `raised` and `halo` for the background, card depth and focus ring.
Use `immersive` to collapse the toolbar and sidebar, `social_header` to move a friends tile into the header,
`compact_player` for a single playback action and `resume_icon` for a badge when space permits.


Place a version 1 panel under `scenes["desktop.library"].widgets`. The desktop
library renders it above the virtual collection when layout is enabled. Search,
focus mode and the open drawer keep the collection unobstructed. A local
override can also be empty. Choose **Use theme** in the library editor to
remove that override. Studio writes the project panel independently.

```json
{
  "version": 1,
  "rows": 1,
  "tiles": [
    {"span": 2, "parts": [{"source": "shelf", "filter": "favourites"}]},
    {"span": 1, "finish": "accent", "parts": [
      {"source": "count", "filter": "installed"}, {"source": "clock"}
    ]}
  ]
}
```

Each panel supports 12 tiles, 1–3 visible rows and 1–3 parts per tile. A span
uses 1–3 columns, capped by the available width. The schema lists all sources
and filters. Use `value` for a game title or ID, a category or store name,
a news source, a collection key from an installed extension, text or the
sample art names Tide, Summit and Dawn. Set `hide_empty` to omit empty data.
Activity covers 28 local calendar days. Retro totals come from cached
achievements of emulated games. News uses the existing local feed.

An `.irori-widget` is a JSON panel with exactly one tile. The configuration and
any embedded PNG travel with it. Review literal text, game identifiers and filter values before
sharing. Widgets cannot run commands, download media or install extensions.

With `desk.grid` enabled a point at (x, y) has cell index 6y + x. Tiles
reflow into fewer columns when necessary. Overflow remains scrollable.
An unnamed folder is always visible on its page. Frame overrides use
the game's key or the runner ID. Trigger and results settings are independent.

Use `selection` with a blank value for the banner, or `cover`, `logo`, or
`text`. The library supplies the focused game and the detail page uses its
own game. For `rediscover`, set the value to `new`, `30`, `90`, `180`,
`paused` (at least an hour played and 90 days away without known completion)
or `near` (at least 80% and below 100% of tracked achievements).
`latest` uses the five newest dated unlocks. `slideshow` cycles through
up to six games. `decor` accepts {time}, {date}, {game}, or an em dash
for a separator. For local `media` keys, import the image on each device.
Use `binding.png` for portable images. Snapshots may contain earlier text and game identifiers.
Review them before sharing.


## Desktop authoring in R40

Use `scenes.desktop.library.author.v1` in `requires_features` and a compatible
`min_irori_version` for packs which cannot fall back. Keep the existing
`widgets.version` at 1. Use `irori pack check PATH --hub --strict --json` to
treat warnings as failures during publication. Optional scene errors keep
the native fallback. Personal panels without a base snapshot stay independent.

Each query may use a single conjunction `all`, a list of alternatives `any`,
and a list of vetoes `exclude` (eight combined alternatives and vetoes).
Each predicate accepts boolean `installed`, `favourite`, `played`, exact
`genre` and runner ID `store`, and inclusive integer thresholds
`minutes_min`, `idle_days`, `achievements_min`, `achievements_max`.
Thresholds may reference parameter names. Missing dates or achievement
totals never pass those thresholds. Choose `library`, `title`, `minutes`,
`recent` or `achievements` for `order`. The last three are descending.
`limit` selects one to six items. Counts and total minutes include all matches.
Hidden games stay excluded. Series are optional counts in a collection.filter
result and require the existing separately authorized extension.

Use braces in `format` for title, game, year, genre, developer, publisher,
store, minutes, playtime, last_played, installation, achievements, count,
total_minutes or param.NAME. Metadata is displayed as plain text. Selection
can share achievement percentages from projected rows on the same panel.
Installation and achievement progress have separate units and sources.
Empty fields expand to an empty string. A tile can use a PNG directly in
a portable .irori-widget file. Only the embedded bitmap travels with the
tile. Named recipes, shared styles and translations belong to the theme.

[desktop-author.json](desktop-author.json) is the panel inside the Horizonte
demo. Define the referenced card templates in the library scene. Keep tile IDs
stable across updates. The kit namespace identifies related revisions.

- Choose a named card per shelf with `binding.template` or map library node
  IDs to named cards with `desk.kit.components`. Use `styles` for named frame,
  fit and finish values. Give each label an English default and optionally
  add language tags. A missing translation falls back to its base language
  and then English.
- On a shelf, use `focus` for pointer selection and `click: "select"` for
  explicit selection. A `selection` part with `follow` in the same panel,
  page and zone can consume that selection. Use `inspect` to preview on the first click and open on the second, or `toggle` to clear a repeated selection. Other native actions are
  `details`, `next` and `stats`. Use `bar` for achievement progress.
- Supply text in `loading`, `empty` and `unavailable`. Use `min_rem` and
  `max_rem` to condition rendering on available width. Place `mount` on
  the first part of a top or game tile to target a supported scene node.
  Verify the target in the applied layout.
- For a portable media part, set `binding.png` to a raw base64 static PNG
  of at most 9 KiB and 512 by 512 pixels. Avoid data URL prefixes.
- For extension data, use `source: "extension"`, the extension ID and
  collection ID joined by a colon as `value`, and `binding.series: true`.
  The collection may supply up to 28 unsigned 16-bit counts. See the
  [Pulso example](../../../examples/extensions/pulso/index.js).
