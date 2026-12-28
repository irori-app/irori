/** Stable fragment identifiers are also used by the offline help screen.
 * Keep the two translations and their search terms next to the same commands.
 */
export type GuideLang = 'en' | 'pt-BR'
export type Guide = {
  id: string
  title: string
  scope: 'all' | 'desktop' | 'big'
  version: 'v1' | 'v2' | 'api1' | 'all'
  kind: 'pack' | 'extension' | 'all'
  keywords: string
  steps: string[]
  commands?: string
  check: string
  fix: string
  minutes?: number
  image?: string
  alt?: string
  experimental?: boolean
}

export function guides(lang: GuideLang): Guide[] {
  const t = (en: string, pt: string) => lang === 'en' ? en : pt
  return [
    {
      id: 'install', title: t('Use a theme', 'Personalizar o Irori'),
      scope: 'all', version: 'v2', kind: 'pack', minutes: 2,
      image: 'settings-appearance', alt: t('Appearance settings in Irori on desktop', 'Configurações de aparência no Irori para desktop'),
      keywords: 'install theme appearance icon pack icons sound slots preview trial keep discard instalar tema aparência pacote ícones som prévia manter descartar',
      steps: [
        t('Have a .irori-pack.zip or a folder containing manifest.json ready. Open Settings, then Appearance. Note the current primary and icon packs.', 'Use um .irori-pack.zip ou uma pasta com manifest.json. Abra Configurações e depois Aparência. Anote o pacote principal e o de ícones atuais.'),
        t('Use Import .zip or Import folder. Select the whole package. Check its name and origin. Installation puts it in the installed list.', 'Use Importar .zip ou Importar pasta. Escolha o pacote inteiro. Confira o nome e a origem. O pacote aparece entre os instalados.'),
        t('Choose your current icons explicitly, then choose the new primary pack. You can also select a sound pack independently. For a catalogue trial, compare the result before choosing Keep or Discard.', 'Escolha explicitamente os ícones atuais antes de trocar o pacote principal. Você também pode escolher os sons separadamente. Ao experimentar um item do catálogo, compare o resultado antes de manter ou descartar.'),
      ],
      check: t('The colours change and the existing icons survive a restart.', 'As cores mudam e os mesmos ícones continuam após reiniciar.'),
      fix: t('Select the previous primary pack. To remove the new one, deselect it in every slot, then uninstall it from the installed list.', 'Selecione o pacote principal anterior. Para remover o novo, retire-o dos espaços em uso e desinstale-o na lista de instalados.'),
    },
    {
      id: 'aurora', title: t('Make a theme', 'Criar meu primeiro tema'),
      scope: 'all', version: 'v2', kind: 'pack', minutes: 5,
      image: 'bigpicture/handheld-compact', alt: t('Game covers and selection in the compact handheld layout', 'Capas de jogos e seleção no layout compacto para portátil'),
      keywords: 'theme pack new build check manifest.json seed accent background foreground surface tema paleta fundo superfície texto destaque aurora pack-dev',
      steps: [
        t('Start with an empty folder named aurora. In the lab below, choose four colours and check the contrast warning.', 'Comece com uma pasta vazia chamada aurora. No laboratório abaixo, escolha quatro cores e confira o aviso de contraste.'),
        t('Download manifest.json into that folder. In Appearance, import the folder and choose Aurora as your primary pack. To work in a terminal instead, run the commands below from the parent folder.', 'Baixe manifest.json nessa pasta. Em Aparência, importe a pasta e escolha Aurora como pacote principal. Para trabalhar pelo terminal, rode os comandos abaixo na pasta que contém aurora.'),
        t('Try the ZIP in a clean profile. In Big Screen check the shape of the covers and the focus ring. Keep your private pictures and credentials outside the package.', 'Teste o ZIP em um perfil limpo. No Big Screen confira o formato das capas e o foco. Mantenha imagens privadas e credenciais fora do pacote.'),
      ],
      commands: 'irori pack check aurora --hub\nirori pack build aurora --output aurora.irori-pack.zip\nirori pack check aurora.irori-pack.zip',
      check: t('The ZIP passes the final check and the accent matches the downloaded file.', 'O ZIP passa na última verificação e o destaque corresponde ao arquivo baixado.'),
      fix: t('If a colour differs, check the selected Desktop or Big Screen pack and any local colour overrides. Switch back to your original pack to undo.', 'Se uma cor mudar, confira o pacote de Desktop ou Big Screen e os ajustes de cor locais. Selecione o pacote original para desfazer.'),
    },
    {
      id: 'badge', title: t('Build a badge', 'Desenvolver uma extensão'),
      scope: 'desktop', version: 'api1', kind: 'extension', minutes: 5,
      image: 'library', alt: t('The desktop game library where card badges appear', 'Biblioteca no desktop onde aparecem os selos dos cartões'),
      keywords: 'extension irori ext new check build test --ext-dev badge ui-slot ui.slot irori.d.ts game_card_badge selo cartão desenvolver extensão teste',
      steps: [
        t('Use a terminal with irori and its matching irori-ext-host installed together. Run the first two commands in an empty workspace.', 'Use o terminal com irori e a versão correspondente de irori-ext-host instalados juntos. Rode os dois primeiros comandos em uma pasta de trabalho vazia.'),
        t('Open index.js and change the badge label to Ready. The ui.slot callback returns a small description of a badge, which Irori draws on the game card.', 'Abra index.js e mude o texto de label para Pronto. A função de ui.slot devolve a descrição de um selo que o Irori desenha no cartão do jogo.'),
        t('Run the remaining commands. Use ext test on builds that list it in irori --help. The offline sample needs only game_card_badge. Do not add access to your library or accounts.', 'Execute os comandos restantes. Use ext test em versões que o listam em irori --help. O exemplo offline precisa apenas de game_card_badge. Não adicione acesso à biblioteca ou às contas.'),
      ],
      commands: 'irori ext new community.lantern --kind ui-slot\nirori ext check community.lantern --hub\nirori ext test community.lantern --event ui.slot --json\nirori ext build community.lantern\nirori ext check community.lantern.irori-ext.zip --hub',
      check: t('The result contains a badge with the new label. The simulated run installs nothing.', 'O resultado mostra um selo com o novo texto. O teste simulado não instala nada.'),
      fix: t('If the command is missing, skip the test line and use irori --ext-dev community.lantern in a test profile. Read the permission prompt. Close that session to stop the example.', 'Se o comando não existir, pule a linha de teste e rode irori --ext-dev community.lantern em um perfil de teste. Leia as permissões. Encerre a sessão para parar o exemplo.'),
    },
    {
      id: 'recovery', title: t('Start safely after a broken change', 'Recuperar o Irori em modo seguro'),
      scope: 'all', version: 'all', kind: 'all', keywords: 'safe mode --safe-mode crash blank black screen recover modo seguro travamento tela preta recuperar',
      steps: [
        t('Quit Irori completely, including its tray icon. Start it once from a terminal using the command below.', 'Feche o Irori por completo, inclusive na bandeja. Inicie pelo terminal com o comando abaixo.'),
        t('Open Add-ons. Disable the last extension you enabled or restore the previous pack selection. Restart normally.', 'Abra Complementos. Desative a última extensão habilitada ou restaure a seleção de pacotes anterior. Reinicie normalmente.'),
      ],
      commands: 'irori --safe-mode',
      check: t('The library opens using the original controls.', 'A biblioteca abre com os controles originais.'),
      fix: t('If the issue persists, keep the originals and report the failing step with the app version. Remove account names and private paths from logs.', 'Se persistir, preserve os originais e informe a etapa com falha e a versão do aplicativo. Remova contas e caminhos privados dos registros.'),
    },
    {
      id: 'legacy', title: t('Migrate a legacy pack', 'Migrar um pacote antigo'),
      scope: 'all', version: 'v1', kind: 'pack', keywords: 'legacy v1 migrate targets .irori-theme.json converter antigo migração manifest_version',
      steps: [
        t('Keep an untouched copy. Validate the old folder before editing. Create a separate v2 folder with a stable ID and transfer the seed colours first.', 'Guarde uma cópia sem alterações. Valide a pasta antiga. Crie uma pasta v2 separada com ID estável e transfira primeiro as cores de seed.'),
        t('Check each resource folder before selecting it. A legacy .irori-theme.json is a single Big Screen theme. Use the legacy importer on builds that support it.', 'Confira cada pasta de recursos antes da seleção. Um .irori-theme.json é um tema avulso de Big Screen. Use o importador de temas antigos em versões compatíveis.'),
      ],
      commands: 'irori pack new aurora --id community.aurora --name Aurora',
      check: t('The original still opens. The copy can be validated separately.', 'O original ainda abre. A cópia pode ser validada separadamente.'),
      fix: t('If a block is unknown, keep it in the original and migrate one resource at a time.', 'Se um bloco for desconhecido, preserve-o no original e migre um recurso por vez.'),
    },
    {
      id: 'build', title: t('Local validation passes but the ZIP fails', 'O tema passa na validação mas não gera ZIP'),
      scope: 'all', version: 'v2', kind: 'pack', keywords: 'build local. draft hub --hub id version hub_semver hub_id_format invalid_manifest reverse-DNS rascunho versão',
      steps: [t('Local drafts may omit a version or use local. IDs. For sharing, set id to community.aurora and version to 0.1.0 in manifest.json. Give your own project a unique ID.', 'Rascunhos locais podem omitir a versão ou usar IDs local. Para compartilhar, preencha id com community.aurora e version com 0.1.0 em manifest.json. Escolha um ID exclusivo para o seu projeto.')],
      commands: 'irori pack check aurora --hub',
      check: t('The strict check succeeds.', 'A verificação estrita passa.'),
      fix: t('Correct the first reported field, then rebuild. Keep the previous archive until the new one passes.', 'Corrija o primeiro campo indicado e gere o ZIP de novo. Guarde o arquivo anterior até validar o novo.'),
    },
    {
      id: 'trust', title: t('The catalogue cannot be verified', 'O catálogo não abre'),
      scope: 'all', version: 'all', kind: 'all', keywords: 'offline empty catalog catalogue signature expired trust root missing invalid unverified rede vazio assinatura expirada confiança irori_addons_root_json',
      steps: [t('An empty verified list means there are no matching entries. For connection errors, check the network and system time. For a trust error, check the release source and date.', 'Uma lista verificada vazia indica que não há resultados. Para erros de conexão, confira rede e relógio. Se a confiança falhar, confira a origem da versão instalada e a data.')],
      check: t('The verification warning clears on a trusted release.', 'O aviso desaparece em uma versão com verificação válida.'),
      fix: t('Never paste an unknown key or bypass verification. Keep using your existing permitted local packs. Report the error code to the maintainer.', 'Não cole uma chave desconhecida nem ignore a verificação. Continue usando pacotes locais permitidos e envie o código do erro ao mantenedor.'),
    },
    {
      id: 'permissions', title: t('An update asks for a new domain', 'Uma atualização pede outro domínio'),
      scope: 'all', version: 'api1', kind: 'extension', keywords: 'permissions hosts invalid_host domains consent grant secrets update storage permissões acesso domínio atualização consentimento',
      steps: [t('Compare the new permissions with the feature you expect. A cover search may need a specific HTTPS origin. A static badge should not need access to your account. Decline if the reason is unclear.', 'Compare as novas permissões com o recurso esperado. Uma busca de capas pode precisar de uma origem HTTPS específica. Um selo estático dispensa acesso à sua conta. Recuse se a finalidade não estiver clara.')],
      check: t('No new permission is granted without approval.', 'A recusa não concede novas permissões.'),
      fix: t('If the old version is also blocked, leave the extension disabled. Use native features until a trusted update is available.', 'Se a versão antiga também estiver bloqueada, deixe a extensão desativada. Use os recursos nativos até haver atualização confiável.'),
    },
  ]
}

export function support(lang: GuideLang): Guide[] {
  const t = (en:string,pt:string) => lang === 'en' ? en : pt
  return [
    {
      id: 'covers', title: t('Cover shape and controller focus', 'Formato da capa e foco do controle'),
      scope: 'big', kind:'pack', version:'v2',
      keywords: 'card cover cartão capa controller focus shape controle bigpicture.covers.shape bigpicture.focus.style ring glow both',
      steps: [
        t('Set bigpicture.covers.shape to portrait, square or landscape. The lab uses portrait by default. The Auto option in Irori follows the artwork of each system.', 'Defina bigpicture.covers.shape como portrait, square ou landscape. O laboratório começa em portrait. A opção automática do Irori acompanha a arte de cada sistema.'),
        t('Use ring, glow or both for bigpicture.focus.style. The default ring keeps the selection visible over busy artwork.', 'Use ring, glow ou both em bigpicture.focus.style. O contorno padrão destaca a seleção sobre capas detalhadas.'),
      ],
      check:t('Move one game to the right on a shelf. The focus indicator follows it.', 'Avance um jogo na prateleira. O indicador de foco acompanha a seleção.'),
      fix:t('A local cover preference takes priority. Clear it before comparing with the pack.', 'Uma preferência local de capa tem prioridade. Remova esse ajuste antes de comparar com o pacote.'),
    },
    {
      id: 'cards', title: t('Desktop card density', 'Densidade dos cartões no desktop'),
      scope: 'desktop', kind:'pack', version:'v2',
      keywords: 'desktop.card.density desktop.layout.card_density cover card capa cartão grade tamanho densidade',
      steps:[t('The resolver reads desktop.card.density before the older desktop.layout.card_density. A successful format check does not prove that a given grid uses the value.', 'A resolução lê desktop.card.density antes de desktop.layout.card_density. A validação do arquivo não comprova que toda grade aplique o valor.')],
      check:t('Compare the number of visible cards at the same window size and zoom.', 'Compare quantos cartões aparecem com o mesmo tamanho de janela e zoom.'),
      fix:t('Use the library size control when the grid does not respond. The web lab only simulates Big Screen cover shape.', 'Se a grade não mudar, use o ajuste de tamanho na biblioteca. O laboratório simula apenas o formato das capas do Big Screen.'),
    },
    {
      id:'colors', title:t('Colour and contrast', 'Cores e contraste'),
      scope:'all', kind:'pack', version:'v2', keywords:'seed.background seed.surface seed.foreground seed.accent highlight wcag contrast cor fundo superfície destaque cor não mudou',
      steps:[t('Use six-digit hex colours. Start with #121016 for the background, #1c1824 for surfaces, #f3effa for text and #ff6b2c for the accent. Without a separate highlight the accent is used.', 'Use códigos hexadecimais de seis dígitos. Comece com #121016 no fundo, #1c1824 na superfície, #f3effa no texto e #ff6b2c no destaque. Sem um highlight separado, vale a cor de destaque.')],
      check:t('Check text against both backgrounds at 4.5 to 1 or higher. Aim for at least 3 to 1 for the selection indicator.', 'Confira texto sobre os dois fundos com razão de pelo menos 4,5 para 1. Para o indicador de seleção, procure pelo menos 3 para 1.'),
      fix:t('Check the active palette, artwork accent and contrast correction. Increase the brightness difference before changing hue.', 'Confira a paleta ativa, o destaque pela arte e a correção de contraste. Aumente a diferença de brilho antes de trocar a tonalidade.'),
    },
  ]
}

export function normalise(text: string) {
  return text.normalize('NFD').replace(/[\u0300-\u036f]/g,'').toLowerCase().replace(/[^a-z0-9.]+/g,' ').trim()
}

export function searchIndex(g: Guide) {
  return normalise([g.title,g.keywords,g.commands,...g.steps,g.check,g.fix].join(' '))
}

export function matches(item: Pick<Guide,'scope'|'kind'|'version'>, index: string, query: string, filters: Record<'kind'|'scope'|'version',string>) {
  return (['kind','scope','version'] as const).every(key => filters[key] === 'all' || item[key] === 'all' || item[key] === filters[key])
    && normalise(query).split(' ').every(word => index.includes(word))
}

export const colors = ['background','surface','foreground','accent'] as const
export const shapes = ['portrait','square','landscape'] as const
export const focusStyles = ['ring','glow','both'] as const
export type Colors = Record<typeof colors[number],string>
export type Lab = Colors & {shape:string; focus:string}
export const defaults: Lab = {background:'#121016',surface:'#1c1824',foreground:'#f3effa',accent:'#ff6b2c',shape:'portrait',focus:'ring'}
export const aurora: Lab = {background:'#0d1926',surface:'#192d40',foreground:'#eef8ff',accent:'#7aebc3',shape:'square',focus:'both'}
export function manifest(data:Lab) {
  if (!colors.every(c => /^#[a-f0-9]{6}$/i.test(data[c])) || !shapes.some(s=>s===data.shape) || !focusStyles.some(s=>s===data.focus)) throw Error('Invalid palette or cover')
  const {shape, focus, ...seed} = data
  return {
    manifest_version:2, id:'community.aurora', name:'Aurora', version:'0.1.0', targets:['desktop','bigpicture'],
    seed:{mode:'dark', background:seed.background,surface:seed.surface,foreground:seed.foreground,accent:seed.accent},
    bigpicture:{covers:{shape},focus:{style:focus}},
  }
}
export function contrast(a:string,b:string) {
  function luminance(color:string) {
    const channel = (i:number) => {
      const v = parseInt(color.slice(i,i+2),16)/255
      return v <= .04045 ? v/12.92 : ((v+.055)/1.055)**2.4
    }
    return .2126*channel(1)+.7152*channel(3)+.0722*channel(5)
  }
  const x=luminance(a), y=luminance(b)
  return (Math.max(x,y)+.05)/(Math.min(x,y)+.05)
}
