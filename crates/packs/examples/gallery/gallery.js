'use strict'
const get = id => document.getElementById(id)
const filters = get('filters')
const cards = [...document.querySelectorAll('article')]
const views = [...get('shot').options]
const fields = ['access', 'profile', 'version', 'compat', 'pad']
const option = (key, values) => {
  for (const v of new Set(values)) get(key).add(new Option(v, v))
}
for (const key of fields) option(key, cards.map(card => card.dataset[key]))
for (const key of ['lang', 'ratio']) option(key, views.map(view => view.dataset[key]))
const search = cards.map(card => card.textContent)
function update() {
  const picks = Object.fromEntries([...fields,'query','lang','ratio','screen'].map(key => [key,get(key).value]))
  const available = views.filter(v => themeFilters.capture(v.dataset, picks))
  for (const view of views) view.disabled = !available.includes(view)
  get('shot').disabled = !available.length
  if (available.length && !available.some(v => v.selected)) get('shot').value = available[0].value
  const selected = get('shot').selectedOptions[0]
  const screen = get('screen').value
  let count = 0
  for (const [i, card] of cards.entries()) {
    const data = card.dataset
    const profile = themeFilters.profile(data, screen)
    card.hidden = !available.length || !themeFilters.matches(data, search[i], picks)
    if (card.hidden) continue
    count++
    const url = data.name + '-' + selected.value + '.png'
    const shot = card.querySelector('img')
    if (shot.getAttribute('src') !== url) shot.src = url
    card.querySelector('.shot').href = url
    card.querySelector('.shot').classList.toggle('full', selected.value !== '1280')
    card.querySelector('.scope').textContent = screen ? get('screen').selectedOptions[0].text + ' · ' + profile : profile
  }
  get('status').textContent = !available.length ? 'Nenhuma captura nessa proporção e idioma. Altere um dos filtros.' :
    !count ? 'Nenhum tema encontrado. Tente limpar os filtros.' :
    count === 1 ? '1 tema encontrado' : count + ' temas encontrados'
}
filters.addEventListener('input', update)
filters.addEventListener('change', update)
filters.addEventListener('submit', event => event.preventDefault())
filters.addEventListener('reset', () => queueMicrotask(update))
get('portable').addEventListener('click', () => {
  filters.reset()
  get('query').value = 'Portátil'
  update()
  get('bolso').querySelector('.shot').focus()
})
filters.hidden = false
update()
