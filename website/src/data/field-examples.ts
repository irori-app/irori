import { screenExample } from './screen-examples'

// These values and component images describe the same native GPUI test scene.
// Only a field in this list can produce a download. No visitor JSON is read.
const shared = {
  prioritize_system_scheme: true,
  coloring_mode: 'tinted_chrome',
  accent_from_game_art: true,
  accent_saturation_cap: 0,
  contrast_boost: 1,
}
const edits = new Map<string, unknown>([
  ['bigpicture.osk_key', '#FAB676'], ['bigpicture.glass_opacity', 1],
  ['seed.background', '#233c50'], ['seed.foreground', '#c2e6bf'],
  ['seed.surface', '#244035'], ['seed.accent', '#83ebc5'],
  ['seed.highlight', '#8eb1ff'], ['seed.mode', 'light'],
  ['desktop.buttons.primary_background', '#7aebc3'],
  ['desktop.buttons.primary_foreground', '#502055'],
  ['desktop.buttons.secondary_background', '#763030'],
  ['desktop.buttons.secondary_foreground', '#ffbd83'],
  ['desktop.surfaces.panel', '#384577'], ['desktop.surfaces.popover', '#77503f'],
  ['desktop.surfaces.muted', '#294438'], ['desktop.surfaces.border', '#ffbf88'],
  ['desktop.sidebar.background', '#573648'], ['desktop.sidebar.foreground', '#ffbb94'],
  ['desktop.sidebar.border', '#73deb7'], ['desktop.card.border', '#ff9955'],
  ['desktop.colors', {'primary.background':'#b79eff', ring:'#b79eff'}],
  ['desktop.geometry.radius', 0], ['desktop.geometry.radius_lg', 28],
  ['desktop.geometry.border_width', 4], ['desktop.geometry.typography_scale', 1.21],
  ['desktop.layout.typography_scale', 0.82], ['desktop.layout.corner_radius_scale', 2.2],
])
for (const [name,value] of Object.entries(shared)) {
  edits.set('controls.' + name, value)
  edits.set('desktop.controls.' + name, value)
}

export function fieldExample(key: string) {
  if (!edits.has(key)) return screenExample(key)
  const value = edits.get(key)
  const slug = key.replaceAll(/[._]/g,'-')
  const keyboard = key === 'bigpicture.osk_key' || key === 'bigpicture.glass_opacity'
  const game = key.endsWith('.accent_from_game_art')
  const pack: Record<string, unknown> = {
    manifest_version: 2, name: 'Solstice', id: 'community.solstice-' + slug,
    version: '1.0.0', targets: [keyboard ? 'bigpicture' : 'desktop'], license: 'MIT', author: 'Irori contributors',
    seed: keyboard
      ? { background: '#181219', surface: '#422748', foreground: '#FFF6FF', accent: '#FA9B58' }
      : { mode: 'dark', background: '#121016', surface: '#1c1824',
      foreground: '#f3effa', accent: '#ff8d55', highlight: '#ffac6e' },
  }
  const steps = key.split('.')
  const field = steps.pop()!
  let node = pack
  for (const step of steps) {
    node[step] ??= {}
    node = node[step] as Record<string, unknown>
  }
  node[field] = value
  return {
    value, game, keyboard, screen: false, pack,
    before: keyboard ? 'keyboard' : game ? 'art-no' : 'base',
    after: game ? 'art-yes' : slug.replace(/^desktop-controls-/, 'controls-'),
  }
}
