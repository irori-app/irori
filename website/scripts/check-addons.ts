import assert from 'node:assert/strict'
import { readFileSync, statSync, mkdirSync, writeFileSync } from 'node:fs'
import {
  guides, support, searchIndex, matches, normalise, contrast, defaults, aurora, manifest, shapes, focusStyles, layouts, effects,
} from '../src/data/addons'
import { fieldExample } from '../src/data/field-examples'
import { fieldChecks } from '../src/data/field-checks'
import fields from '../src/data/pack-fields.json'
import { hooks, host, sample, fragment } from '../src/data/extension-api'
import { COVERS } from '../src/data/covers'

// Docker builds from website/ alone. Keep its printable snapshot byte-for-byte in sync.
assert.equal(readFileSync("src/data/hooks.json","utf8"), readFileSync("../crates/extensions/fixtures/hooks.json","utf8"))
const api = [...hooks, ...host]
const sdk = readFileSync('../crates/extensions/src/irori.d.ts','utf8')
assert.equal(new Set(api.map(x => fragment(x.key))).size, api.length)
for (const item of api) {
  assert(sdk.includes('"' + item.key + '"'))
  assert(item.grant && item.input && item.output !== undefined)
  if (item.ms) {
    assert(item.ms >= 100 && item.ms <= 5000)
    const js = sample(item)
    assert(js.startsWith('irori.registerHook("' + item.key + '", input => ('))
    assert.deepEqual(JSON.parse(js.slice(js.indexOf('=> (') + 4, -2)), item.output)
  } else {
    const js = sample(item)
    assert(js.startsWith('await irori.callHost("' + item.key + '", '))
    assert.deepEqual(JSON.parse(js.slice(js.indexOf(', ') + 2, -1)), item.input)
  }
}

const comparisons = fields.flatMap(f => {
  const sample = fieldExample(f.key)
  if (!sample) return []
  const { before, after, value, pack } = sample
  const asset = (name: string) => readFileSync('public/screenshots/addons/sample-' + name + '.webp')
  assert(!asset(before).equals(asset(after)), f.key)
  let observed: unknown = pack
  for (const k of f.key.split('.')) observed = (observed as Record<string, unknown>)[k]
  assert.notEqual(value, undefined, f.key)
  assert.deepEqual(observed,value)
  if (sample.screen) {
    assert(before.startsWith('tv-') && after.startsWith('tv-'))
    assert.equal(pack.desktop, undefined)
    assert.equal(sample.keyboard, false)
    assert.equal(sample.game, false)
    assert.equal(pack.id, 'community.solstice-' + f.key.replaceAll(/[._]/g, '-'))
  }
  assert.deepEqual(pack.targets, f.scope === 'big' ? ['bigpicture'] : ['desktop'])
  if (sample.keyboard) {
    assert.equal(before, 'keyboard')
    assert.equal(pack.desktop, undefined)
    assert.equal(Object.keys(pack.bigpicture as object).length, 1)
  }
  return [pack]
})
assert.equal(comparisons.length, 58)
assert.equal(new Set(comparisons.map(pack => pack.id)).size, comparisons.length)
// Optionally verify the public test filters against a combined development run.
// Grouped tests must resolve to one passing lib test in the documented crate.
const logPath = process.argv.find(arg => arg.startsWith('--test-log='))?.slice('--test-log='.length)
const passing: string[] = []
if (logPath) {
  let crate = ''
  for (const line of readFileSync(logPath,'utf8').split(/\r?\n/)) {
    if (/^\s*Running /.test(line)) {
      const lib = line.replaceAll('\\','/').match(/Running unittests src\/lib.rs .+\/deps\/(irori_\w+)-[a-f0-9]+/)
      crate = lib ? lib[1].replaceAll('_','-') : ''
    }
    const name = line.match(/^test ([^ ]+) \.\.\. ok$/)
    if (name && crate) passing.push(crate + ' ' + name[1])
  }
}
assert.equal(fieldChecks.size, fields.length)
for (const field of fields) {
  const related = fieldChecks.get(field.key)
  assert(related, field.key)
  assert(related.en && related['pt-BR'],field.key)
  assert.match(related.crate,/^irori-[a-z-]+$/)
  assert.match(related.test,/^[a-z0-9_]+$/)
  if (logPath) {
    const matches = passing.filter(line => line.startsWith(related.crate + ' ') && line.includes(related.test))
    assert.equal(matches.length, 1, field.key + ' test filter ' + related.test)
    assert(matches[0].endsWith('::' + related.test),field.key)
  }
}
const propertyIds = fields.map(f => 'property-' + f.key.replaceAll('[]','').replaceAll('.','-').replaceAll('_','-'))
assert.equal(new Set(propertyIds).size, fields.length)
for (const f of fields) {
  assert(['1','2','2+','2x'].includes(f.format))
  assert(['number','string','integer','object','array','boolean'].includes(f.type))
  assert(['contrast','opaque','lift','motion','static'].includes(f.safety))
  assert(statSync('public/screenshots/' + f.image + '.webp').size > 0)
  for (const label of [f.title, f.values, f.default, f.editor, f.priority]) assert(label.en && label['pt-BR'])
}
for (const key of ['seed.accent','desktop.card.radius','desktop.sidebar.style','desktop.hero.fit','bigpicture.covers.shape','bigpicture.home.rows','desktop.game_page.regions','desktop.overlay.accent','desktop.transitions.focus']) {
  assert(fields.some(f => f.key === key),key)
}

const cases = [
  ['desktop.overlay','overlay'], ['unknown_ui_slot','badge'], ['bigpicture.home','layout'],
  ['irori pack new','terminal'], ['Theme Studio','aurora'], ['options.version','options'],
  ['reiniciar','icons'], ['--kind store-adapter','events'],
  ['capa', 'covers'], ['cartão', 'cards'], ['card.density', 'cards'], ['hub_id_format', 'build'],
  ['invalid_host', 'permissions'], ['--safe-mode', 'recovery'], ['--ext-dev', 'badge'],
]
const all = { kind: 'all', scope: 'all', version: 'all' }
const fragments = new Set<string>()
for (const lang of ['en', 'pt-BR'] as const) {
  const entries = [...guides(lang), ...support(lang)]
  const ids = entries.map(entry => entry.id)
  assert.deepEqual(ids, [...new Set(ids)])
  if (lang === 'en') ids.forEach(id => fragments.add(id))
  else assert.deepEqual(ids, [...fragments])

  for (const guide of entries) {
    assert(/^[a-z0-9-]+$/.test(guide.id))
    assert(guide.title && guide.steps.length && guide.check && guide.fix && guide.minutes && guide.image)
    assert(['v1','v2','api1','all'].includes(guide.version))
    assert(['pack','extension','all'].includes(guide.kind))
    assert(['desktop','big','all'].includes(guide.scope))
    if (guide.image) {
      assert(guide.alt)
      assert(statSync('public/screenshots/' + guide.image + '.webp').size > 0)
    }
    if (guide.scope === 'big') {
      assert(!matches(guide, searchIndex(guide), '', { ...all, scope: 'desktop' }))
    }
  }
  for (const [query, id] of cases) {
    const words = normalise(query).split(' ')
    assert(entries.some(g => g.id === id && matches(g, searchIndex(g), words, all)), lang + ' ' + query)
  }

  if (process.argv.includes('--built')) {
    const path = lang === 'en' ? 'addons' : 'addons/pt-br'
    const html = readFileSync('dist/docs/' + path + '/index.html', 'utf8')
    assert(html.includes('lang="' + lang + '"'))
    assert.equal((html.match(/class="field-test"/g) || []).length,fields.length)
    for (const check of new Set(fieldChecks.values())) assert(html.includes(check.test),check.test)
    const examples = [...html.matchAll(/href="data:application\/json;charset=utf-8,([^"]+)"/g)]
    const downloads = examples.map(m => JSON.parse(decodeURIComponent(m[1])))
    for (const pack of comparisons) assert.deepEqual(downloads.find(data => data.id === pack.id), pack)
    for (const palette of [defaults,aurora]) assert(downloads.some(data => data.seed.accent === palette.accent))
    for (const id of [...ids, ...propertyIds, 'properties', ...api.map(x => fragment(x.key)), 'events-api', 'host-api', 'changes','lab', 'lab-layout', 'lab-motion', 'lab-move', 'guide-search', 'palette-controls']) {
      assert.equal(html.split(' id="' + id + '"').length, 2, path + '#' + id)
    }
    for (const [, id] of html.matchAll(/ href="#([^"]+)"/g)) {
      assert(html.includes('id="' + id + '"'), path + '#' + id)
    }
  }
}

for (const name of ['kiln-and-comet', 'moth-cartographer', 'saltglass-tide']) {
  assert(COVERS.some(c => c.slug === name && !c.src))
}
assert.equal(contrast('#000000', '#ffffff'), 21)
assert.equal(contrast('#ffffff', '#ffffff'), 1)
assert.throws(() => manifest({ ...defaults, accent: '#abXXyz' }))
assert.throws(() => manifest({ ...defaults, shape: 'unknown' }))
assert.throws(() => manifest({ ...defaults, layout: 'callback' }))
assert.throws(() => manifest({ ...defaults, motion: 'loop' }))
const output = process.argv.find(value => value.startsWith('--emit='))?.slice(7)
if (output) mkdirSync(output)
let number = 0
for (const palette of [defaults, aurora]) {
  for (const shape of shapes) {
    for (const focus of focusStyles) {
      for (const layout of layouts) {
        for (const motion of effects) {
          const pack = manifest({ ...palette, shape, focus, layout, motion })
          assert.equal(pack.bigpicture.covers.shape, shape)
          assert.equal(pack.bigpicture.focus.style, focus)
          assert.equal(pack.seed.background, palette.background)
          if (layout === 'native') {
            assert(!('home' in pack.bigpicture) && !('layout_preset' in pack.bigpicture))
          } else {
            assert.equal(pack.bigpicture.layout_preset, layout)
            assert.equal(pack.bigpicture.home?.version, 1)
            assert.equal(pack.bigpicture.home?.rows.length, 4)
            assert.equal(pack.bigpicture.home?.rows[0].shelf, layout==='cinema' ? 'continue_playing' : 'installed')
          }
          if (motion==='none') assert(!('desktop' in pack))
          else assert.deepEqual(pack.desktop, {transitions:{version:1,focus:motion}})
          if (output) {
            const dir = output + '/' + number
            mkdirSync(dir)
            writeFileSync(dir + '/manifest.json', JSON.stringify(pack, null, 2) + '\n', {flag:'wx'})
          }
          number++
        }
      }
    }
  }
}
assert.equal(number, 162)

const examplesDir = process.argv.find(value => value.startsWith('--fields='))?.slice(9)
if (examplesDir) {
  mkdirSync(examplesDir)
  comparisons.forEach((pack,i) => {
    const dir = examplesDir + '/' + i
    mkdirSync(dir)
    writeFileSync(dir + '/manifest.json', JSON.stringify(pack,null,2) + '\n', { flag: 'wx' })
  })
}
