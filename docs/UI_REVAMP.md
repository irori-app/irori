# Irori | Guia de reformulação de telas

Use este guia para planejar, implementar e revisar mudanças de interface no launcher. A referência visual e de interação são as versões de **Stores, Updates, Press e Releases** da revisão `05dab5e6`. Confira o código atual antes de reutilizar qualquer API.

**Critério de sucesso.** Quem já usa a tela deve conseguir concluir as mesmas tarefas, encontrar as ações importantes e reconhecer o que está selecionado. Compare a quantidade de informação útil visível, os cliques e a rolagem necessários antes e depois.

## Primeira aplicação · Ofertas

O [PR #972](https://github.com/irori-app/irori/pull/972) separa a reformulação das quatro referências da migração geral do UI Kit. A proposta para Deals usa a grade de cards de Deals, a arte contextual de Stores, o retorno ao ponto anterior de Press e os filtros de Releases.

| Fluxo | Código da revisão | Proposta para testar |
|---|---|---|
| Comparar | Grade de até três colunas ao lado do painel ou quatro sem ele | Quatro cards por fileira a partir de 960 px úteis na prévia. Mostrar desconto, loja, avaliação e preços. Reduzir colunas quando o conteúdo não couber. |
| Consultar outra loja | Seleção inicial do primeiro produto e painel a partir de 1040 px | Um clique abre a comparação sobre a grade em qualquer largura. Escape devolve foco ao card. |
| Acompanhar | Wishlist e alerta no painel | Coração no card para alternar a wishlist com um clique. Alerta junto à comparação. Manter o preço-alvo e a opção de mínimo histórico na integração. |
| Filtrar | Busca, ordenação, filtros e chips ativos | Manter a busca nas quatro abas. Exibir filtros de preço e ordenação nas promoções e na wishlist. Remover cada condição sem reabrir o menu. |

**Limites da prévia.** Preços, histórico, lojas e disponibilidade são ilustrativos. Os botões externos e a sincronização simulam respostas. Validar no aplicativo a busca remota, regiões e moedas reais, paginação, cupons, jogos já adquiridos, DLCs, ProtonDB, seleção de várias lojas, fontes da wishlist, alertas persistentes e falhas parciais. Testar o retorno à mesma posição após abrir uma oferta. Conferir a largura útil com a barra lateral do aplicativo aberta e em diferentes escalas.

### Auditoria inicial de componentes

Ocorrências literais de construtores em arquivos Rust, incluindo auxiliares e testes. Uma ocorrência pode renderizar várias linhas.

| Área | Button | Input | Switch | Popover |
|---|---:|---:|---:|---:|
| accounts | 6 | 2 | 7 | 1 |
| news | 7 | 0 | 1 | 0 |
| deals | 1 | 0 | 2 | 2 |
| mod_store | 10 | 1 | 3 | 0 |
| recomps | 7 | 0 | 0 | 3 |

- **Manter** CapsuleTabs, Pill, SectionCard, HeroStatusCard, EmptyState, ModalShell, SettingRow, PageHeader, controles de formulário, diálogos e infraestrutura de foco, movimento e dicas do UI Kit. Logos e mídia continuam na camada de interface com acesso ao domínio.
- **Ajustar** CapsuleBtn para cobrir tamanhos mínimos e indicador de menu de [News](../crates/feature-discover/src/news/widgets.rs). Comparar o botão compacto transparente com o circular secundário antes de unificá-los. Manter rótulos acessíveis e estados desabilitado e ocupado.
- **Unificar** a estrutura visual dos seletores de News e [Deals](../crates/feature-discover/src/deals/controls.rs). Manter seleção e regras de preço na tela. Revisar o contraste de tonal_link_button em [sections.rs](../crates/feature-discover/src/deals/sections.rs) antes de substituir sua variante tonal.
- **Criar** um exemplo de carregamento com dimensões reservadas a partir de [Mods](../crates/feature-mods/src/mod_store/catalog.rs). Distinguir primeira carga de atualização com cache.

### Galeria interna proposta

Separar a galeria da distribuição. Organizar por ações, seleção, navegação, superfícies, diálogos, mídia e estados. Para cada família, apresentar repouso, hover, pressionado, selecionado, foco, indisponível, carregando e erro quando aplicáveis. Permitir alternar tema, escala e rótulo longo. Verificar que a versão distribuída não inclui a rota nem os dados de demonstração.

### Sequência de revisão

Auditar fluxo e textos → comparar protótipo e tela atual → aprovar a composição → implementar com componentes compartilhados → testar estados e traduções → compilar e revisar localmente → abrir PR.

## 1. Instrução pronta para abrir uma tarefa

Copie o bloco e substitua os campos entre colchetes.

> Reformule [tela] do Irori. A tarefa principal é [objetivo do usuário]. Preserve [funções, atalhos, dados e restrições]. Leia AGENTS.md, as diretrizes de UI do projeto e docs/UI_REVAMP.md. Inspecione a implementação, os estados e os componentes compartilhados antes de desenhar.
>
> Escolha a referência mais próxima entre Stores, Updates, Press e Releases. Mostre como ficam a janela estreita, a janela larga, o fluxo principal e pelo menos um menu aberto. Compare a densidade e a quantidade de cliques com a tela atual. Apresente o mockup para revisão conforme o escopo combinado.
>
> Na implementação, revise também controles secundários, textos, menus, balões, diálogos, estados vazios, erros, teclado, controle e desempenho. Teste com dados locais e nos dois temas. Entregue o resumo das mudanças, os testes executados, as limitações e as instruções para testar a compilação. Mantenha mudanças globais da UI separadas da reformulação específica.

## 2. Antes do primeiro desenho

Leia [AGENTS.md](../AGENTS.md), as [diretrizes de interface](../.agents/skills/irori-gpui-ui/SKILL.md), o [mapa de funcionalidades](FEATURE_MAP.md) e a [arquitetura](ARCHITECTURE.md). As regras vigentes do projeto prevalecem sobre exemplos deste guia. Registre uma exceção quando o fluxo exigir outra solução.

1. **Percorra o fluxo inteiro.** Abra a tela, troque a seleção, pesquise, filtre, abra um item, execute uma ação secundária e volte. Inclua menus de contexto, diálogos encadeados, atalhos e mensagens de retorno.
2. **Localize a origem dos dados.** Identifique o que chega do serviço, o que já existe em cache, o que varia por plataforma e quais ações dependem de conta, instalação ou conexão.
3. **Registre uma linha de base.** Na mesma janela e escala, conte itens visíveis, cliques e mudanças de contexto. Para cargas lentas, meça a primeira informação útil e a conclusão da carga separadamente.
4. **Classifique as ações.** Destaque a tarefa mais frequente. Mantenha alternativas comuns próximas. Reserve o menu de mais opções para ações raras. Preserve a descoberta de recursos importantes, como Aurelia.
5. **Faça o mockup interativo.** Use HTML temporário em `/tmp/irori-mockup-<tela>.html` ou no diretório temporário do sistema. Use dados plausíveis e inclua títulos extremos, ausência de imagem, erro e filtro sem resultado. Revise a composição antes de compilar o Rust. Não versione o mockup nem capturas PNG.

### Ficha de comparação

Preencha uma linha por tarefa importante. Use os mesmos dados, tema, escala e tamanho de janela nas duas versões.

| Tarefa | Antes | Proposta | Como verificar |
|---|---|---|---|
| Localizar um item | Itens visíveis e tempo | Medição equivalente | Usar a mesma lista e busca |
| Executar a ação mais usada | Cliques e rolagem | Medição equivalente | Partir da mesma seleção |
| Abrir e voltar | Estado preservado | Estado preservado | Comparar busca, filtros, foco e posição |
| Recuperar-se de falha | Opções disponíveis | Próximo passo visível | Simular falta de rede ou de dados |

Se a proposta exibir menos itens ou exigir mais etapas, explique o benefício e tente uma versão mais compacta antes de fechar o desenho.

## 3. Escolha a composição pela tarefa

| Referência | Quando usar | O que preservar |
|---|---|---|
| **Stores** | Escolher uma origem e administrar detalhes | Lista lateral, identidade da origem, estado da conexão e ações próximas aos dados |
| **Updates** | Percorrer muitos itens e consultar um por vez | Lista com seleção persistente, agrupamento, filtros e painel de leitura |
| **Press** | Descobrir conteúdo e ler com atenção | Destaques relevantes, fontes, busca, leitura focada e retorno ao ponto anterior |
| **Releases** | Comparar itens por data, plataforma ou categoria | Semana, dias, contadores, filtros combináveis e grade adaptável |

### Como aplicar a outras telas

- **Deals.** Priorize preço, desconto, loja e condição da oferta. Confira quantas ofertas podem ser comparadas sem rolar. Um destaque só merece espaço quando ajuda a decidir.
- **Mods.** Preserve jogo selecionado, busca, versão, estado, compatibilidade, ordem e ações em lote quando disponíveis. Para ordenar ou comparar dezenas de registros, prefira linhas compactas. Mantenha filtros e seleção ao voltar dos detalhes.
- **PC Recomp.** Mostre requisitos, estado dos arquivos e próximo passo juntos. Deixe configuração, diagnóstico e detalhes técnicos acessíveis. Use uma lista compacta se o objetivo for comparar projetos.

## 4. Padrão visual e escolha de componentes

Comece pelo [catálogo do UI Kit](../crates/ui-kit/src/components/mod.rs) e pelos [componentes de domínio](../crates/ui/src/components/). Consulte os exemplos de News para composições específicas. Antes de copiar um helper local para outra tela, verifique se é possível ampliar um componente compartilhado mantendo a compatibilidade.

| Elemento | Decisão visual e de interação | Referência |
|---|---|---|
| Ação primária | Cápsula com cor de destaque e verbo direto. No máximo uma por região. | [CapsuleBtn::primary](../crates/ui-kit/src/components/action_button.rs) |
| Ação secundária | Cápsula com borda fina, preenchimento discreto e a mesma altura das vizinhas. | `CapsuleBtn::outline` |
| Ação discreta ou destrutiva | Use `ghost` para apoio e `danger` para risco real. Explique consequências e ofereça cancelamento. | [Diálogos](../crates/ui-kit/src/components/dialog_helpers.rs) |
| Ícone isolado | Alvo circular, nome acessível e dica curta. Mantenha o alvo clicável maior que o desenho. | `CapsuleBtn::icon_only` e [tooltip](../crates/ui-kit/src/tooltip.rs) |
| Seletor e menu | Ícone, rótulo, contador separado e seta. No menu aberto, use marca de seleção, contraste e espaço para nomes longos. | [Seletor de jogos](../crates/feature-discover/src/news/my_games_toolbar.rs) |
| Abas e segmentos | Agrupe opções mutuamente exclusivas. Distribua segmentos equivalentes com `flex_1().w_0()`. | [CapsuleTabs](../crates/ui-kit/src/components/capsule_tabs.rs) e [formulários](../crates/ui-kit/src/components/form_controls.rs) |
| Busca | Campo em cápsula, ícone e limpeza acessível. Diga o que a busca encontra. | `Input::appearance(false)` em superfície arredondada com `hairline()` |
| Contagem e estado | Badge compacto, texto legível e cor semântica. Oculte badges de contagem zero. Preserve zeros informativos, como 0 instalados. | [Pill](../crates/ui-kit/src/components/pill.rs) e [widgets de News](../crates/feature-discover/src/news/widgets.rs) |
| Cartão e painel | Uma superfície por grupo lógico. Use espaçamento e divisórias sutis para organizar o interior. | [Section card](../crates/ui-kit/src/components/section_card.rs) |
| Modal e popover | Raio do tema, margem segura, título específico, fechamento previsível e rodapé acessível. | [Modal shell](../crates/ui-kit/src/components/modal_shell.rs) |
| Estado vazio ou erro | Explique a situação em uma linha e mostre uma ação útil quando possível. | [Empty](../crates/ui-kit/src/components/empty.rs) e [Status card](../crates/ui-kit/src/components/status_card.rs) |

### Acabamento de cada controle

- Use `cx.theme()`, `UiColors::of(cx)`, os [tokens do tema](../assets/themes/irori.json) e as superfícies compartilhadas. O destaque padrão é laranja nos temas Irori Night e Irori Day. Respeite a cor escolhida pelo usuário.
- Para controles, chips e abas, prefira `rounded_full()` e bordas finas. Aplique os raios do tema a painéis, menus e diálogos. Evite transformar cada linha de uma lista em uma cápsula.
- Trabalhe em `rem`. Reserve pixels para linhas de 1 px, o raio de cápsula permitido e dimensões intrínsecas de arte. Use a mesma escala vertical para busca, filtros, ações e ícones da mesma barra.
- Em texto flexível, combine `min_w_0()` e `truncate()` quando for seguro abreviar. Em ícones e badges, use `flex_shrink_0()`. Ofereça acesso ao texto completo. Nunca esconda preço, consequência ou requisito essencial.
- Verifique contraste de pelo menos **4,5:1 para texto** e **3:1 para ícones**. Use `legible` nas combinações variáveis. Indique seleção também por marca, borda ou peso da fonte.
- Revise repouso, ponteiro sobre o controle, foco, pressionado, selecionado, desabilitado, carregando e erro. Evite mudanças de largura ao exibir progresso. Respeite `reduce_motion` e evite animações ociosas.

### Menus, balões e confirmações

Abra cada controle perto das quatro bordas da janela. O menu deve ficar ancorado ao acionador, caber na área útil e permitir rolagem se for longo. Confira fechamento por Escape, clique externo quando apropriado e retorno do foco. A dica complementa o rótulo e não deve cobrir o alvo seguinte. Use texto persistente para riscos ou impedimentos essenciais.

Ao confirmar uma ação destrutiva, nomeie o alvo, explique o que será mantido ou perdido e use um verbo específico. Teste primeiro o cancelamento. Uma ação assíncrona deve impedir envios duplicados e voltar a permitir nova tentativa após falha.

## 5. Comportamentos que as quatro telas ensinam

### Stores

- A origem selecionada determina a atividade, as contas e as ações. Valide Steam, GOG, Epic, Xbox, importadores e launchers. Confira recursos disponíveis por sistema operacional.
- Se houver histórico válido, use a sessão daquela origem. Sem histórico, use identidade visual da loja ou uma superfície neutra e omita dados de sessão inexistentes. Evite arte aleatória e histórico de outra loja.
- Mantenha uma altura previsível para o banner. Reserve largura para a data e o texto de última sessão. Experimente um título curtíssimo como **XIII**, outro longo e uma loja sem arte. Em pouco espaço, mova o bloco inteiro para outra linha.
- Confira conta conectada, desconectada, expirada, múltiplas contas, biblioteca vazia e jogos sem instalação. Mantenha o acesso a Aurelia e a explicação de riscos visíveis no fluxo correspondente.

Veja [atividade por origem](../crates/feature-manage/src/accounts/preview.rs) e [testes de Stores](../crates/feature-manage/src/pass2_ui_tests.rs).

### Updates

- Diferencie o universo de jogos, como instalados ou todos, do tipo de publicação e do estado de leitura. Mostre os filtros ativos e uma forma de limpar a seleção.
- Agrupe posts anteriores sem esconder a contagem. Use uma ação clara para expandir e recolher. Teste 1 e vários posts, inclusive com um item anterior selecionado.
- Em janela estreita, permita alternar entre lista e leitura e voltar ao mesmo ponto. Em janela larga, mantenha a seleção visível ao lado do artigo.

Veja [lista e agrupamento](../crates/feature-discover/src/news/my_games_list.rs) e [painel de leitura](../crates/feature-discover/src/news/reader_my_games.rs).

### Press e leitura compartilhada

- Use sinais reais da biblioteca e das preferências locais. Evite destaques repetidos e preserve a ordenação cronológica quando escolhida. Confira uma biblioteca nova, sem histórico.
- Destaque fonte, título e ação de leitura. Gestão de fontes deve ser encontrável, com peso visual secundário. Diferencie voltar à lista, navegar entre artigos e abrir a fonte externa.
- Em duas colunas, mantenha o índice visível durante a rolagem. Atualize a seção ativa ao subir, descer e chegar ao fim. O clique precisa levar ao título correto, mesmo depois de imagens alterarem a altura do texto.
- Para índices longos, revele o item ativo dentro do próprio índice. Em tela estreita, deixe-o no fluxo da página. No modo foco, preserve o espaço da leitura. Teste artigos sem títulos, com um título e com 16 seções.

Veja [relevância](../crates/feature-discover/src/news/relevance.rs), [leitor](../crates/feature-discover/src/news/reader.rs) e [índice lateral](../crates/feature-discover/src/news/reader/sticky.rs).

### Releases

- Mantenha período, semana completa, dia ativo, gênero, plataforma e busca compreensíveis. Diferencie o dia atual do dia selecionado. Teste um dia vazio e a volta da busca ao calendário.
- O destaque deve respeitar o recorte atual. Quando faltar conteúdo adequado, devolva o espaço à grade. Diferencie demo, jogo na biblioteca e acesso à loja.
- Reserve as dimensões da arte antes da resposta. Priorize o destaque e a primeira fileira. Carregue as próximas capas conforme se aproximarem da área visível. Confira falhas, cache quente e uma lista com 100 jogos.

Veja [modelo do calendário](../crates/feature-discover/src/news/releases/model.rs) e [cartões](../crates/feature-discover/src/news/releases/cards.rs).

## 6. Imagens, vídeo e desempenho

**Imagens.** Abra a arte preservando a proporção, com fundo escurecido e controles discretos. Confira zoom, deslocamento, ajuste à janela, navegação quando houver várias imagens, abertura do original e Escape. Ao fechar, devolva a leitura ao mesmo ponto. Reutilize o [visualizador](../crates/ui-dialogs/src/rich_text/news_view/lightbox.rs).

**Vídeo.** Reserve espaço para a barra de progresso e os controles antes de calcular o tamanho do vídeo. Ao expandir, limite o player pela largura e pela altura úteis. Teste reproduzir, pausar, avançar, voltar, arrastar a linha do tempo, ajustar volume e sair. Exiba qualidade e velocidade conforme o suporte da mídia. Ofereça acesso ao original em caso de falha. Verifique que fechar interrompe o áudio. Consulte o [player](../crates/ui-dialogs/src/rich_text/news_video.rs) e os [controles](../crates/ui-dialogs/src/rich_text/news_video/controls.rs).

**Carregamento.** Preserve conteúdo útil durante atualizações. Mostre o cache disponível ou a primeira resposta válida sem esperar a fonte mais lenta. Evite baixar novamente o mesmo arquivo para o banner e a miniatura. Ignore respostas antigas após troca de seleção. Respeite os limites das fontes. Mantenha rede, disco e subprocessos fora da thread de interface.

| Medição | Início | Fim |
|---|---|---|
| Primeira informação útil | Abrir a aba | Primeiro conteúdo utilizável |
| Miniaturas | Mostrar a grade | Primeira fileira visível com arte ou fallback |
| Player | Acionar reprodução | Primeiro quadro e controles utilizáveis |
| Atualização completa | Solicitar atualização | Fim das fontes ou indicação de falhas parciais |

Compare cache frio e quente com a mesma massa de dados. Registre máquina, perfil de compilação, número de execuções e mediana. Separe resolução do link, rede e decodificação. Um teste local de FFmpeg mede apenas parte do tempo percebido no YouTube.

## 7. Texto e localização

Prefira verbos de ação e rótulos de uma a três palavras. Mantenha nomes de lojas e ferramentas. Use uma frase curta para explicar algo incomum. Remova repetições entre título, subtítulo, botão e dica.

| Situação | Exemplo em português | O que conferir |
|---|---|---|
| Escolher origem da lista | Instalados / Todos os jogos | Quantidade em badge separado |
| Abrir uma publicação externa | Ver original | Ícone de link externo e destino na dica |
| Retornar à listagem | Voltar aos artigos | Preservar seleção e rolagem |
| Expandir histórico | Post anterior / Posts anteriores | Contagem e ação de recolher |
| Busca sem resultados | Nenhum jogo corresponde aos filtros. | Oferecer Limpar filtros |
| Atualização parcial | Algumas fontes não responderam. | Preservar o conteúdo e oferecer Tentar novamente |

- Use chaves literais diretamente em `t(...)` e `t_args(...)`. Traduza frases completas e preserve os mesmos parâmetros em todos os idiomas. Trate o plural conforme as convenções do projeto.
- Atualize os **19 catálogos** da área afetada e remova chaves sem uso. Verifique a troca de idioma sem reiniciar, inclusive em campos persistentes e menus.
- Reserve de 30% a 40% de espaço para traduções. Confira português, inglês, um idioma com palavras longas e um com caracteres CJK. Teste datas, preços, contagens e nomes de conta longos.

## 8. Matriz de validação

Use a área visível de `visible_size` e `visible_bounds`. Considere as bordas da janela, a barra superior e o rodapé. Redimensione também com um menu ou player aberto.

| Cenário | Resoluções de referência | Critério de aceitação |
|---|---|---|
| Mínima e estreita | 800×540, 960×600 | Ação principal, voltar e fechar alcançáveis. Rolagem até o último item. |
| Deck e portátil | 1280×800, escala de 100% a 200% | Controles principais de pelo menos 2 rem e texto principal de pelo menos 0,8125 rem. Foco visível. |
| Desktop | 1280×720, 1440×900, 1920×1080 | Densidade útil, hierarquia e alinhamento entre regiões. |
| Alta resolução | 2560×1440, 3840×2160 | Arte nítida, leitura confortável e alvos proporcionais. |
| Ultrawide | 2560×1080, 3440×1440, 5120×1440 | Grades usam a largura adicional. Texto e formulários ficam em torno de 48 a 52 rem. |

Teste tema escuro e claro. Confira também uma cor de destaque personalizada. Em mouse, teclado e controle, verifique foco inicial, ordem de navegação, ativação, Escape e retorno ao acionador. Use IDs estáveis, `keyboard_focusable(cx)` nos controles personalizados e as [zonas de foco](../crates/ui-kit/src/focus_zones.rs). Propague a navegação ao atingir as bordas de uma grade. Preserve os atalhos existentes.

## 9. Implementação, testes e entrega

Mantenha as primitivas visuais sem dependências de negócio em `crates/ui-kit`. Componentes que precisam dos modelos e serviços de UI pertencem a `crates/ui`. Regras de loja, ordenação e seleção continuam na funcionalidade correspondente. Evite dependência direta de uma loja quando existir uma interface em `store_ports`.

Para uma correção, reproduza a falha em um teste offline antes de corrigir. Use dados temporários, sem contas reais, rede ou chaveiro do sistema. Teste o efeito do clique e os limites visuais. Exemplos em [testes de interação](../crates/feature-discover/src/news/tests/interaction.rs).

### Comandos de referência

Execute na raiz do repositório. Ajuste o pacote quando a mudança estiver em outra área. Os comandos abaixo pressupõem as ferramentas correspondentes instaladas.

```bash
cargo fmt --all -- --check
python3 .github/scripts/check_agent_docs.py
python3 .github/scripts/check_architecture.py
python3 .github/scripts/pr_rules.py --check-i18n
cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings
xvfb-run -a cargo nextest run --locked --workspace --no-fail-fast --cargo-profile ci
cargo build --locked --profile quick -p irori -p irori-sign-in
```

Fora do Linux sem interface gráfica, remova o prefixo `xvfb-run -a`. Para capturas, use o script indicado em AGENTS.md com a rota real da tela. Anexe as evidências ao PR, sem adicioná-las ao Git. Registre separadamente o que passou, o que falhou e o que ficou sem validação.

### Checklist para copiar no PR

- [ ] A tarefa principal e as ações secundárias continuam acessíveis. Comparei itens visíveis, cliques e rolagem.
- [ ] Reutilizei os componentes compartilhados e justifiquei as exceções.
- [ ] Abri todos os seletores, menus, balões, submenus e confirmações. Testei cancelar e voltar.
- [ ] Validei foco, seleção, desabilitado, carregamento, vazio, sem resultados, falha parcial e recuperação.
- [ ] Testei dados extremos, nomes longos, ausência de histórico e mídia indisponível.
- [ ] Verifiquei janela estreita, desktop, ultrawide, temas, escala, teclado e controle.
- [ ] Revisei textos, plural, tradução, tokens, contraste e acessibilidade.
- [ ] Medi antes e depois quando alterei desempenho. Separei resultados locais de dependências externas.
- [ ] Incluí testes de regressão e listei os comandos realmente executados.
- [ ] Anexei evidências visuais e documentei limitações sem expor dados pessoais.

Use no corpo do PR os títulos `## Plain-language summary` e `## Technical details`, nessa ordem. Explique a mudança para quem usa o launcher, depois descreva implementação, testes, evidências e riscos. Valide título, branch e corpo conforme [as regras de PR](../.github/scripts/pr_rules.py). Para uma mudança de tela, mantenha uma eventual migração global do UI Kit em uma entrega separada.
