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
