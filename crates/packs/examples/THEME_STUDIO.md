# Theme Studio

[First desktop theme](studio-guide/README.md) · [Five themes and downloads](stage/README.md) · [Design guide](studio-guide/design.md) · [Code guide](studio-guide/code.md) · [Troubleshooting](studio-guide/help.md)

[Library layouts and GIFs](LIBRARY_SHELF.md)

The notes below cover earlier versions in English and Portuguese. For the current desktop controls, start with the [visual guide](studio-guide/README.md).

Nesta versão, o editor, a prévia e a exportação são exclusivos do desktop. Ao abrir um projeto misto, o Studio cria uma cópia de desktop. O arquivo original fica intacto. O Big Screen continua com os controles da versão 1.7.1.

This build edits, previews and exports desktop themes. Opening a mixed project creates a separate desktop copy. The source file stays intact. Big Screen retains its 1.7.1 controls.

[Pack format and recovery](../../../docs/EXTENSIONS.md)

## R42 · Projetos, dependências e imagens por receita

- **Recentes** mostra até três miniaturas. A cor, o cabeçalho e os blocos vêm do rascunho salvo. O desenho é esquemático e dispensa as artes do usuário. Um arquivo indisponível mantém um atalho com ícone genérico. Abra um projeto e salve uma cópia para preservar o original.
- Em **Revisão → Dependências**, confira os provedores de selos e seções, as coleções, as referências a receitas, os dados do perfil e os anexos. Uma extensão ativa pode não oferecer conteúdo para o jogo atual. Uma coleção ainda não informada pode aparecer depois que o provedor responder. O relatório consulta o estado disponível. Ele não instala nem habilita extensões. Revise os créditos e as licenças dos arquivos incluídos.
- Para editar um cartão, abra **Widgets → Imagens → Receitas de cartão**. Essa seção aparece em projetos com receitas ou exceções salvas. Selecione o nome e confira onde o cartão é usado. Escolha uma imagem e clique em **Aplicar**. O ponto marca uma exceção. **Herdar** a remove, inclusive quando a receita deixou de existir. **Auto** força a escolha nativa. Desfaça no Studio ou cancele antes de aplicar.
- O mesmo ID de receita compartilha a regra entre as telas. Se houver vários destinos, a prévia de herança usa o primeiro destino em ordem de chave. Confira cada tela no launcher, pois os padrões locais podem variar. As regras de um bloco individual continuam tendo prioridade.

## R42 · Projects, dependencies and recipe images

- **Recent projects** shows up to three schematic thumbnails from saved palettes and layout hints. Missing files keep a generic shortcut. The profile stores only paths. Save a separate copy to keep the original intact.
- Expand **Review → Dependencies** to inspect badge and section providers, collections, recipe references, profile data and attachments. Enabled providers may have no data for a game. An unreported collection may become available later. This view reads existing state without installing or enabling extensions. Check credits and licenses before sharing.
- Open **Widgets → Images** on a draft with card recipes. Choose a recipe, inspect its destinations and apply a source. A dot marks an override. Inherit removes it, including stale entries. Auto explicitly requests native behavior. Cancel before applying or undo in Studio afterwards.
- A recipe ID shares one rule across screens. The preview uses the first bound slot in key order when inheriting. Check each destination in the launcher. Individual tile choices still take priority.

## R41 · Ícones, cartões e widgets

Use uma compilação de desktop com suporte a extensões desta branch. O número 1.7.1 identifica a base. Versões anteriores à R41 podem rejeitar os campos de imagem novos.

1. Abra `irori --theme-studio`. Escolha **Criar um tema**, **Personalizar** ou **Meus projetos**. Os últimos três rascunhos abertos ou salvos ficam no perfil, em `config/studio-recent.json`. Arquivos anexados precisam ser escolhidos novamente. A prévia ilustrada usa jogos fictícios.
2. Entre em **Widgets → Imagens**. Selecione **Tema** para mudar o padrão, ou escolha uma superfície. Em **Grade**, marque **Ícone do jogo**. Em **Prateleiras**, escolha **Capa**. A origem da imagem muda dentro do espaço reservado pelo layout. Tamanho, transparência, título e alternativa de capa são opções compartilhadas do tema.
3. Para mudar só um bloco de favoritos, selecione o bloco na galeria e escolha **Imagens → Ícone do jogo** no inspetor, quando disponível. **Herdar** retira a exceção. **Auto** escolhe o comportamento nativo. O ícone vem do próprio jogo. Se ele faltar, procure pelas iniciais ou pela capa quando habilitada. Uma miniatura pode aparecer depois das iniciais enquanto carrega.
4. Para montar um painel, procure um widget pelo nome ou filtre a galeria. Adicione um bloco, entre em **Grade**, selecione-o e escolha um espaço com **+** ou arraste. Acerte região, página, largura e altura antes de bloquear. **Versões** guarda até três cópias do painel. **Ctrl+K** nessa barra configura o gatilho e o painel de resultados separadamente. Use as setas no desenho e na faixa abaixo dele. O símbolo da busca é independente dos ícones dos jogos.
5. **Aplicar** em Widgets leva as edições ao rascunho do Studio em uma operação. **Cancelar** descarta a edição aberta. Na biblioteca, o editor rápido escreve no perfil pessoal. Use a restauração do tema nesse editor para retirar as substituições locais.
6. Em **Layout → Avançado**, selecione uma camada e expanda um grupo. Clique no nome de um parâmetro com símbolo de teclado, digite o valor dentro da faixa e pressione Enter. A vírgula e o ponto são aceitos em decimais. O valor central com ↺ restaura só esse parâmetro. Compare duas larguras. **Desfazer** retorna uma operação.
7. Em **Revisão**, verifique a comparação e a contagem de cenas alteradas. **Salvar rascunho** mantém um arquivo editável. **Experimentar agora** inicia um teste temporário no perfil ativo. Só confirme se quiser manter. Revise créditos, permissões e anexos antes de criar um ZIP. A escolha de imagem viaja com o tema. Os arquivos de ícone, o histórico de projetos e a biblioteca pessoal ficam no dispositivo.
8. Para recuperar a interface nativa, inicie com `irori --safe-mode` e desative o pacote problemático. Conserve o original ao abrir uma cópia de um projeto antigo. [Exemplos e comandos](DESKTOP_IMAGES.md).

## R41 · Icons, cards and widgets

Use a desktop build from this branch with extension support. 1.7.1 is the base version. Builds before R41 may reject the new fields.

1. Open `irori --theme-studio`. Choose a new theme or open a draft under Projects. Three recent draft paths stay in the current profile's `config/studio-recent.json`. Reattach shared assets manually. Sample games illustrate the layout.
2. In **Widgets → Images**, set the theme default or select a target. Choose game icons for the grid and covers for shelves. Changing media preserves the layout box. Icon size, transparency, title and cover fallback are theme-wide. Missing icons use initials by default.
3. To override a single favorites widget, select its tile and choose the game icon in the image inspector. Inherit removes the override. Auto explicitly selects native rendering.
4. Search the gallery, add a block and select an empty + cell or drag it into place. Set the page, region and size before locking it. Versions holds three panel snapshots. In the Ctrl+K tab, adjust the results panel on the diagram and the trigger with the row underneath. Its symbol is independent of game imagery.
5. Apply in the Studio commits the panel as one undoable draft edit. Cancel abandons the pending panel. The library shortcut edits your personal profile. Restore theme defaults there to clear local overrides.
6. In Layout → Advanced, expand a property group. Select a label with a keyboard symbol, enter an in-range value and press Enter. Decimal fields accept either separator. Reset a single property with ↺. Compare two viewport widths and undo to step back.
7. Review the before and after views, save an editable draft, then try it in the active profile. Confirm only to keep it. Review credits and attachments before exporting. The pack stores media choices. Your library, recent paths and game icon files stay local.
8. For recovery, start with `irori --safe-mode` and disable the affected pack. Keep the original when working on an older project. [Examples and commands](DESKTOP_IMAGES.md).

## Experimentar um visual no seu perfil

Abra **Aparência → Pacotes → Theme Studio** ou execute `irori --theme-studio`. Salve o visual atual em Perfis de aparência se quiser restaurá-lo depois de aplicar.

1. Em **Personalizar**, experimente Lago e Cinema. A paleta muda as cores de todos os modos incluídos no projeto. O estilo substitui a composição e o movimento só da tela selecionada. Desfazer recupera a versão anterior. Use as setas e Enter ou o direcional e a confirmação quando a galeria tiver o foco.
2. Abra **Criar** e selecione a capa na prévia. Arraste uma alça visível ou use os botões do painel. O posicionamento depende do contêiner. Abra **Componentes** para selecionar outra camada e **Estilos** para trocar o modelo. **Avançado** oferece controles adicionais sobre o mesmo rascunho.
3. Em **Movimento**, escolha um evento. Passe o ponteiro sobre uma miniatura ou navegue entre as opções para ver o efeito antes de escolher. Movimento reduzido mantém as amostras estáticas.
4. Clique em **Experimentar agora**. Alterne entre **Atual** e a edição com as setas laterais. Por padrão, a amostra usa conteúdo fictício. **Editar** ou Esc volta ao trabalho sem instalar nada.
5. Volte à edição na prévia, dê um nome à cópia e, se quiser, marque **+ Layout** ou **+ Movimento** quando disponíveis. Esses botões pedem a ativação dos recursos para a tela indicada. Preferências já ativas continuam valendo.
6. **Instalar e combinar** instala uma cópia local com um nome livre. Confira os recursos e escolha **Aplicar** para alterar o perfil. Cancelar nessa etapa mantém a cópia instalada e preserva o perfil anterior. Para combinar apenas pacotes que já tem, entre em **Personalizar → Combinar instalados**.

Guarde uma versão editável com **Salvar rascunho**. Para compartilhar, use **Projeto → Revisar ZIP** e confira os créditos e as permissões de cada recurso.

## Try a look on your profile

Open **Settings → Appearance → Theme** and scroll past **Pack slots** to **Theme Studio** or run `irori --theme-studio`. Save your current look in Appearance profiles first if you want to restore it after applying.

1. In **Customize**, pick Lago and Cinema. A palette changes the colors for every mode included in the project. A style replaces layout and motion for the selected screen only. Undo restores the previous state. With the gallery focused, use the arrows and Enter or the directional pad and Confirm.
2. Open **Layout** and select the cover in the preview. Drag an available handle or use the panel controls. The parent container determines which moves are possible. Open **Components** to select another layer and **Styles** to change the starter. **Advanced** exposes more controls for the same draft.
3. In **Motion**, choose an event. Hover over a thumbnail or move the selection to sample its effect before choosing. Reduced motion keeps these samples still.
4. Choose **Try now**. Use Left and Right to compare **Current** with your edit using fictional content. Choose **Edit** or press Escape to return without installing anything.
5. On the edited side, enter a name. When available, **+ Layout** and **+ Motion** request activation for the displayed screen only. Existing opt-ins remain in effect.
6. **Install and mix** installs a new local copy with an available name. Review the resources and choose **Apply** to change the profile. Cancelling here keeps the local copy and leaves the profile unchanged. Use **Customize → Mix installed packs** to work with existing resources.

Keep an editable copy with **Save draft**. For distribution, use **Project → Review ZIP** and check credits and permissions for every asset.

## Galeria, edição direta e transições

Abra **Galeria de temas** em Personalizar ou na área de extensões. Brasa combina uma capa lateral com destaque laranja. Órbita usa uma composição central. Argila usa tons claros e uma coluna compacta. Clique no cartão ou use o direcional e confirme. Se houver alterações em andamento, confira a confirmação antes de trocar de projeto. Os três temas acompanham o editor e funcionam sem internet. O **Catálogo online** usa a distribuição assinada separadamente.

| Tarefa | Como fazer |
| --- | --- |
| Trabalhar com mais espaço | Em Criar → Painel, clique em **Ampliar tela** ou pressione F. Alterne com as setas, selecione um bloco e use G para ver guias e medidas. Esc ou Voltar fecha a ampliação. |
| Ajustar uma posição | Em uma pilha da página do jogo, arraste a alça de posição. Shift trava o eixo e Alt suspende o encaixe. Com as guias ligadas, o encaixe considera os quartos do espaço livre, as bordas e os centros dos blocos irmãos. A alça inferior ↕ ajusta a altura em passos de 0,25 rem. Ao editar a base, a altura explícita substitui a proporção fixa. Ctrl + Z desfaz o gesto. Alt + seta move 0,125 rem e Alt + Shift + seta move 1 rem. Em uma lista ordenável, Alt + seta muda a posição entre irmãos. |
| Compor painéis | Em Atividade, Downloads, Emuladores ou detalhes de um prefixo Wine, selecione a raiz. Escolha linha ou coluna e ajuste o intervalo. A linha empilha os dois blocos quando a largura útil fica abaixo do limite escolhido (mínimo de 84 rem). Compare duas larguras em Prévia do layout. Para inverter a ordem, selecione um dos blocos e mova-o. Os dados são ilustrativos e as ações permanecem nativas. |
| Editar menos campos por vez | Em Avançado, expanda Componentes ou Opções conforme a tarefa. Em Camadas, a árvore fica aberta. Na base de um grupo compatível do Jogo ou do Início, troque entre linha e coluna sem refazer os blocos. |
| Ajustar animações | Em Movimento, abra Linha do tempo. Clique numa faixa para ver o instante. Arraste o corpo para mudar o início, a ponta direita para mudar a duração ou o marcador para mover um quadro-chave. Solte na mesma faixa. A capa compartilhada começa imediatamente. Alinhar finais sincroniza os términos das faixas compatíveis. A preferência de movimento reduzido tem prioridade. |
| Reaproveitar um componente | No modo Avançado, abra Camadas, escolha um bloco nativo e use **Salvar componente**. Em outra tela do mesmo projeto, escolha um bloco de destino e um cartão em **Componentes salvos**. A tela recebe uma cópia do estilo com créditos e licença. O conteúdo e as ações continuam sendo os do destino. Salve o rascunho para conservar a biblioteca. |
| Coordenar a entrada de várias telas | Em Movimento → Transições entre telas, **Juntos** inicia os blocos ao mesmo tempo e **Cascata** escalona os blocos compatíveis. O comando substitui as entradas das telas presentes no modo escolhido. No desktop inclui Biblioteca, Jogo, Atividade, Downloads, Emuladores e detalhes do prefixo Wine. Outras interações permanecem. Desfazer reverte a sequência inteira. Ative Movimento nas telas desejadas antes de avaliar a transição no aplicativo. |
| Usar conteúdo local | Em **Experimentar agora**, escolha **Meus jogos** na página de jogo, biblioteca, início ou abertura compatível. As setas ao lado do botão percorrem até 11 jogos visíveis. A prévia pode usar imagens locais ou já em cache. Capas ausentes mostram o título e banners sem arte usam a ilustração padrão. Saia da prévia para limpar a seleção. Jogos ocultos ficam fora da amostra e os dados locais ficam fora do rascunho e do ZIP. |

Na galeria, use **Abrir pasta de temas** (O). Percorra os cartões com as setas ou troque de página com Page Up e Page Down. Confirme com Enter. Um projeto .irori-draft abre para edição. Um .irori-pack.zip exige permissão de cópia visual do autor e recebe uma identidade nova. As cópias da galeria deixam a mídia de fora. Para instalar os arquivos originais, use Importar ZIP. Para compartilhar sua criação, dê um nome, escolha **Revisar ZIP**, teste localmente e salve em um arquivo novo.

A leitura é pontual, sem subpastas nem links simbólicos. Abra a pasta de novo para atualizar. Por leitura, o Studio lista até 512 entradas, tenta até 48 arquivos, aceita até 2 MiB por arquivo e 8 MiB no total e mantém até 24 projetos válidos. Divida coleções maiores em pastas. A leitura por si só não instala pacotes nem concede permissões.

## Gallery, canvas and scene transitions

In Customize or Add-ons, open **Theme gallery**. Select Brasa for a warm split layout, Órbita for a centered composition, or Argila for a compact light layout. Confirm any pending changes before replacing your project. The gallery works offline. **Online catalog** uses the signed community distribution.

- In Create, press F to focus the canvas and G to display guides and measurements. Use arrows to select a block. Escape or Back returns to the panel. In a game stack, hold Shift while dragging to lock the axis or Alt to bypass snapping. Alt + arrow nudges by 0.125 rem, or 1 rem with Shift. On reorderable lists it moves the selection among siblings.
- On the game canvas, use guides to snap to sibling edges and centers. The lower ↕ grip sets the height in 0.25 rem steps, replacing a fixed aspect ratio in the base layout. Ctrl + Z reverses the gesture.
- In Activity, Downloads, Emulators or Wine prefix details, select the root to change direction and spacing. Rows stack below the selected usable width (at least 84 rem). Reorder the two native sections independently. Compare wide and narrow previews. Sample data is illustrative.
- In Advanced, expand Components or Options as needed. Layers keeps the tree open. Compatible groups in the Game base layout can switch between rows and columns while keeping child blocks.
- Open the timeline in Motion. Click a lane to seek. Drag its body to offset the start, its right edge to change duration or a marker to retime a keyframe. Drop on the same lane. Shared covers start immediately. Align ends synchronizes compatible tracks.
- In Advanced → Layers, select a native block and choose **Save component**. Select a destination on another screen and choose its card in **Saved components**. The project stores a local copy of the style and attribution. Native actions stay with the destination. Save the draft to keep the components.
- Under Motion → Scene transitions, **Together** or **Cascade** replaces entry effects for existing screens in the current mode. Desktop covers Library, Game, Activity, Downloads, Emulators and Wine prefix details. Undo reverts the group in one step. Enable motion per screen to see it in the app. Reduced motion takes priority.
- In Try now, choose **My games** on a supported preview to browse up to 11 visible titles. Local and cached images are eligible. Hidden games are excluded. Leaving Try now clears the selection. Titles, paths and images from this preview stay out of drafts and exported packs.

Open a theme folder (O) in the gallery. Use the arrow keys, Page Up, Page Down and Enter. Open a named .irori-draft or start a fresh visual copy from an author-approved .irori-pack.zip. Local cards omit media. Use Import ZIP for original packages. Name your project and choose Review ZIP to test and save your own package.

Reopen a folder to refresh it. Each scan considers up to 512 entries at one level, tries up to 48 matching files (2 MiB each, 8 MiB total) and keeps up to 24 validated designs. Symbolic links are skipped. Scanning performs no installation or permission changes.

## Sharing an appearance

In Desktop Appearance, open Packs and choose Share appearance. Enter a name, select the surfaces and optionally choose replacement files. Give each replacement its credits and license and confirm your right to share it. Click Review ZIP. Check the illustration and color adjustments. Click Test locally, then Save to a new file. Edit discards the generated archive. Cancel leaves your installed theme untouched. To use the file later, choose Import ZIP and confirm the package review.

The app uses `irori_packs::share::Draft` to describe a visual snapshot. Give it a public name of 1 to 60 characters. Letters, numbers, spaces and simple punctuation are accepted. A name determines a stable community ID, with a short digest for names without a Latin slug. Rename before distributing if the ID is already in use.

The review shows the public manifest, the minimum text and accent contrast on desktop, and each proposed color change. Text needs 4.5 to 1 and accents need 3 to 1 against both the background and panel. If there is no common readable choice, edit the base colors. Review does not change the installed theme.

By default the ZIP contains only `manifest.json` and `preview.png`. The illustration uses a fictional library at 1280 by 800. Layouts are illustrative. It never loads your titles, game art, account, activity, scripts, paths, local collections or credentials. Theme-specific media falls back to native assets. A recipient can use the standard local import without installing code.

Optional replacement files require explicit redistribution rights, credits and license for each resource. Credits are public in `asset_credits`, keyed by the destination below. Any required license notices remain the author's responsibility. Check font licensing and embedded naming information before attaching a font.

| Destination | Content |
| --- | --- |
| `wallpaper.png` | PNG, JPEG or WebP, 320 by 180 through 2560 by 1600, re-encoded as PNG without metadata |
| `fonts/display.ttf` | Valid non-reserved TrueType font up to 2 MiB |
| `icons/play.svg` | Plain guarded SVG, up to 64 KiB, for desktop |

The test imports the reviewed ZIP into an empty temporary profile and checks both visual slots. It cannot activate a theme in the running profile. Save writes exactly those bytes to a new file. Choose another name if the destination exists.

## Try a local combination

1. In Appearance, Packs, choose **Try**. Select an installed pack and choose **All** or one of its available resources. All keeps resources the selected pack cannot supply. Pick a different pack to mix in another resource. Choose the built-in source to restore a slot. Individual sources take priority over the main pack.
2. Review the source changes below. Choose the Desktop typeface, artwork, scene layout and motion independently. A pinned resource stays when you change the primary pack. Select its curved arrow to follow Desktop again. Selecting the built-in source instead keeps that resource local even after another theme change. Open a screen to opt in to its layout and motion separately. Reduced motion wins. A missing resource uses the built-in fallback.
3. Choose **Compare**. Both sides use the same fictional game and target width. Use Left or Right to change screens, and the width button to cycle through 1280, 1920, 2560 and 960 pixels on scene previews. The preview fits into the available area. Built-in layouts without scenes show a classic-layout label. Palettes are illustrations. Media, installed fonts and sounds need an in-app check.
4. **Back** keeps your pending edits. **Cancel** abandons them. **Save as** returns to the naming field if you want a reusable look. **Apply** confirms the combination. Reopen Appearance profiles and choose **Undo** then **Apply** to recover the last visual change. Undo keeps one previous look across restarts, including when the profile list is full. It cannot restore uninstalled files.

## Experimentar uma combinação local

1. Em **Aparência → Pacotes**, escolha **Testar**. Selecione um pacote instalado e use **Todos** ou um dos recursos disponíveis. Todos mantém as fontes anteriores dos recursos que faltam. Selecione outro pacote para misturar ícones, sons ou glifos. Use **Padrão** para restaurar um recurso. Uma escolha individual tem prioridade sobre o pacote principal.
2. Confira as mudanças de origem pelas setas. No Desktop, escolha a fonte, a arte de fundo, a disposição das cenas e o movimento de forma independente. A troca do pacote principal mantém essas escolhas. Selecione a seta curva para voltar a seguir o Desktop. A opção **Padrão** mantém o recurso local mesmo ao trocar de tema. Abra uma tela para ativar a disposição e o movimento. Reduzir movimento continua valendo. Um recurso ausente volta ao padrão.
3. Em **Comparar**, use esquerda e direita para alternar as telas. Os dois lados usam o mesmo jogo fictício e a mesma largura. Nas cenas, pressione o botão de largura para alternar entre 1280, 1920, 2560 e 960 pixels. As prévias cabem no espaço disponível. Um aviso identifica a disposição clássica sem cena. A paleta é ilustrativa. Confira as mídias, fontes instaladas e sons no aplicativo.
4. **Voltar** mantém os ajustes pendentes. **Cancelar** descarta tudo. **Salvar como** permite dar um nome à combinação. **Aplicar** confirma a mudança. Para voltar depois de confirmar, abra **Perfis de aparência**, escolha **Desfazer** e aplique. Uma cópia do visual anterior permanece depois de reiniciar, mesmo com a lista cheia. Arquivos desinstalados precisam ser reinstalados.

### Six sources in one look · Seis origens no mesmo visual

Install [the five individual examples](README.md#try-a-single-resource) and Compacto. Choose Argila as the main theme, Orbita for icons, Caderno for the font and Lago for artwork. Pick Compacto for the layout and Brisa for motion. Enable both switches on Game page. Compare the scene, check the source list and apply. Switch the main theme once more and check the pins. The comparison is a layout and color preview. Verify the actual typeface, icons and background in the app after applying. A motion target absent from the chosen tree stays inactive.

Instale [os cinco recursos individuais](README.md#try-a-single-resource) e o Compacto. Escolha Argila como principal, Orbita para ícones, Caderno para a fonte e Lago para as artes. Selecione a disposição do Compacto e o movimento do Brisa. Na página do jogo, ative os dois controles. Compare a cena, confira a lista de origens e aplique. Troque o tema principal e confira se os recursos fixados continuam escolhidos. A comparação mostra disposição e cores. Confirme a fonte, os ícones e o fundo no aplicativo após aplicar. Se o alvo de um movimento não existir na disposição selecionada, o efeito fica inativo.

## Switch between local looks

Open Appearance, Packs, Appearance profiles. To keep your starting point, select Current, give it a name and choose Save as, then Apply. Try a different combination of desktop, Big Screen, icons, glyphs and sounds. Save the new look under a second name. Select either profile to review its sources before applying it. Cancel closes the editor and discards pending edits.

Save as duplicates the selected look. Replace with current keeps the selected name and takes a fresh snapshot of the active appearance. Rename and Delete affect the list only after Apply. Each device can store up to 12 profiles with names up to 40 characters. A missing explicit source falls back to the bundled resource. Reinstall the same pack ID or select another source and replace the saved look.

Profiles reference local packs. They remember layout switches, palette choices, covers and home shelf preferences. Layout and motion switches and author-exposed scene choices are separate for each screen in each saved look. With no saved looks the existing shared pack options still work. Once you save a look, edits to individual theme controls are layered over the previous shared settings. Reset a field to inherit the shared value. Older looks inherit those same values until edited. Options for functional extensions stay separate. Accounts, files, input settings, permissions and accessibility settings stay outside these snapshots. Use Share appearance to export a portable theme.

Expand a screen in a saved profile to edit its scene choices. Selecting Default follows the author again, including after an update. An explicit choice stays fixed even if it currently matches the default. A disabled layout or motion switch keeps its overrides for later. Apply saves all edited profiles together and activates the selected one. If a preview is running, finish it first. If another window has changed the look, cancel and reopen to review the latest choices. On a write error the saved look stays in place.

### Desktop, handheld and TV

Select Current, then **+ Desk**, **+ Portable** or **+ Couch** to start with comfortable, compact or spacious spacing. Rename if needed and choose Apply. A theme supplying its own density can override the desktop setting. For a saved look, choose whether to save confirmed edits automatically. A preview alone never updates the saved copy. Select Current and Apply to detach. Duplicate with Save as before replacing a favorite.

To follow a context, select a look and toggle a mode under Switch profiles automatically. Select it again to unassign. Each mode has one target. A new binding takes effect on a future transition or launch. With bindings present, multiple active displays take priority, then Steam Gamepad UI, then Big Picture or desktop. A single external screen alone does not count as multiple displays. The app waits 350 ms for the display configuration to settle. A manual switch holds until a context change. Transitions during a dialog or preview are skipped. Choose a look manually after closing if needed.

### Mesa, portátil e TV

Abra **Aparência → Pacotes → Perfis de aparência**. Selecione **Atual** e use **+ Mesa**, **+ Portátil** ou **+ Sofá** para começar com espaçamento confortável, compacto ou amplo. Um tema que controla a densidade pode ter prioridade. Para duplicar, selecione o perfil, escreva outro nome e use **Salvar como**. Compare as fontes e as mudanças indicadas por setas. **Aplicar** confirma e **Cancelar** descarta as edições. Duplique o favorito antes de substituí-lo.

Sem perfis, as opções internas do tema continuam compartilhadas. Ao salvar um perfil, cada opção editada passa a ter um valor local. Restaurar a opção volta a seguir a preferência compartilhada. A gravação automática é opcional e acompanha apenas mudanças confirmadas. Para desligar o vínculo, selecione **Atual** e aplique. As extensões funcionais mantêm suas configurações separadas.

Selecione um perfil e marque um modo em **Trocar perfil automaticamente**. Para remover a associação, pressione o mesmo botão. A regra vale na próxima entrada no modo ou na abertura do aplicativo. Quando configuradas, várias telas ativas têm prioridade, seguidas pela interface de controle do Steam, Big Picture e Mesa. Uma tela externa sozinha não conta como várias telas. O Irori espera 350 ms pela estabilização da configuração. A troca manual permanece até o contexto mudar. Se a tela for desconectada durante uma edição ou prévia, o diálogo e o rascunho permanecem abertos. Se necessário, escolha outro perfil manualmente depois de fechar.

### Transfer a look offline

At the end of **Appearance profiles**, select **Export**. Review the list, then save under a new filename. On another machine choose **Import**, open the file, give the new copy a unique name and choose **Add**. Check its screen switches. **Cancel** discards it and **Apply** activates it. Your other profiles remain separate. Switch back to the original to undo the change. Install any missing packs separately and reimport if you want their resources.

The `.irori-profile.json` recipe is limited to 96 KiB. A profile with individual Desktop sources uses v2 with up to ten references. The four extra positions are font, artwork, scene layout and motion. Other profiles continue to use v1. That version carries visual choices, switches for registered editable screens and up to six references to installed packs with public-format IDs and a numeric release. Sizes are unpacked bytes reported at export. A dash means no recognized license was supplied. Metadata does not grant rights. The recipe contains no media. Use **Share appearance** to include files you are allowed to distribute. A reference never triggers a download.

The file omits profile and local theme names, automatic rules, shelf identifiers, custom variant names and unrelated settings. Missing versions, private IDs and incompatible sources use built-in resources. Supported controls are stored as numbers in schema order. Exact releases are required. To test recovery, change `version` to `99` in a copy. Import must reject it without editing the list. Reopen the original.

### Transferir um visual sem rede

No fim de **Perfis de aparência**, escolha **Exportar**, revise as dependências e salve com um nome novo. Em outro aparelho, escolha **Importar**, abra o arquivo, dê um nome exclusivo à cópia e escolha **Adicionar**. Confira os controles de cada tela. **Cancelar** descarta a cópia e **Aplicar** ativa o novo perfil. Para voltar, selecione o perfil anterior. Instale separadamente os pacotes ausentes e importe outra cópia para usar esses recursos.

O arquivo `.irori-profile.json` tem limite de 96 KiB. Com recursos individuais do Desktop, o formato v2 aceita até dez referências. As quatro posições adicionais correspondem a fonte, arte, disposição de cenas e movimento. Os demais perfis usam o formato v1, que inclui escolhas visuais, controles das telas editáveis e até seis referências com identificador de formato público e versão numérica. Os tamanhos indicam bytes descompactados na origem. Um traço indica licença desconhecida. A referência não autoriza redistribuição nem inicia downloads. Para incluir mídias com autorização, use **Compartilhar aparência**.

Nomes de perfil e tema local, regras automáticas, identificadores das prateleiras, nomes de variantes personalizadas e dados de conta ficam fora. Se faltar a versão exata ou a origem for privada, a cópia usa os recursos do Irori. Os controles usam números na ordem do esquema. Experimente trocar `version` por `99` numa cópia. A importação deve recusar a versão sem alterar a lista. Abra o original para continuar.

## Editable theme projects (draft version 2)

[Compose a layout and animate a selection](SCENES.md). Older v1 drafts open as copies. Use a different filename for the new draft.

To make your first theme, open Appearance, Packs, Theme Studio or run `irori --theme-studio` in a build with extensions enabled. Safe mode and viewer mode keep editing disabled. See [Arrange a page](README.md#arrange-a-page-in-theme-studio) for the layout controls.

1. Open **Project** and choose Aurora. Enter a new public name on Project and select both screens. Your installed theme stays active. Switching projects after an edit asks before discarding it.
2. Choose Desktop and change the accent. The palette button opens the wheel. The source appears below each setting. Use its circular arrow to restore the starting value.
3. With the editor focused, use Up and Down to choose a row, Left and Right to adjust, Page Up and Page Down to change groups, Space to edit and Backspace to reset. Use Ctrl+Z and Ctrl+Y or the Undo and Redo buttons. Text fields keep their own editing shortcuts.
4. Open Options to let people change individual settings. Sharing the visual design for copies is a separate opt-in. Open Compare. Desktop opens the 1280 by 800 palette comparison. The samples use the portable palette and contrast corrections, with fictional titles. System colors, custom fonts, personal media, accessibility preferences and game-specific accents can change the final result.
5. Save draft if you want to continue later. To share, choose Review ZIP, check the included files and run Test locally. Save the ZIP. To install it on another profile, choose Install local in Addons and select the ZIP.
6. After a successful test you can also choose Prepare for review. Enter a public author name, license and release notes. The minimum Irori version is the current build. Review the file list, metadata and hashes. Save a separate review ZIP for a maintainer. This action never uploads files or signs a release.

A local `.irori-draft` stores the current portable values for both surfaces, option labels and explicitly attached resources. Keep it private. It can contain unfinished work or hidden media that you chose not to export. It contains no history, account identity or paths. Open without files to keep only the visual settings, or recheck redistribution rights before restoring licensed files. The reader accepts up to 12 MiB, validates each included resource again and rejects unknown versions. Saving always requires a new filename.

### Release a new version

Open your own saved draft and keep the public name. In **Project → Theme version**, start from `0.1.0` and choose one change.

| Choice | Example | When to use it |
| --- | --- | --- |
| Patch | `0.1.1` | Fix spacing on a small screen. |
| Minor | `0.2.0` | Add an optional effect. |
| Major | `1.0.0` | Announce a redesign that changes existing choices. |

With focus on the panel, press **Page Down** to reach the version controls. Use left or right and confirm. Undo and redo work here. Save a new draft, review the ZIP and compare its ID and version with the last release. Keep both archives. Preparing a file for review stays offline. A new project or an authorized copy starts at `0.1.0`.

After the first release, the suggested names include the version, for example `theme-0.2.1.irori-draft` and `community.solstice-0.2.1.irori-pack.zip`. If an older Studio flags a private field, keep your original file and reopen it in the version that wrote it. See [the local upgrade and recovery exercise](SCENE_TESTING.md#test-a-theme-update-and-return-to-the-original).

### Criar uma nova versão

Reabra seu rascunho e mantenha o nome público. Em **Projeto → Versão do tema**, partindo de `0.1.0`, escolha **Correção** para ajustar espaçamentos (`0.1.1`), **Melhoria** para acrescentar um efeito opcional (`0.2.0`) ou **Principal** para uma reformulação que altera escolhas existentes (`1.0.0`). Cada botão mostra o próximo número.

Com o foco no painel, fora do campo de texto, pressione **Page Down**, escolha com as setas laterais e confirme. Você pode desfazer e refazer. Salve em outro arquivo e confira o ID e a versão em **Revisar ZIP**. Guarde as duas versões. Preparar o arquivo para revisão é uma operação local. Um projeto novo ou uma cópia autorizada começa em `0.1.0`.

Depois da primeira versão, o nome sugerido inclui o número, por exemplo `theme-0.2.1.irori-draft` e `community.solstice-0.2.1.irori-pack.zip`. Se um Studio antigo apontar um campo privado desconhecido, preserve o original e volte ao Studio que gravou o arquivo. Veja [como testar a troca e recuperar o tema](SCENE_TESTING.md#test-a-theme-update-and-return-to-the-original).

### Compare the opened project with your edits

In **Project**, start with **Compact**. Open **Create**, select the Desktop game page and apply **Cinema** to that screen. **Before** in Create recalls the project as you opened it. The active appearance is a separate starting point in Project.

In **Compare**, the original cover and the edited banner should appear side by side. Use Left and Right to switch screens. Up and Down scroll both samples. Use Page Up or Page Down for the Desktop palette. The palette buttons are available with the pointer too. Undo and redo without leaving Compare. Changing the sample does not apply a theme.

Both sides use the same fictional data, target width and zoom from Create. A change in type size can change where a column stacks. The preview fits the two results to a common scale. If a project has no composition for a screen, the label for classic regions replaces that sample. For motion, use **Play** in Layout. Compare shows a still image.

### Comparar o projeto aberto com a edição

Em **Projeto**, escolha **Compacto**. Abra **Criar**, selecione **Desktop · Página do jogo** e aplique **Cinema** só nessa tela. **Antes** em Criar recupera a composição que veio com o projeto. Para partir da aparência em uso, escolha **Atual** na aba Projeto.

Em **Comparar**, confira a capa original à esquerda e o banner novo à direita. Use Esquerda e Direita para percorrer as telas. Cima e Baixo rolam as duas amostras. Para ver as paletas, use o botão **Desktop** ou Page Up e Page Down. Desfaça e refaça sem sair de Comparar. Escolher uma amostra mantém o tema instalado como estava.

Os dois lados usam os mesmos dados fictícios, a mesma largura de destino e o mesmo zoom de Criar. Mudar a fonte pode fazer uma coluna descer mais cedo. As duas composições são reduzidas na mesma proporção. Quando uma delas não existe, o Studio indica **Regiões clássicas** naquele lado. A comparação é estática. Confira a animação em **Layout → Movimento → Reproduzir**.

## Which starting point should I use?

**Project** creates a whole design. **Create** changes just the selected destination. If you already have unsaved edits, choose Cancel to keep them. The initial choice in the replacement prompt is Cancel.

| Start | What you get |
| --- | --- |
| Current | The appearance at the time the dialog opened. |
| Aurora | The built-in example with its default palette and controls. |
| Blank | Editable screens with essential actions and no authored motion. |
| Cinema, Compact or Showcase | A set of compositions for the editable destinations with a classic game page and Home fallback. |
| Copy theme | An eligible installed theme, including its available scenes even if they are disabled in your profile. |

Use the directional buttons and Confirm or the arrow keys and Enter to choose a starting point. When editing text, leave the text field first. The copy picker shows one name at a time. Left and Right wrap between available themes. Check the full ID below the name. The tooltip also shows the full name. Use a fresh project name before exporting.

The optional v2 boolean `allow_remix` defaults to false. Only an explicit true value enables Copy theme. Current and Share appearance use Aurora for a restricted surface and indicate the affected surface. The other surface keeps its own settings. A permitted layout-only theme uses Aurora's palette if the author supplied none. Selecting a theme checks its permission again. A copy does not carry over the source's author, project name, media, option labels, unrelated metadata or permission flag. Copying visual settings grants no license for the artwork. Embedded components retain their own credits and licenses.

Current keeps the enabled parts of each supported scene and resolves only author-exposed defaults for density, cover side and intensity. With motion alone, it keeps surface rules and skips rules for omitted blocks. Named local variant selections, profile names and disabled layers stay out. Use Copy theme for the complete editable design.

### Como escolher o ponto de partida

**Projeto** inicia o tema completo. **Criar** altera apenas a tela selecionada. Em Projeto, escolha Atual, Aurora, Em branco, Cinema, Compacto ou Vitrine. Em branco mantém as ações essenciais e começa sem animações. Se já fez alterações, a confirmação começa em Cancelar. Use as setas e Enter ou o direcional e o botão de confirmação. Dê outro nome ao projeto antes de exportar.

**Atual** captura a aparência ao abrir o diálogo. Cada lado usa sua própria permissão. Se o autor de um tema não permitir cópias, Atual e Compartilhar aparência usam Aurora naquele lado e mostram um aviso. O outro lado mantém seus ajustes. Apenas as partes ativadas de cada cena entram na cópia. Com movimento sem layout, ficam as regras da tela, sem os efeitos ligados aos blocos omitidos. O tema incorpora as escolhas de lado da capa, densidade e intensidade oferecidas pelo autor. A seleção local de variante e os nomes dos perfis ficam de fora.

Para editar todas as cenas disponíveis, use **Copiar tema**. Passe pelos temas com Esquerda e Direita e confira o identificador completo abaixo do nome. A dica do botão também mostra o nome inteiro. Apenas um manifesto v2 com `allow_remix` igual a `true` autoriza essa cópia. O editor confere a permissão novamente na escolha. Um tema de layout sem paleta recebe as cores do Aurora. A cópia não herda a autorização, os arquivos nem a identidade do autor. Os componentes incorporados mantêm seus próprios créditos e licenças. Confira os direitos de cada arquivo que decidir anexar.

Expose any of the six destinations listed under Author options. The initial values come from the reviewed design, including contrast adjustments. Use whole numbers up to 6 for exposed lift and 24 for radius. An automatic accent switch represents Off or Accent only. Changing the target removes incompatible options and attachments from the export. Settings remain in the draft for later use. This initial editor writes option schema version 1.

The editors keep at most 100 actions. Replacing heavy files can shorten undo history to limit retained resources to 24 MiB. A branch after Undo clears Redo. Neither the selected theme nor the saved settings are edited. A release review packet uses the same package, preview and public metadata validation as `irori pack submit`. It requires an explicit confirmation and is never sent automatically.

## Editing in a narrow window

In **Create**, choose a starting point and select **Advanced**. When the window is narrower than 59 rem or shorter than 28 rem, the editor shows one area at a time. Increasing the interface text size can also switch to this view.

1. In **Components**, choose a block by name and ID. Each chevron marks another level in the tree.
2. In **Canvas**, click a different block to select it. **Inspector** shows the selected block. Press its name to reopen the tree.
3. Use Page Up and Page Down or the controller triggers to switch areas. Return to the inspector to continue at the same control. The arrow keys and D-pad move between commands. In the 1:1 canvas they pan the view.
4. In **Motion**, start playback to see the canvas. Use Stop, Enter or Confirm to end the preview. Switching to the tree or the inspector also stops playback.

Changing areas leaves your project and undo history untouched. Enlarge the window to see the canvas and controls side by side.

## Editar em uma janela estreita

Em **Criar**, escolha um modelo e selecione **Avançado**. Abaixo de 59 rem de largura ou 28 rem de altura, o editor exibe uma área por vez. Aumentar o texto da interface também pode ativar esse modo.

1. Em **Componentes**, procure o bloco pelo nome e pelo identificador. Cada sinal › indica um nível da árvore.
2. Em **Tela**, clique em outro bloco para selecioná-lo. O **Inspetor** mostra o bloco escolhido. Pressione o nome dele para voltar à árvore.
3. Use Page Up e Page Down ou os gatilhos do controle para alternar entre as áreas. Ao voltar ao inspetor, continue no mesmo ajuste. As setas e o direcional percorrem os comandos. Na prévia em escala 1:1, eles deslocam a imagem.
4. Em **Movimento**, inicie a reprodução para ver a prévia. Use Parar, Enter ou o botão de confirmação para interrompê-la. Mudar para a árvore ou o inspetor também encerra a reprodução.

Trocar de área preserva o projeto e o histórico. Aumente a janela para ver a prévia e os controles lado a lado.

## Preview a move before committing it

1. Open **Create** on the Desktop game page. Choose **Compact** and switch to **Advanced**.
2. In the tree, drag the actions block onto the cover. The canvas shows it immediately before the cover. Release to keep the new order. Use **Undo** once to restore the previous order.
3. Select the cover in the design panel and drag its ↔ handle. The line follows the edge and the label shows the requested width. The parent and the block's limits still apply. Relative widths snap near 25%, 33%, 50%, 67%, 75% and 100%. Native sidebars use half-rem steps.
4. To cancel, press Escape or Back before releasing. You can also release outside the allowed area. With the keyboard or controller, use the arrows or directional pad and confirm the order, width or destination in the inspector. A disabled action explains the constraint. To repeat a native block's look, use a decorative layer. The original action remains unique.

## Ver o destino antes de soltar

1. Em **Criar**, abra a página do jogo do Desktop. Escolha **Compacto** e entre no modo **Avançado**.
2. Na árvore, arraste o bloco de ações sobre a capa. A prévia mostra as ações antes dela. Solte para confirmar. Use **Desfazer** uma vez para recuperar a ordem anterior.
3. Selecione a capa e arraste a alça ↔ no painel de desenho. A linha acompanha a borda. O indicador mostra a largura pedida. Os limites do bloco e o espaço disponível continuam valendo. O ajuste encaixa perto de 25%, 33%, 50%, 67%, 75% e 100%. As barras laterais nativas avançam de 0,5 em 0,5 rem.
4. Para cancelar, pressione Esc ou Voltar antes de soltar. Você também pode soltar fora da área permitida. Pelo teclado ou controle, use as setas ou o direcional e confirme a ordem, a largura ou o destino no inspetor. Uma ação desativada explica o limite. Para repetir um detalhe visual, use uma camada decorativa. A ação nativa continua única.

## Coordinate two animations

1. Open Compact on the desktop game page. In **Advanced → Motion**, select the cover and **Page**. Choose Subtle. Pick a duration, delay and curve. Open **Timeline** beside the playback controls.
2. Add a keyframe. The editor splits the longest gap in half. The first percentage moves the point in time and the second sets how far the effect has progressed. For a brief hold, give two adjacent points the same progress. Tap the diamond to freeze the preview there. Use × to remove the point.
3. Read each track against the same event limit. A blank rail means the component has no active effect. The vertical marker shows preview time. Choose a track by ID or select a block in the canvas.
4. Mark the cover and title with + beside their tracks. Select the source track and choose **Sync tracks**. Only the marked targets are written. Undo reverts the entire group. Reset on a child reveals its parent’s timing again.
5. **Copy track** keeps the timing in this editor session. Open another screen, choose a recipient and event, then **Paste track**. The destination retains its conditions. Incompatible effects and curves keep the destination value. Shorter event budgets scale the timing. An invalid combination stays disabled.

A sequence staggers the actual recipients after the base delay shown on the track. Reduced motion, a hidden window or a suspended preview cancels pending playback. For accessible interaction the hit target stays at its final position.

## Coordenar duas animações

1. Em Compacto, abra a página de jogo do Desktop. Em **Avançado → Movimento**, selecione a capa e a entrada da página. Escolha Discreto. Ajuste a duração, o atraso e a curva. Abra **Linha do tempo** ao lado dos controles de reprodução.
2. Adicione um quadro-chave. Ele divide o maior intervalo livre ao meio. A primeira porcentagem posiciona o quadro no tempo e a segunda define o progresso do efeito. Para criar uma pausa, use o mesmo progresso em dois pontos seguidos. O losango congela a prévia naquele instante. O × remove o ponto.
3. As faixas usam a mesma escala de tempo. A barra vazia indica um componente sem efeito ativo. O traço vertical marca o instante da prévia. Selecione uma faixa pelo identificador ou clique no componente na tela.
4. Marque a capa e o título com o + de cada faixa. Selecione a faixa de origem e use **Sincronizar faixas**. Apenas as faixas marcadas mudam. Desfazer reverte o grupo todo. Redefinir em um filho restaura o que ele herda do grupo.
5. **Copiar faixa** guarda os ajustes na sessão do editor. Abra outra tela, selecione o componente e o evento e use **Colar faixa**. As condições ficam no destino. Se o efeito ou a curva forem incompatíveis, a faixa mantém o valor que já usava. Os tempos se adaptam a eventos mais curtos. Combinações inválidas ficam desativadas.

Uma sequência acrescenta o intervalo entre componentes depois do atraso inicial mostrado na faixa. Movimento reduzido, suspensão da prévia ou janela oculta cancelam a reprodução pendente. A área de clique fica na posição final.

## Explain an animation

Choose **Advanced → Motion → Conditions**. The label gives the winning target ID, then its first blocking condition or a match. An arrow from a parent to a child indicates that the local rule takes precedence. A child that fails its condition stays still. Its parent does not take over. Reset the event to inherit again.

Try this with the cover selected. Require Media in **All**, choose Installed and Extensions in **At least one**, and exclude Loading in **None of**. The highlighted buttons are the conditions you selected. ✓ and × report the current sample data. Switch to the missing-media sample and check that the status identifies the missing media. Restore the normal sample. Conflicting choices are disabled. If the host cannot report a new fact, the control is omitted. A pre-existing condition stays removable and shows ? when unknown. This explains the rule itself. Device and accessibility settings can still suppress motion.

## Entender por que uma animação não tocou

Em **Avançado → Movimento → Condições**, o primeiro nome indica a regra que tem prioridade. Ao lado aparece a primeira condição que impediu o efeito ou a confirmação de que a regra vale para a amostra. Uma seta do grupo para o componente indica que a regra local prevalece. Se ela falhar, o componente fica parado. Redefina o evento para voltar a herdar do grupo.

Selecione a capa. Marque Mídia em **Todas**, escolha Instalados e Extensões em **Pelo menos uma** e marque Carregando em **Nenhuma**. Os botões em destaque são suas escolhas. ✓ e × mostram os dados da amostra atual. Troque para a amostra sem mídia e confira o motivo da pausa. Volte à amostra normal. Opções contraditórias ficam indisponíveis. Um sinal novo que a tela não fornece fica oculto. Se já vier marcado no tema, aparece com ? e pode ser removido. As preferências de acessibilidade e economia do aparelho continuam valendo.

## Fix a review finding / Corrigir um alerta da revisão

Review ZIP runs the public package checks before creating a file. For example, try a label containing the fictional account number `76561190000000000`. The Studio selects its screen and block and opens an empty replacement field. Enter “Solstice” and save. A shared label changes in all its instances. Undo restores the original draft, which still needs correction. Cancel leaves it intact. Run Review ZIP again, check the preview and sources, then Test locally before preparing an offline packet. The license must describe the rights you can actually grant. If a pack depends on another work, keep its license and credits, or remove the work.

Em Revisar ZIP, o Studio seleciona a tela e o bloco com o problema. O campo de substituição começa vazio para evitar repetir um dado privado. Digite um texto público e salve. Se a legenda pertence a uma definição, confira todas as instâncias. Desfazer recupera o rascunho anterior. Cancelar preserva a edição. Revise novamente o ZIP, confira a prévia e as origens, e use Testar localmente antes de preparar o arquivo de revisão. Indique a licença real dos recursos. Mantenha os créditos e as condições de uso de terceiros ou remova o material.

The strict archive reader, command line and Studio reject recognizable local account paths, credential assignments and account numbers in the inspected public fields. This check covers text metadata, captions, component credits, asset credits, options and review notes. It cannot prove that every identifier is harmless or read text in an image. Inspect every file and screenshot yourself. A draft is private working material. Share only the reviewed export.

O leitor de pacotes, a linha de comando e o Studio detectam padrões comuns de caminhos locais, credenciais e identificadores nos campos públicos verificados. A verificação cobre metadados de texto, legendas, créditos de componentes e recursos, opções e notas da revisão. Ainda é preciso conferir nomes, imagens, arquivos e direitos de uso manualmente. Guarde o rascunho local e compartilhe apenas a exportação revisada.

## Offline review / Revisão local

Use [the local review form](COMMUNITY.md) to check an installable ZIP, return a finding to its author and rehearse removal. Use a new disposable profile for each independent review.

Use a [ficha de revisão local](COMMUNITY.md) para conferir o ZIP instalável, devolver uma pendência ao autor e ensaiar a retirada. Cada revisor deve começar com um perfil descartável novo.
