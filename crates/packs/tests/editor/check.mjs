import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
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
  .filter(entry => entry.isDirectory() && !(["scene_projects", "gallery", "resources"].includes(entry.name)))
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
for (const invalid of [
  motion({ event: 'untrusted' }),
  motion({ intensity: 101 }),
  motion({ duration_ms: -1 }),
  motion({ script: 'custom' }),
  scene({ composition: { version: 2, root: { id: 'root', kind: 'row' } } }),
  scene({ composition: { version: 1, root: { id: 'root', kind: 'script' } } }),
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
