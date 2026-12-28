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
  .filter(entry => entry.isDirectory())
  .map(entry => entry.name)
assert(names.includes('aurora'))
for (const name of names) {
  const manifest = JSON.parse(read(new URL(name + '/manifest.json', examples)))
  assert(check(manifest), name + ' ' + validator.errorsText(check.errors))
}

const starter = { $schema: './pack-v2.schema.json', manifest_version: 2, name: 'Aurora' }
const card = changes => ({ ...starter, desktop: { card: changes } })
assert(check({ ...card({ radius: 24 }), future_extension: true }))
for (const invalid of [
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
