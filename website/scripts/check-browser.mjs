// Exercise the actual production build served by Caddy. No author code or remote site.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { setTimeout as delay } from 'node:timers/promises'

const driver = spawn('chromedriver', ['--port=9515'], { stdio: 'inherit' })
const elementKey = 'element-6066-11e4-a52e-4f735466cecf'
let session = ''
async function command(path, data, method = data === undefined ? 'GET' : 'POST') {
  const response = await fetch('http://127.0.0.1:9515' + session + path, {
    method, headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(data), signal: AbortSignal.timeout(25000),
  }).catch(cause => { throw new Error(method + ' ' + path + ' failed', { cause }) })
  const { value } = await response.json()
  if (!response.ok) throw Error(path + ' ' + value.message)
  return value
}
const script = (source, ...args) => command('/execute/sync', { script: source, args })
const read = (css, prop) => script('return document.querySelector(arguments[0])[arguments[1]]', css, prop)
const element = async value => '/element/' + (await command('/element', { using: 'css selector', value }))[elementKey]
async function click(css) {
  // The guide animates anchor scrolling. Finish scrolling before ChromeDriver
  // computes the physical pointer position, and still use a real pointer hit.
  await script("document.querySelector(arguments[0]).scrollIntoView({block:'center',behavior:'instant'})", css)
  await command((await element(css)) + '/click', {})
}
const keys = async (css, text) => command((await element(css)) + '/value', { text })
const devtools = (cmd, params) => command('/goog/cdp/execute', { cmd, params })
async function capture(name, css) {
  console.log('Capturing ' + name)
  // Ask the compositor for a clip without temporarily resizing the page to
  // the height of a card. Resizing can change both media queries and focus.
  const clip = css ? await script(`
    const r = document.querySelector(arguments[0]).getBoundingClientRect()
    return { x: Math.max(0, scrollX + r.x), y: Math.max(0, scrollY + r.y),
      width: Math.ceil(r.width), height: Math.ceil(r.height), scale: 1 }
  `, css) : undefined
  const { data: image } = await devtools('Page.captureScreenshot', {
    format: 'png', captureBeyondViewport: Boolean(css), clip,
  })
  writeFileSync('browser-check/' + name + '.png', Buffer.from(image, 'base64'))
}
async function exported() {
  const link = await read('#lab-save', 'href')
  assert.match(link, /^data:application\/json;charset=utf-8,/)
  const text = decodeURIComponent(link.slice(link.indexOf(',') + 1))
  assert.equal(text, await read('#lab-code', 'textContent'))
  return JSON.parse(text)
}
async function checkGallery(name, pt) {
  const field = '#property-desktop-surfaces-panel'
  const example = field + ' .field-experiment'
  const query = '#guide-search input[name=query]'
  const track = '#guide-search select[name=track]'
  const visible = () => script('return document.querySelectorAll(".ad-entry:not([hidden])").length')
  const baseline = await visible()
  assert.ok(baseline > 1)
  for (const filter of ['scope','kind','version']) {
    assert.equal(await read('#guide-search select[name=' + filter + ']', 'value'), 'all', filter)
  }
  assert.equal(await read(field, 'hidden'), true)
  await keys(track, '\ue010') // Preview only
  await keys(query, 'desktop.surfaces.panel')
  assert.equal(await read(track, 'value'), 'preview')
  assert.equal(await read(query, 'value'), 'desktop.surfaces.panel')
  assert.equal(await visible(), 1)
  assert.equal(await read(field, 'open'), true)
  assert.equal(await read(field, 'hidden'), false)
  assert.equal(await script('return document.activeElement === document.querySelector(arguments[0])', query), true)
  await click(field + ' .ad-permalink')
  await script('return new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))')
  assert.equal(await script('return location.hash'), field)
  assert.equal(await script('return document.activeElement === document.querySelector(arguments[0])', field + ' summary'), true)
  const related = field + ' .field-test'
  assert.equal(await read(related, 'open'), false)
  await keys(related + ' summary', '\ue007')
  assert.equal(await read(related, 'open'), true)
  assert.equal((await read(related + ' code', 'textContent')).trim(),
    'cargo test -p irori-ui --lib desktop_surfaces_are_independent_and_scoped')
  assert.equal(await script('const el = document.querySelector(arguments[0]); return el.scrollWidth <= el.clientWidth + 1', related), true)
  await click(related + ' summary')
  assert.equal(await read(related, 'open'), false)
  assert.equal(await read(field, 'open'), true)
  const save = example + ' a[download]'
  assert.equal(await read(save, 'download'), 'manifest.json')
  const href = await read(save, 'href')
  assert.match(href, /^data:application\/json;charset=utf-8,/)
  const manifest = JSON.parse(decodeURIComponent(href.slice(href.indexOf(',') + 1)))
  assert.deepEqual(manifest.targets, ['desktop'])
  assert.equal(manifest.desktop.surfaces.panel, '#384577')
  assert.equal(JSON.parse(await read(example + ' code', 'textContent')), manifest.desktop.surfaces.panel)
  const images = await script(`
    const box = document.querySelector(arguments[0])
    box.scrollIntoView({block:'center',behavior:'instant'})
    return Promise.all(Array.from(box.querySelectorAll('img'), async image => {
      await image.decode()
      return [image.naturalWidth, image.naturalHeight, image.alt, image.src]
    }))
  `, example)
  assert.equal(images.length, 2)
  assert.deepEqual(images[0].slice(0,2), images[1].slice(0,2))
  assert.ok(images[0][0] > 0 && images[0][1] > 0)
  assert.notEqual(images[0][3], images[1][3])
  assert.ok(images[0][2].endsWith(pt ? 'Antes' : 'Before'))
  assert.ok(images[1][2].endsWith(pt ? 'Com o exemplo' : 'With example'))
  assert.equal(await script('return Math.max(0, document.documentElement.scrollWidth - innerWidth)'), 0)
  await capture(name + '-gallery', field)
  await click('#guide-search button[type=reset]')
  await script('return new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))')
  assert.equal(await read(query, 'value'), '')
  assert.equal(await read(track, 'value'), 'stable')
  assert.equal(await visible(), baseline, 'Clear must restore the list of stable properties')
  assert.equal(await read(field, 'hidden'), true)

  await keys(query, 'bigpicture.osk_key')
  const keysField = '#property-bigpicture-osk-key'
  assert.equal(await visible(), 1)
  assert.equal(await read(keysField, 'open'), true)
  const link = keysField + ' .field-experiment a[download]'
  const keyboardUrl = await read(link, 'href')
  const keyboard = JSON.parse(decodeURIComponent(keyboardUrl.slice(keyboardUrl.indexOf(',') + 1)))
  assert.deepEqual(keyboard.targets, ['bigpicture'])
  assert.deepEqual(keyboard.bigpicture, { osk_key: '#FAB676' })
  assert.match(await read(link, 'textContent'), /Big Screen/)
  await click('#guide-search button[type=reset]')
  await script('return new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))')
  const ring = '#property-bigpicture-seed-highlight'
  assert.equal(await read(query, 'value'), '')
  assert.equal(await read(track, 'value'), 'stable')
  await keys(query, 'bigpicture.seed.highlight')
  assert.equal(await visible(), 0, 'Stable filters out the experimental highlight')
  assert.equal(await read(ring, 'hidden'), true)
  await keys(track, '\ue010') // End selects Preview only, preserving the query
  assert.equal(await read(track, 'value'), 'preview')
  assert.equal(await read(query, 'value'), 'bigpicture.seed.highlight')
  assert.equal(await visible(), 1)
  assert.equal(await read(ring, 'hidden'), false)
  assert.equal(await read(ring, 'open'), true)
  const download = ring + ' .field-experiment a[download]'
  const ringUrl = await read(download, 'href')
  const theme = JSON.parse(decodeURIComponent(ringUrl.slice(ringUrl.indexOf(',') + 1)))
  assert.deepEqual(theme.targets, ['bigpicture'])
  assert.equal(theme.bigpicture.seed.highlight, '#5AEED5')
  assert.equal(theme.bigpicture.seed.accent, '#FA9B58')
  assert.equal(theme.bigpicture.layout_preset, 'dock')
  assert.match(await read(download, 'textContent'), /Big Screen/)
  await click('#guide-search button[type=reset]')
  await script('return new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))')
  assert.equal(await visible(), baseline)
}
async function exercise({ width, height, lang, reduced }) {
  const pt = lang === 'pt-BR'
  const name = lang + '-' + width
  console.log('Starting ' + name)
  await devtools('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  await devtools('Emulation.setEmulatedMedia', { features: [
    { name: 'prefers-reduced-motion', value: reduced ? 'reduce' : 'no-preference' },
  ] })
  await command('/url', { url: 'http://localhost:8080/docs/addons/' + (pt ? 'pt-br/' : '') + '#lab' })
  assert.equal(await read('html', 'lang'), lang)
  assert.match(await read('#lab-target', 'textContent'), pt ? /Selecionado/ : /Selected/)
  console.log(name + ' ready')
  const original = await exported()
  assert.equal(original.seed.accent, '#7aebc3')
  assert.equal(original.desktop, undefined)
  const before = await read('.ad-screen', 'outerHTML')
  console.log(name + ' editing the theme')
  await keys('#lab-layout', '\ue010') // End
  await keys('#lab-motion', '\ue010')
  const edited = await exported()
  assert.equal(edited.bigpicture.home.rows[0].shelf, 'installed')
  assert.equal(edited.desktop.transitions.focus, 'tint')
  assert.equal(await read('.ad-screen', 'outerHTML'), before)
  assert.equal(await read('[data-origin="layout"]', 'textContent'), pt ? 'Editado' : 'Edited')
  const previous = await read('#lab-target', 'textContent')
  await keys('#lab-move', '\ue00d') // Space
  assert.notEqual(await read('#lab-target', 'textContent'), previous)
  assert.equal(await script('return document.activeElement.id'), 'lab-move')
  assert.equal(await script('return document.querySelectorAll("#lab-overlay [data-current=true]").length'), 1)
  if (reduced) {
    assert.equal(await script('return matchMedia("(prefers-reduced-motion: reduce)").matches'), true)
    assert.equal(await script('return document.querySelector("#lab-overlay").getAnimations({subtree:true}).length'), 0)
  }
  const overflow = await script('return Math.max(0, document.documentElement.scrollWidth - innerWidth)')
  assert.equal(overflow, 0, name + ' overflow by ' + overflow + 'px')
  await capture(name + '-theme', '.ad-example')
  console.log(name + ' testing empty state and validation')
  await keys('#lab-state', '\ue010')
  assert.equal(await read('#lab-game', 'disabled'), true)
  assert.equal(await script('return document.querySelector(".ad-empty").getClientRects().length > 0'), true)
  await keys('#lab-state', '\ue011') // Home
  assert.equal(await read('#lab-game', 'disabled'), false)
  await command((await element('#accent')) + '/clear', {})
  await keys('#accent', '#bad')
  assert.equal(await read('#lab-copy', 'disabled'), true)
  assert.equal(await read('#lab-save', 'href'), '')
  assert.deepEqual(JSON.parse(await read('#lab-code', 'textContent')), edited)
  await capture(name + '-invalid', '#palette-controls')
  await keys('#accent', 'ace')
  assert.equal((await exported()).seed.accent, '#badace')
  console.log(name + ' restoring defaults')
  await click('#lab-default')
  assert.equal((await exported()).seed.accent, '#ff6b2c')
  await click('#palette-controls button[type=reset]')
  assert.deepEqual(await exported(), original)
  await checkGallery(name, pt)
  console.log(name + ' keyboard, focus, preview, export and recovery passed')
}

try {
  mkdirSync('browser-check', { recursive: true })
  for (let attempt = 0; attempt < 50; ++attempt) {
    if (driver.exitCode !== null) throw Error('ChromeDriver terminated before startup')
    const status = await command('/status').catch(() => null)
    if (status?.ready) break
    await delay(100)
  }
  const { sessionId } = await command('/session', { capabilities: { alwaysMatch: {
    browserName: 'chrome', pageLoadStrategy: 'eager', 'goog:chromeOptions': {
      args: ['--headless', '--disable-dev-shm-usage', '--disable-background-networking', '--no-first-run'],
    },
  } } })
  session = '/session/' + sessionId
  for (const options of [
    { width: 1280, height: 800, lang: 'pt-BR', reduced: false },
    { width: 390, height: 844, lang: 'en', reduced: true },
  ]) {
    try { await exercise(options) } catch (error) {
      await capture('failure-' + options.lang).catch(() => {})
      throw error
    }
  }
} finally {
  if (session) await command('', undefined, 'DELETE').catch(() => {})
  driver.kill()
}
