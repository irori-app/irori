# Guia de Temas e Pacotes de Layout

Leia este guia em [inglês](THEMES.md).

Os pacotes de tema e layout do Irori personalizam tanto a janela Desktop quanto o modo Big Screen a partir de um único arquivo declarativo `.irori-pack.zip`. Pacotes instalados contêm zero código executável e nunca executam JavaScript em tempo de execução.

## 1. Como usar temas no Irori

### Aplicar uma paleta interna ou um tema instalado

1. Abra Configurações, selecione Aparência e depois Tema.
2. Escolha uma paleta nativa ou um pacote instalado para visualizar o resultado na sua biblioteca.
3. Escolha quais partes vêm de cada pacote (cores do Desktop, layout do Desktop, tema do Big Screen, ícones, símbolos de controle, sons ou fontes). Você pode combinar slots de pacotes diferentes ao mesmo tempo.

### Instalar um pacote de tema a partir de um arquivo ZIP

1. Baixe ou gere um arquivo `.irori-pack.zip` sem extrair o conteúdo.
2. Abra Configurações, depois Aparência, depois Tema, e selecione Importar arquivo em Pacotes instalados.
3. Revise a prévia e o resumo de contraste, depois confirme.
4. Use Testar para experimentar o pacote sem sobrescrever sua configuração salva. O Irori permite alternar entre o teste e o visual anterior sem gravações em disco, e depois manter ou descartar o teste.

### Seis temas de referência incluídos

O Irori inclui seis temas de referência cobrindo Desktop e Big Screen:

| Tema | Foco | Origem |
| --- | --- | --- |
| Irori Console | Blocos de destaque móveis e redimensionáveis com página de jogo combinando | Galeria do Theme Studio (página 2) e [stage/console.json](../crates/packs/examples/stage/console.json) |
| Irori Cinema | Banner principal largo ao lado de uma coluna de jogos recentes | Galeria do Theme Studio (página 2) e [stage/cinema.json](../crates/packs/examples/stage/cinema.json) |
| Irori Minimal | Grade compacta de ícones em tema claro com barra lateral recolhível (`Ctrl+B`) | Galeria do Theme Studio (página 2) e [stage/minimal.json](../crates/packs/examples/stage/minimal.json) |
| Irori Arcade | Carrossel de capas guiado pela seleção com fundo dinâmico | Galeria do Theme Studio (página 3) e [stage/arcade.json](../crates/packs/examples/stage/arcade.json) |
| Irori Dashboard | Estatísticas de tempo de jogo, gráfico de 28 dias e espaço opcional para a extensão Pulso | Galeria do Theme Studio (página 3) e [stage/dashboard.json](../crates/packs/examples/stage/dashboard.json) |
| Aurora Unified | Tema unificado Desktop e Big Screen em TypeScript (`pack.ts`) v2 cobrindo as cinco superfícies | [aurora-unified/pack.ts](../crates/packs/examples/aurora-unified/pack.ts) |

Veja [crates/packs/examples/stage/README.md](../crates/packs/examples/stage/README.md) para prévias visuais dos cinco temas de palco do Desktop e [crates/packs/examples/aurora-unified/README.md](../crates/packs/examples/aurora-unified/README.md) para o exemplo unificado em código.

## 2. Personalização visual no Theme Studio

Abra o Theme Studio em Configurações, depois Aparência e Personalizar (quando compilado com a feature padrão `feature-studio`).

No Theme Studio você pode:

- Definir cores base (fundo, superfície, texto, destaque e destaque secundário) com verificação de contraste WCAG 2.1 em tempo real.
- Alternar entre prévias de Desktop e Big Screen, testar larguras responsivas e organizar widgets da biblioteca e regiões da página de jogo.
- Salvar rascunhos locais `.irori-draft`, testar mudanças direto na biblioteca real ou exportar um `.irori-pack.zip` validado pronto para compartilhar.
- Abrir um pacote que já contenha cenas `composition.version: 2` escritas em código. O Theme Studio exibe um aviso de preservação e mantém todas as cenas v2 intactas ao ajustar cores, tipografia ou metadados e salvar ou exportar o pacote.

Para tutoriais visuais passo a passo, consulte [crates/packs/examples/studio-guide/README.md](../crates/packs/examples/studio-guide/README.md).

### Barra da biblioteca no desktop

No Estúdio de Temas, abra **Barra da biblioteca**. Arraste uma coleção ou um botão sobre outro controle para mudar a ordem ou solte-o em uma das três linhas. Também dá para selecionar o item e usar as setas. Ajuste a largura e a altura separadamente em passos de 0,25 rem. **Automática** restaura o tamanho natural do item selecionado. A busca se expande ao digitar.

Clique em **Aplicar** para salvar neste dispositivo ou em **Cancelar** para descartar as edições. Para voltar à barra original, clique em **Restaurar tudo** e depois em **Aplicar**. Os controles de conta, emulação e início aparecem na biblioteca quando disponíveis. A disposição é mantida ao trocar de tema e fica fora dos pacotes exportados.

### Soft Console

Em **Widgets → Biblioteca**, escolha **Soft Console** e depois **Meus jogos**. Abra **Avançado** para ajustar efeitos e reprodução. A seta ao lado dos modelos restaura o painel anterior. Na grade do Desktop, **Filtros** mostra as coleções e a busca, **Editar** permite mover e redimensionar cartões e `Ctrl+B` recupera a barra lateral.

Para editar com IA, escolha um modelo e clique em **Copiar modelo para IA**. Só o modelo de fábrica vai para a área de transferência. Cole na sua IA e acrescente, por exemplo, “Quero cinco colunas, um banner de três células e a barra lateral visível”. Copie o JSON da resposta sem as cercas de código, clique em **Colar**, confira a prévia e aplique. O [painel editável](../crates/ui-dialogs/src/pane_designer/templates/soft-console.json) corresponde a `scenes["desktop.library"].widgets` no [pacote instalável](../crates/packs/examples/soft-console/manifest.json).

O Irori fornece as artes, a música e os amigos. A grade se adapta a janelas estreitas. Os controles de música dependem de um player compatível e os avatares dependem dos dados de amigos de uma conta conectada. Um painel pessoal da Biblioteca tem prioridade sobre o pacote.

## 3. Como criar temas com JSON, JSONC ou TypeScript

O Irori aceita quatro arquivos de entrada em uma pasta local de projeto, nesta ordem de prioridade:

1. `pack.ts` (TypeScript com tipos offline em `irori-pack.d.ts`, sem precisar de Node.js)
2. `pack.mjs` (JavaScript ES module puro)
3. `manifest.jsonc` (JSON com comentários `//`, vírgulas finais e divisão em módulos com `$include`)
4. `manifest.json` (JSON declarativo em arquivo único)

Ao executar `irori pack build`, o Irori compila `pack.ts`, `pack.mjs` ou `manifest.jsonc` offline em um único `manifest.json` canônico e remove todos os arquivos fonte de autoria (`.ts`, `.js`, `.jsonc`, `tsconfig.json`, `irori-pack.d.ts`) do `.irori-pack.zip` final.

### Criar um projeto inicial

Criar um pacote JSON padrão:

```sh
irori pack new meu-tema --id community.meu-tema --name "Meu Tema" --author "Seu Nome"
```

Criar um pacote em TypeScript (`pack.ts`) com autocomplete offline (`irori-pack.d.ts` e `tsconfig.json`):

```sh
irori pack new meu-tema-ts --code --id community.meu-tema-ts --name "Meu Tema TS" --author "Seu Nome"
```

Use `--draft` (sem `--id`) se quiser apenas um rascunho local para prévia antes de publicar.

### Recarregamento ao vivo com `--pack-dev`

Inicie o Irori apontando para a pasta do projeto:

```sh
irori --pack-dev ./meu-tema-ts
```

O Irori monitora a pasta recursivamente usando notificações de arquivos do sistema operacional (sem polling e com 0% de CPU em repouso). Salvar alterações em `pack.ts`, módulos `.ts` importados, `manifest.jsonc`, cenas `.jsonc` incluídas ou `manifest.json` recompila e atualiza a interface automaticamente. Se houver erro de sintaxe, esquema ou contraste, o Irori mantém o último estado válido ativo e exibe o diagnóstico sem travar.

### Validar e empacotar para distribuição

```sh
irori pack check ./meu-tema-ts --hub
irori pack build ./meu-tema-ts --output ./meu-tema-ts.irori-pack.zip
irori pack check ./meu-tema-ts.irori-pack.zip
```

Para manifestos JSON em arquivo único com contraste insuficiente, `irori pack check ./meu-tema --fix` aplica sugestões automáticas de contraste WCAG em `manifest.json`. Use `--json` para gerar relatórios estruturados.

## 4. Layouts livres com `composition.version: 2`

Composições v2 funcionam de forma unificada no Desktop e no Big Screen em cinco superfícies:

| Superfície | Alvo | Tela |
| --- | --- | --- |
| `desktop.library` | Desktop | Biblioteca principal de jogos |
| `desktop.game` | Desktop | Página de detalhes do jogo |
| `screen.home` | Big Screen | Tela inicial de 10 pés |
| `screen.library` | Big Screen | Grade completa da biblioteca |
| `screen.launch` | Big Screen | Sobreposição de lançamento e sessão |

### Componentes disponíveis

Uma composição v2 é uma árvore limitada (até 256 nós, profundidade 12 e 8 camadas de pilha) mapeada diretamente para GPUI e Taffy:

- Contêineres: `row`, `column`, `grid` (com trilhas `fr`, `rem`, `percent`, `auto` e `min_max`), `stack` (camadas Z-order com `anchor`, `inset`, `z_index`, `vignette`, `blur_rem`, `backdrop_blur_rem` e `pointer_events: "passthrough"`) e `drawer`.
- Coleções virtualizadas: `virtual_grid`, `virtual_list`, `virtual_rail` e `virtual_orbit` (curvas `arc`, `wheel`, `coverflow` ou `ribbon` sem limite de biblioteca e com `follow_selection`).
- Widgets nativos: `artwork`, `logo`, `title`, `metadata`, `actions`, `progress`, `button`, `spacer`, `clock`, `search_trigger`, `all_games_trigger` e `extension_slot`.

### Estado local interativo (`scene.state`) e expressões tipadas

Declare até 16 chaves booleanas ou enum em `composition.state` e ligue botões a ações nativas (`toggle_state`, `set_state`, `toggle_all_games`, `open_search`, `open_appearance`). Controle a visibilidade com expressões pré-compiladas em `when` (por exemplo `"state.show_meta && game.has_logo"`, `"options.density == 'compact'"` ou `"state.browse_mode == 'orbit'"`) e adapte o estilo com regras `variants` baseadas em `focused`, `hovered`, `selected`, `running`, `installed`, `from_rem`, `below_rem`, `aspect_min` e `input_mode` (`"pointer"` ou `"gamepad"`).

### Navegação 2D por controle e gaveta da biblioteca

Temas em carrossel, órbita ou hero em tela cheia não precisam manter uma grade grande fixa na tela. Declare um `drawer` e um botão `all_games_trigger` (`toggle_all_games`) para abrir a biblioteca virtualizada sob demanda. Defina `focus_neighbors` (`up`, `down`, `left`, `right`) com IDs de nós irmãos para controlar explicitamente a navegação por D-pad e teclado.

### Espaços para extensões (`extension_slot`)

Use `extension_slot` (`provider`, `slot` e `fallback_text` opcional) para reservar espaço a uma extensão `irori-ext-host` sem misturar código executável no tema. Quando a extensão não estiver instalada ou ativa, o espaço recolhe de forma limpa ou mostra `fallback_text`.

## 5. Segurança, recuperação e solução de problemas

- Zero JavaScript em tempo de execução: `pack.ts` e `pack.mjs` rodam apenas durante `pack check`, `pack build` ou `--pack-dev` dentro de um compilador QuickJS efêmero isolado no `irori-ext-host` (`pack.compile`), sem rede, sem acesso a disco, sem globais do host, com limite de 32 MiB de memória e prazo de 500 ms.
- Rotas de escape protegidas: Busca (`Ctrl+K`), Configurações, reversão de tema e recuperação por botão Guide ou Esc no Big Screen permanecem sempre acessíveis, independentemente do que um tema oculte.
- Modo de segurança: Inicie o Irori com `irori --safe-mode` para ignorar todos os pacotes e extensões personalizados e voltar imediatamente ao visual padrão.
- `irori-ext-host` não encontrado ao compilar TypeScript: Garanta que o binário `irori-ext-host` esteja compilado ao lado do `irori` ou defina `IRORI_EXT_HOST_BIN=/caminho/para/irori-ext-host`.
- Erros de contraste: Execute `irori pack check <pasta> --hub` para ver as razões de contraste WCAG 2.1 medidas versus exigidas e as cores hexadecimais sugeridas.

Para o modelo completo de segurança de pacotes, limites de arquivos ZIP e contrato do host de extensões, consulte [docs/EXTENSIONS.md](EXTENSIONS.md) e [SECURITY.md](../SECURITY.md).
