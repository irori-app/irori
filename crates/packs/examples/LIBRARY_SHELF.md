# Desktop library layouts · R43

## Português

Abra **Theme Studio → Widgets → Biblioteca**. Escolha **Ícones** para páginas uniformes ou **Painel** para misturar jogos e widgets. A aba Grade continua editando os widgets individuais. Aplique a mudança no projeto, experimente o tema e abra a Biblioteca em grade. Para ajustar apenas o perfil, use o botão Widgets da própria Biblioteca.

**Editar** permite selecionar um jogo e fixar, mover, mudar de tamanho ou associar um GIF ou WebP. Para mover sem arrastar, selecione Mover e escolha um destino. Use as setas para navegar e Page Up e Page Down para trocar de página. Espaço ou Enter pega e solta a seleção durante a edição. Escape cancela o movimento. Salve para manter as alterações. Cancelar descarta a edição pessoal.

Em uma célula livre, reserve um espaço, escolha uma imagem ou digite um nome e crie uma pasta. Mova jogos sobre uma pasta para agrupá-los. Abra a pasta para editar seu conteúdo. Use Renomear para trocar o nome sem perder o conteúdo. Redefinir uma pasta devolve os itens à raiz. Em um jogo, Usar tema restaura a arte sem remover o tamanho ou a posição. Uma imagem decorativa sem ação é ignorada pelas setas durante o uso. Para transformá-la em atalho, selecione Vincular jogo e depois o jogo de destino.

Para ver animações, habilite **Arte animada** nas configurações e desative a redução de movimento. A preferência geral tem prioridade. Teste a animação fora do modo Editar com a janela ativa. O modo econômico limita o painel a uma reprodução por vez. Mídia local aceita PNG, JPEG, GIF e WebP até 8 MiB, 4.194.304 pixels por quadro e 120 quadros, com no máximo 6.291.456 pixels acumulados na animação. Artes além dos limites do reprodutor podem ficar estáticas.

As posições pessoais, caminhos e mídias importadas para a grade pertencem ao perfil local. O tema compartilha a receita de composição. A busca abre temporariamente os resultados tradicionais. Use Clássico para voltar à grade original. Os modos de lista e foco continuam independentes.

## English

Open **Theme Studio → Widgets → Library**. Choose **Icons** for even pages or **Panel** to mix games with widgets. The Grid tab still edits individual widgets. Apply the draft, try the theme and switch to the desktop library grid. For personal changes only, open Widgets in the library toolbar.

Choose Edit and select a game to pin, move, resize or assign local art. Drag onto another tile to exchange positions, or choose Move and pick a destination. Navigate with arrows, Page Up and Page Down. Space or Enter picks up and drops a selection while editing. Escape cancels a pending move. Save commits the personal layout. Cancel discards the draft.

Select a free cell to reserve it, choose art or enter a new folder name. Move a game onto the folder to group it. Open a folder to edit its contents. Rename keeps folder contents together. Resetting a folder returns its contents to the root. Use theme restores the original game image while preserving placement and size. Choose Link game on a decorative image and select a game to create a shortcut. Decorations without actions are skipped by directional navigation outside Edit.

Enable **Animated artwork** in Settings and disable reduced motion to see animation. Test outside Edit in an active window. The global preference takes priority. Eco limits the panel to one animation. Local media accepts PNG, JPEG, GIF and WebP up to 8 MiB, 4,194,304 pixels per frame, 120 frames and 6,291,456 total animated pixels. Artwork exceeding playback limits can remain static.

Personal placements and imports stay on the device. Search temporarily uses the standard results. Classic restores the regular grid. List and Focus retain their behavior.

## Pack authors

Add the following object as `scenes["desktop.library"].widgets` in a compatible R43 theme. Preserve existing widget properties when merging. Earlier readers that reject unknown keys need a separate copy without `desk.shelf`. Never include private media keys in public examples.

```json
{
  "version": 1,
  "rows": 3,
  "desk": {
    "shelf": {
      "recipe": "panel",
      "effect": "lift",
      "gap": 2,
      "radius": 3,
      "titles": true,
      "highlights": true,
      "tint": false,
      "playback": "focus",
      "economy": true
    }
  },
  "tiles": [
    {
      "id": "time",
      "parts": [{"source": "clock"}],
      "layout": {"cell": 0},
      "span": 2
    }
  ]
}
```

The first grid has six columns and three rows at normal width. Images, games and folders have separate local placements for each recipe. Narrow layouts remap them without rewriting the saved coordinates. Only the panel includes desktop widgets. Sidebar, game and explicitly mounted tiles stay with their hosts. See the [scene reference](SCENES.md) for supported values.
