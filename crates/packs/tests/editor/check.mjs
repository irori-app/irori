import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import Ajv2020 from 'ajv/dist/2020.js'
import { getLanguageService } from 'vscode-json-languageservice'
import { TextDocument } from 'vscode-languageserver-textdocument'

// Use the schema shipped by pack new, independent of the Rust deserializer.
const read = url => readFileSync(url, 'utf8')
const schemaText = read(new URL('../../src/pack-v2.schema.json', import.meta.url))
const schema = JSON.parse(schemaText)
const validator = new Ajv2020({ allErrors: true, strict: false })
assert(validator.validateSchema(schema), validator.errorsText())
const check = validator.compile(schema)
const examples = new URL('../../examples/', import.meta.url)
const names = readdirSync(examples, { withFileTypes: true })
  .filter(entry => entry.isDirectory() && existsSync(new URL(entry.name + '/manifest.json', examples)))
  .map(entry => entry.name)
assert(names.includes('aurora'))
for (const name of names) {
  const manifest = JSON.parse(read(new URL(name + '/manifest.json', examples)))
  assert(check(manifest), name + ' ' + validator.errorsText(check.errors))
}

const starter = { $schema: './pack-v2.schema.json', manifest_version: 2, name: 'Aurora' }
const card = changes => ({ ...starter, desktop: { card: changes } })
assert(check({ ...card({ radius: 24 }), future_extension: true }))
const scene = changes => ({
  ...starter,
  scenes: { 'desktop.game': changes },
})
const motion = changes => scene({ motion: { version: 1, rules: [
  { target: 'surface', event: 'page', effect: 'fade', duration_ms: 100, intensity: 50, ...changes },
] } })
assert(check(motion({})), validator.errorsText(check.errors))
// Validate freeform composition.version: 2 scenes with containers, virtual collections,
// state, drawer, extension_slot, focus_neighbors, variants, when, z_index, vignette, pointer_events.
const v2Scene = {
  ...starter,
  scenes: {
    'desktop.library': {
      composition: {
        version: 2,
        state: {
          show_meta: { type: 'bool', default: true },
          browse_mode: { type: 'enum', default: 'orbit', variants: ['orbit', 'rail'] },
        },
        drawer: { id: 'all-games', kind: 'virtual_grid' },
        root: {
          id: 'stage',
          kind: 'stack',
          layers: [
            {
              id: 'hero',
              kind: 'artwork',
              z_index: 0,
              source: 'game.hero',
              fallback: 'game.cover',
              vignette: 'bottom_heavy',
              pointer_events: 'passthrough',
            },
            {
              id: 'hud',
              kind: 'column',
              z_index: 1,
              anchor: 'top',
              inset: { top_rem: 1, left_rem: 1.5, right_rem: 1.5 },
              gap_rem: 1,
              children: [
                {
                  id: 'controls',
                  kind: 'row',
                  gap_rem: 0.5,
                  children: [
                    { id: 'search', kind: 'search_trigger', focus_neighbors: { right: 'mode-btn', down: 'orbit' } },
                    {
                      id: 'mode-btn',
                      kind: 'button',
                      label: 'Switch',
                      on_press: { action: 'toggle_state', key: 'browse_mode' },
                      focus_neighbors: { left: 'search', down: 'orbit' },
                    },
                    { id: 'all-btn', kind: 'all_games_trigger', on_press: { action: 'toggle_all_games' } },
                  ],
                },
                {
                  id: 'meta-grid',
                  kind: 'grid',
                  when: 'state.show_meta && options.show_meta',
                  columns: [{ unit: 'fr', value: 2 }, { unit: 'min_max', min_rem: 14, max_fr: 1 }],
                  rows: [{ unit: 'auto' }],
                  children: [
                    {
                      id: 'ext',
                      kind: 'extension_slot',
                      extension_slot: { provider: 'community.pulso', slot: 'hero_stats', fallback_text: 'No stats' },
                    },
                  ],
                },
                {
                  id: 'orbit',
                  kind: 'virtual_orbit',
                  when: "state.browse_mode == 'orbit'",
                  orbit: { visible: 9, follow_selection: true, curve: 'arc', card_width_rem: 9.5, card_height_rem: 13.5, focus_scale: 1.18 },
                  query: { source: 'filtered_library', sort: 'recent_then_title' },
                  variants: [{ input_mode: 'gamepad', scale: 1.05, opacity: 1 }],
                },
                { id: 'rail', kind: 'virtual_rail', when: "state.browse_mode == 'rail'" },
                { id: 'grid-alt', kind: 'virtual_grid', when: 'false' },
                { id: 'list-alt', kind: 'virtual_list', when: 'false' },
              ],
            },
          ],
        },
      },
    },
  },
}
assert(check(v2Scene), validator.errorsText(check.errors))
for (const invalid of [
  motion({ event: 'untrusted' }),
  motion({ intensity: 101 }),
  motion({ duration_ms: -1 }),
  motion({ script: 'custom' }),
  scene({ composition: { version: 99, root: { id: 'root', kind: 'row' } } }),
  scene({ composition: { version: 1, root: { id: 'root', kind: 'script' } } }),
  scene({ composition: { version: 1, root: { id: 'root', kind: 'row' }, state: { show: { type: 'bool', default: true } } } }),
  scene({ composition: { version: 2, root: { id: 'root', kind: 'script' } } }),
  scene({ composition: { version: 2, root: { id: 'root', kind: 'row', vignette: 'invalid_mask' } } }),
  scene({ composition: { version: 2, root: { id: 'root', kind: 'row', pointer_events: 'none' } } }),
  scene({ composition: { version: 2, root: { id: 'root', kind: 'virtual_orbit', orbit: { visible: 99 } } } }),
  scene({ composition: { version: 2, root: { id: 'root', kind: 'extension_slot' } } }),
  scene({ composition: { version: 2, root: { id: 'root', kind: 'row' }, components: {} } }),
  card({ radius: 25 }),
  card({ density: 'wide' }),
  { ...starter, desktop: { wallpaper: { kind: 'gradient' } } },
  { ...starter, bigpicture: { background: { kind: 'image' } } },
  { ...starter, manifest_version: 1 },
]) {
  assert.equal(check(invalid), false, JSON.stringify(invalid))
}

// The editor gets a virtual project with exactly two files. No schema URL
// can reach the network, even if an example accidentally points outside.
const documentUri = 'file:///example/My%20Theme/manifest.json'
const schemaUri = new URL(starter.$schema, documentUri).href
const requests = []
const service = getLanguageService({
  workspaceContext: { resolveRelativePath: (path, base) => new URL(path, base).href },
  schemaRequestService: async uri => {
    requests.push(uri)
    assert.equal(uri, schemaUri)
    return schemaText
  },
})
service.configure({ validate: true, allowComments: false })
let version = 0
function open(value) {
  const doc = TextDocument.create(documentUri, 'json', ++version, JSON.stringify(value, null, 2))
  return [doc, service.parseJSONDocument(doc)]
}

const [good, parsed] = open(card({ density: 'comfortable', radius: 24 }))
assert.deepEqual(await service.doValidation(good, parsed), [])
const pivot = good.getText().indexOf('"comfortable"')
assert(pivot >= 0)
const result = await service.doComplete(good, good.positionAt(pivot + 1), parsed)
const labels = new Set(result.items.map(item => item.label.replaceAll('"', '')))
for (const density of ['compact', 'comfortable', 'spacious']) {
  assert(labels.has(density), 'Missing ' + density + ' in ' + JSON.stringify([...labels]))
}

const [bad, invalid] = open(card({ radius: 25 }))
const warnings = await service.doValidation(bad, invalid)
assert(warnings.some(warning => bad.getText(warning.range).includes('25')), JSON.stringify(warnings))
assert.deepEqual(await service.doValidation(...open(card({ radius: 24 }))), [])
assert.deepEqual([...new Set(requests)], [schemaUri])
console.log('Validated', names.length, 'examples, completions, invalid values and recovery offline')

// These are scene fragments for the same host as the editor, not standalone packs.
for (const id of ['galeria', 'orbita', 'bolso']) {
  const data = JSON.parse(read(new URL('scene_projects/layout/' + id + '.json', examples)))
  assert(check(scene(data)), id + ' ' + validator.errorsText(check.errors))
  if (id === 'galeria') {
    const track = data.motion.rules[0].channels[0]
    track.shape = { steps: 0 }
    assert(!check(scene(data)))
    track.shape = { bezier: [10, 0, 100, 101] }
    assert(!check(scene(data)))
  }
}

// Keep editor completion and rejection rules aligned with the native reader.
const layout = name => JSON.parse(read(new URL('scene_projects/layout/' + name + '.json', examples)))
const home = layout('orbita-home')
const wheel = { ...starter, scenes: { 'screen.home': home } }
assert(check(wheel), validator.errorsText(check.errors))
home.options.carousel_depth = 101
assert(!check(wheel))
for (const [field, badValue] of [['grid_column', 7], ['grid_row', 0], ['row_span', 7]]) {
  const { composition } = layout('galeria')
  const grid = composition.root.children.find(node => node.kind === 'grid')
  grid.children.find(node => node.id === 'cover').style[field] = badValue
  assert(!check(scene({ composition })), field)
}
const pocket = layout('bolso')
pocket.composition.root.children.find(node => node.id === 'information').fills.body = 'unknown'
assert(!check(scene(pocket)))
const gallery = layout('galeria')
gallery.motion.rules[0].channels[0].keys[0].ease = 'damped'
assert(!check(scene(gallery)))
