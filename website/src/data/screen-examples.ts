// Reproduce the native Home frames with the same layout, palette and focus.
// Reuse a capture only where both settings produced identical pixels.
const seed = {
  mode: 'dark', background: '#181219', surface: '#422748',
  foreground: '#FFF6FF', accent: '#FA9B58',
}
const dock = {
  layout_preset: 'dock', carousel_density: 'compact',
  covers: { shape: 'square', corners: 'sharp', size: 'medium' },
  focus: { style: 'both', scale: 1.35, border_width_px: 4 },
}
const shelves = {
  layout_preset: 'shelves', carousel_density: 'standard', spotlight_height: 'medium',
  covers: { shape: 'portrait', corners: 'sharp', size: 'medium', expand_focused_cover: false },
  focus: { style: 'ring', scale: 1, border_width_px: 2 },
}
const cinema = { ...shelves, layout_preset: 'cinema' }
const home = {
  version: 1, density: 'standard', hero: 'standard',
  rows: ['installed','collections','extensions','continue_playing'].map(shelf => ({ shelf })),
}
const stops = ['#461B4E', '#141832']
const accent = '#00DFBF'
const surface = '#254540'

type Scene = [before: string, after: string, bigpicture: object]
const scenes = new Map<string, Scene>([
  ['seed.background', ['base','seed-background',{ ...dock, seed: { ...seed, background: '#121E26' } }]],
  ['seed.foreground', ['base','seed-foreground',{ ...dock, seed: { ...seed, foreground: '#B2EDCA' } }]],
  ['seed.surface', ['base','surface',{ ...dock, seed: { ...seed, surface } }]],
  ['seed.accent', ['base','accent',{ ...dock, seed: { ...seed, accent } }]],
  ['seed.highlight', ['base','seed-highlight',{ ...dock, seed: { ...seed, highlight: '#5AEED5' } }]],
  ['accent', ['base','accent',{ ...dock, accent }]],
  ['surface', ['base','surface',{ ...dock, surface }]],
  ['layout_preset', ['shelves','dock',{ ...shelves, layout_preset: 'dock' }]],
  ['carousel_density', ['cinema','cinema-density',{ ...cinema, carousel_density: 'compact' }]],
  ['spotlight_height', ['cinema','cinema-large',{ ...cinema, spotlight_height: 'large' }]],
  ['covers.shape', ['shelves','shape',{ ...shelves, covers: { ...shelves.covers, shape: 'landscape' } }]],
  ['covers.size', ['shelves','small',{ ...shelves, covers: { ...shelves.covers, size: 'small' } }]],
  ['covers.corners', ['shelves','corners',{ ...shelves, covers: { ...shelves.covers, corners: 'round' } }]],
  ['focus.style', ['shelves','style',{ ...shelves, focus: { ...shelves.focus, style: 'glow' } }]],
  ['focus.border_width_px', ['shelves','border-width-px',{ ...shelves, focus: { ...shelves.focus, border_width_px: 8 } }]],
  ['font', ['shelves','font',{ ...shelves, font: 'mono' }]],
  ['background.color', ['paint','solid',{ ...dock, background: { kind: 'solid', color: '#153F3E' } }]],
  ['background.angle', ['gradient','angle',{ ...dock, background: { kind: 'gradient', stops, angle: 90 } }]],
  ['background.stops', ['gradient','stops',{ ...dock, background: { kind: 'gradient', stops: ['#16463C','#141832'], angle: 0 } }]],
  ['home.density', ['cinema','cinema-density',{ ...cinema, home: { ...home, density: 'small' } }]],
  ['home.hero', ['cinema','cinema-large',{ ...cinema, home: { ...home, hero: 'large' } }]],
])

export function screenExample(key: string) {
  if (!key.startsWith('bigpicture.')) return
  const field = key.slice('bigpicture.'.length)
  const scene = scenes.get(field)
  if (!scene) return
  const [before, after, bigpicture] = scene
  const pack: Record<string, unknown> = {
    manifest_version: 2, name: 'Solstice', id: 'community.solstice-' + key.replaceAll(/[._]/g,'-'),
    version: '1.0.0', targets: ['bigpicture'], license: 'MIT', author: 'Irori contributors',
    seed, bigpicture,
  }
  let value: unknown = bigpicture
  for (const step of field.split('.')) value = (value as Record<string, unknown>)[step]
  return {
    value, game: false, keyboard: false, screen: true, pack,
    before: 'tv-' + before, after: 'tv-' + after,
  }
}
