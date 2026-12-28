import assert from 'node:assert/strict'
import { readFileSync, statSync } from 'node:fs'
import {
  guides, support, searchIndex, matches, contrast, defaults, aurora, manifest, shapes, focusStyles,
} from '../src/data/addons'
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
    assert(entries.some(g => g.id === id && matches(g, searchIndex(g), query, all)), lang + ' ' + query)
  }

  if (process.argv.includes('--built')) {
    const path = lang === 'en' ? 'addons' : 'addons/pt-br'
    const html = readFileSync('dist/docs/' + path + '/index.html', 'utf8')
    assert(html.includes('lang="' + lang + '"'))
    const examples = [...html.matchAll(/href="data:application\/json;charset=utf-8,([^"]+)"/g)]
    const downloads = examples.map(m => JSON.parse(decodeURIComponent(m[1])))
    for (const palette of [defaults,aurora]) assert(downloads.some(data => data.seed.accent === palette.accent))
    for (const id of [...ids, ...api.map(x => fragment(x.key)), 'events-api', 'host-api', 'changes','lab', 'guide-search', 'palette-controls']) {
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
for (const palette of [defaults, aurora]) {
  for (const shape of shapes) {
    for (const focus of focusStyles) {
      const pack = manifest({ ...palette, shape, focus })
      assert.equal(pack.bigpicture.covers.shape, shape)
      assert.equal(pack.bigpicture.focus.style, focus)
      assert.equal(pack.seed.background, palette.background)
    }
  }
}
