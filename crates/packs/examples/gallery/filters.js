// Pure functions shared by offline HTML and the command-line regression tests.
const themeFilters = (() => {
  const normalize = text => text.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLocaleLowerCase('pt-BR')
  const profile = (data, screen) => {
    const animated = screen ? data.motion.split(' ').includes(screen) : !!data.motion
    return animated ? 'Com animações' : 'Sem animações do tema'
  }
  const fits = (value, pick) => !pick || pick === value
  const capture = (data, picks) => fits(data.lang, picks.lang) && fits(data.ratio, picks.ratio)
  function matches(data, description, picks) {
    const haystack = normalize(description + ' ' + Object.values(data).join(' '))
    return normalize(picks.query || '').trim().split(/\s+/).every(term => haystack.includes(term)) &&
      (!picks.screen || data.screens.split(' ').includes(picks.screen)) &&
      fits(profile(data, picks.screen), picks.profile) &&
      ['access', 'version', 'compat', 'pad'].every(key => fits(data[key], picks[key]))
  }
  return { capture, matches, profile }
})()
if (typeof module === 'object') module.exports = themeFilters
