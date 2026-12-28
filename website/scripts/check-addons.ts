import assert from 'node:assert/strict'
import { readFileSync, statSync } from 'node:fs'
import {
  guides, support, searchIndex, matches, contrast, defaults, aurora, manifest, shapes, focusStyles,
} from '../src/data/addons'
import { COVERS } from '../src/data/covers'

const cases = [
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
    for (const id of [...ids, 'lab', 'guide-search', 'palette-controls']) {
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
