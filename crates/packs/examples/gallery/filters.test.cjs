const assert = require('node:assert/strict')
const { matches, capture, profile } = require('./filters.js')
const data = {
  name: 'Bolso', category: 'Portátil', pad: 'Foco em anel', motion: '',
  screens: 'desktop.game screen.home', access: 'Movimento estático',
  version: '0.1.0', compat: '>=1.6.8'
}
const query = picks => matches(data, 'Biblioteca de jogos', picks)
assert.ok(query({ query: ' PORTATIL   jogo ', screen: 'screen.home', pad: 'Foco em anel' }))
assert.ok(!query({ query: 'vitrine' }))
assert.ok(query({}))
for (const [key, v] of Object.entries({ pad:'Foco padrão',access:'Alto contraste',
  screen:'desktop', profile:'Com animações', version:'1',compat:'>=9.9.9' })) {
  assert.ok(!query({ [key]: v }), key)
}
assert.equal(profile(data, ''), 'Sem animações do tema')
const custom = { ...data, motion: 'screen.home' }
assert.equal(profile(custom, 'screen.home'), 'Com animações')
assert.equal(profile(custom, 'desktop.game'), 'Sem animações do tema')
const shots = [{ lang:'Português', ratio:'32∶9' },{ lang:'日本語', ratio:'16∶9' }]
for (const [picks,count] of [[{},2],[{lang:'日本語',ratio:'32∶9'},0],[{ratio:'16∶9'},1],[{lang:'Português'},1]]) {
  assert.equal(shots.filter(s => capture(s, picks)).length, count)
}
console.log('Offline selection and capture filters passed.')
