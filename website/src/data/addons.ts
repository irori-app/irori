import handbook from './handbook.json'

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

/** The application embeds this same, reviewed, bilingual handbook for offline use. */
export function guides(lang: GuideLang): Guide[] {
  return (handbook[lang] as Guide[]).slice(0, 3)
}

export function support(lang: GuideLang): Guide[] {
  return (handbook[lang] as Guide[]).slice(3)
}

export function normalise(text: string) {
  return text.normalize('NFD').replace(/[\u0300-\u036f]/g,'').toLowerCase().replace(/[^a-z0-9.]+/g,' ').trim()
}

export function searchIndex(g: Guide) {
  return normalise([g.title,g.keywords,g.commands,...g.steps,g.check,g.fix].join(' '))
}

export function matches(item: Pick<Guide,'scope'|'kind'|'version'>, index: string, query: string | string[], filters: Record<'kind'|'scope'|'version',string>) {
  return (['kind','scope','version'] as const).every(key => filters[key] === 'all' || item[key] === 'all' || item[key] === filters[key])
    && (typeof query === 'string' ? normalise(query).split(' ') : query).every(word => index.includes(word))
}

export const colors = ['background','surface','foreground','accent'] as const
export const shapes = ['portrait','square','landscape'] as const
export const focusStyles = ['ring','glow','both'] as const
export const layouts = ['native','cinema','compact'] as const
export const effects = ['none','fade','tint'] as const
export type Colors = Record<typeof colors[number],string>
export type Lab = Colors & {shape:string; focus:string; layout:string; motion:string}
export const defaults: Lab = {background:'#121016',surface:'#1c1824',foreground:'#f3effa',accent:'#ff6b2c',shape:'portrait',focus:'ring',layout:'native',motion:'none'}
export const aurora: Lab = {background:'#0d1926',surface:'#192d40',foreground:'#eef8ff',accent:'#7aebc3',shape:'square',focus:'both',layout:'native',motion:'none'}
export function manifest(data:Lab) {
  if (!colors.every(c => /^#[a-f0-9]{6}$/i.test(data[c])) || !shapes.some(s=>s===data.shape) || !focusStyles.some(s=>s===data.focus)) throw Error('Invalid palette or cover')
  const {shape, focus, layout, motion, ...seed} = data
  if (!layouts.some(s=>s===layout) || !effects.some(s=>s===motion)) throw Error('Unknown layout or motion')
  // Preserve a palette-only example unless the reader explicitly opts into a hint.
  const compact = layout === 'compact'
  const rows = compact ? ['installed','collections','extensions','continue_playing']
    : ['continue_playing','installed','extensions','collections']
  const home = {
    version:1, hero:compact ? 'small' : 'large', density:compact ? 'small' : 'standard',
    rows:rows.map(shelf => ({shelf})),
  }
  return {
    manifest_version:2, id:'community.aurora', name:'Aurora', version:'0.1.0', targets:['desktop','bigpicture'],
    seed:{mode:'dark', background:seed.background,surface:seed.surface,foreground:seed.foreground,accent:seed.accent},
    bigpicture:{
      covers:{shape},focus:{style:focus},
      ...(layout==='native' ? {} : {layout_preset:layout, home}),
    },
    ...(motion==='none' ? {} : {desktop:{transitions:{version:1,focus:motion}}}),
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
