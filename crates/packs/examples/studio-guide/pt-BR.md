# Crie um tema para o Irori Desktop

[English](README.md) · [Guia do editor](../THEME_STUDIO.md) · [Referência de cenas](../SCENES.md) · [Esquema JSON](../../src/pack-v2.schema.json)

Escolha uma das quatro telas e experimente mudar um detalhe. As fotos são capturas reais no Linux com jogos fictícios. Use uma compilação desta branch com extensões habilitadas. A 1.7.1 publicada é anterior às receitas novas. Tudo aqui se aplica ao **Desktop**.

## Comece sem código

Guarde o visual atual em um perfil de aparência. Abra **Configurações → Aparência → Pacotes → Theme Studio** ou execute `irori --theme-studio`. Entre em **Projeto** para abrir um rascunho. Use **Salvar rascunho** com outro nome antes de alterar um exemplo.

Em **Experimentar agora**, compare a edição com o visual atual. Ative **Layout** na tela desejada. **Movimento** é uma escolha separada. Dê um nome à cópia, escolha **Instalar e misturar**, confira os recursos e clique em **Aplicar**. Escape volta à edição durante a comparação.

### Argila · uma página de jogo clara

![Página em tons de argila com capa vertical, paisagem ao fundo e informações do jogo à direita](../../../../docs/screenshots/theme-studio/argila.webp)

[Baixe o rascunho Argila](../desktop-studio/Irori-Argila.irori-draft) pelo botão de download do arquivo no GitHub. Em **Criar**, escolha a página do jogo no Desktop e selecione a capa. Se outra camada estiver na frente, use **Componentes**. Mude a largura da capa e o alinhamento. Compare um título longo e um curto nas prévias estreita e ampla. A ação principal precisa continuar acessível. No manifesto gerado, procure `desktop.game_page` e a cena `desktop.game`.

### Prisma · carrossel em perspectiva

![Biblioteca escura com jogos em leque, um destaque lateral e cartões panorâmicos na grade](../../../../docs/screenshots/theme-studio/prisma.webp)

[Abra o código da cena](../prisma-library.json). Em `cards.layouts`, há regras para favoritos, categoria Arcade, Linux e uma grade geral por largura. Troque o valor de `orbit.initial` da última regra por outra chave existente em `states`. Mantenha as referências aos componentes. No aplicativo, alterne entre Tudo e Favoritos. A prévia do Studio usa uma coleção fictícia e os filtros do seu perfil podem produzir outro resultado.

### Ícones · progresso e atalhos

![Indicadores de conquistas e tempo, uma faixa de jogos e grandes ícones quadrados](../../../../docs/screenshots/theme-studio/icones.webp)

Em **Widgets → Imagens**, escolha os ícones para os cartões e mantenha banners no carrossel. No [manifesto completo](../community.irori-icones/manifest.json), procure `widgets.desk.images`. Altere `source` e as exceções em `slots`. Experimente um jogo sem ícone e habilite a capa como alternativa. O histórico e as conquistas vêm do perfil da pessoa. Esse exemplo muda as imagens da grade clássica. A receita **Ícones** da aba **Biblioteca** muda a organização da grade.

### Painel · jogos, pastas e GIFs

![Grade com uma paisagem panorâmica, um ícone de planeta, pasta Favoritos, espaço reservado e estrela em destaque](../../../../docs/screenshots/theme-studio/panel.webp)

1. Em **Widgets → Biblioteca**, compare **Ícones** e **Painel**. Escolha Painel, ajuste espaçamento, cantos e efeito de seleção. Aplique a receita ao projeto e experimente o tema.
2. Abra a Biblioteca em grade, limpe a busca e escolha **Editar**. Selecione um jogo e clique nas dimensões até chegar a 2×2. Arraste ou pressione Espaço, mova com as setas e pressione Espaço de novo. Escape cancela o movimento.
3. Em um **+** livre na última página, reserve espaço, crie uma pasta ou insira uma imagem. Arraste jogos para a pasta. **GIF · WebP** troca a arte de um jogo. Em uma decoração, **Vincular jogo** cria um atalho.
4. Salve e saia da edição. Ative **Arte animada** nas configurações e selecione o jogo. A redução de movimento tem prioridade. O modo econômico permite uma animação por vez. Escolha a opção clássica para restaurar a grade original.

![Aba Biblioteca no Studio com prévia, opções de grade, cantos e efeitos de seleção](../../../../docs/screenshots/theme-studio/editor.webp)

O [manifesto do Painel](../library-panel.json) compartilha a receita. Jogos, pastas, posições e GIFs da foto pertencem ao perfil de demonstração. Cada pessoa pode montar a própria composição. Consulte os [limites de mídia e atalhos](../LIBRARY_SHELF.md).

## Trabalhe pelo código

Na raiz do repositório, com Python 3, Bash e o executável desta branch no PATH, gere as quatro pastas em um diretório novo. O exemplo abaixo usa um perfil temporário. Se compilou com Cargo, substitua `irori` pelo caminho do binário.

```sh
work=$(mktemp -d)
export IRORI_HOME="$work/profile"
python3 crates/packs/examples/studio_gallery.py "$work/themes"
theme="$work/themes/community.irori-panel"
irori pack check "$theme" --hub --strict
irori --pack-dev "$theme"
```

Em `$theme/manifest.json`, altere `gap` para 1 e `effect` para `"glow"`. Salve e confira a grade. Um perfil limpo começa vazio. Adicione jogos próprios para testar a seleção. A prévia local acompanha mudanças na pasta. Feche o aplicativo antes de testar a importação do ZIP.

```sh
irori pack build "$theme" --output "$work/painel.irori-pack.zip"
irori pack check "$work/painel.irori-pack.zip" --hub --strict
```

Em **Configurações → Aparência**, importe o arquivo. Confira o nome, o identificador e a versão. Escolha **Adicionar ao Irori**, selecione o tema para o Desktop e habilite o layout da Biblioteca. Se estiver criando uma variante, troque o ID, o nome e os créditos antes de distribuir. Use um ID novo para evitar colisões com a instalação original.

## Entregue um tema reutilizável

- Para outros criadores, salve o projeto `.irori-draft` ou compartilhe o código e os arquivos referenciados. Para jogadores, envie o `.irori-pack.zip` validado, uma captura e instruções de ativação.
- Em **Projeto → Revisar ZIP**, confira origem, licença e atribuição de cada recurso. Substitua a captura do exemplo pela sua. O ZIP deve ficar fora da pasta de origem. Exclua dados pessoais, caminhos locais e credenciais.
- Teste em outro perfil, com uma biblioteca vazia, títulos longos, imagens ausentes, movimento reduzido e extensões desabilitadas. Informe a revisão do Irori usada e como restaurar o visual anterior.
- Uma extensão opcional pode fornecer dados ao painel. Distribua-a separadamente e descreva suas permissões. O [exemplo Pulso](../../../../examples/extensions/pulso/) ilustra uma coleção. O tema continua declarativo.
- Antes de compartilhar, siga a [lista da comunidade](../COMMUNITY.md). A validação local não publica o pacote. Ao relatar um problema, inclua o menor projeto reproduzível, tela, resolução, escala e resultado esperado.

[Exemplos de código e diagnóstico](code.md) · [Contribuir com o Irori](../../../../CONTRIBUTING.md) · [Extensões e pacotes](../../../../docs/EXTENSIONS.md)
