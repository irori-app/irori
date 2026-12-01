<script setup lang="ts">
/**
 * Big Picture on an interactive Steam Deck OLED-style handheld.
 * Every control works: click L1/R1, D-pad, trackpads, A (Details), Y (OSK),
 * B (Back), or Quick Access (...); touch/click or swipe directly on the OLED
 * screen; or plug in a real controller (HTML5 Gamepad API, event-driven).
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'

export interface HandheldShot {
  /** File stem under /screenshots/bigpicture/. */
  stem: string
  theme: string
  layout: string
  /** The screen's most telling colour, for the ambient light behind the device. */
  accent: string
}

type ScreenMode = 'home' | 'details' | 'osk'
type ButtonId =
  | 'l1'
  | 'r1'
  | 'dpad-left'
  | 'dpad-right'
  | 'dpad-up'
  | 'dpad-down'
  | 'a'
  | 'b'
  | 'x'
  | 'y'
  | 'home'
  | 'quick'
  | 'pad-left'
  | 'pad-right'

const props = defineProps<{
  shots: HandheldShot[]
  labels: {
    list: string
    previous: string
    next: string
    shot: string
    pause: string
    play: string
    hint: string
    modes: {
      home: string
      details: string
      osk: string
      quickAccess: string
      back: string
    }
  }
}>()

const DWELL_MS = 5200

const index = ref(0)
const mode = ref<ScreenMode>('home')
const quickOpen = ref(false)
const pressed = ref<ButtonId | null>(null)
const stickBias = ref({ x: 0, y: 0 })
const playing = ref(false)
const tilt = ref({ x: 0, y: 0 })
const ripple = ref<{ id: number; x: number; y: number } | null>(null)
const stage = ref<HTMLElement | null>(null)
const screenEl = ref<HTMLElement | null>(null)

let timer: number | undefined
let pressTimer: number | undefined
let rippleTimer: number | undefined
let observer: IntersectionObserver | undefined
let gamepadRaf: number | undefined
let connectedPads = 0
let lastPadButtons: boolean[] = []
let reduced = false
let inView = false
let held = false
let dragStart: { x: number; y: number; time: number } | null = null
let rippleSeq = 0

const current = computed(() => props.shots[index.value]!)
const activeAccent = computed(() => {
  if (mode.value === 'details') return '#ff7a3d'
  if (mode.value === 'osk') return '#a855f7'
  return current.value.accent
})

const describe = (shot: HandheldShot) => props.labels.shot.replace('{theme}', shot.theme).replace('{layout}', shot.layout)
const liveStatus = computed(() => {
  if (mode.value === 'details') return `${props.labels.modes.details} (${describe(current.value)})`
  if (mode.value === 'osk') return `${props.labels.modes.osk} (${describe(current.value)})`
  return describe(current.value)
})

function flashButton(btn: ButtonId, dx = 0, dy = 0) {
  pressed.value = btn
  stickBias.value = { x: dx, y: dy }
  window.clearTimeout(pressTimer)
  pressTimer = window.setTimeout(() => {
    pressed.value = null
    stickBias.value = { x: 0, y: 0 }
  }, 210)
}

function showRipple(clientX: number, clientY: number) {
  if (reduced || !screenEl.value) return
  const box = screenEl.value.getBoundingClientRect()
  const x = ((clientX - box.left) / box.width) * 100
  const y = ((clientY - box.top) / box.height) * 100
  ripple.value = { id: ++rippleSeq, x, y }
  window.clearTimeout(rippleTimer)
  rippleTimer = window.setTimeout(() => (ripple.value = null), 520)
}

function show(next: number, btn?: ButtonId, dx = 0) {
  const count = props.shots.length
  index.value = (next + count) % count
  mode.value = 'home'
  if (btn) flashButton(btn, dx, 0)
  schedule()
}

function choose(next: number, btn?: ButtonId, dx = 0) {
  playing.value = false
  quickOpen.value = false
  show(next, btn, dx)
}

function stepPrev(btn: ButtonId = 'l1') {
  choose(index.value - 1, btn, -1)
}

function stepNext(btn: ButtonId = 'r1') {
  choose(index.value + 1, btn, 1)
}

function openMode(nextMode: ScreenMode, btn?: ButtonId) {
  playing.value = false
  quickOpen.value = false
  mode.value = mode.value === nextMode && nextMode !== 'home' ? 'home' : nextMode
  if (btn) flashButton(btn, 0, nextMode === 'osk' ? 1 : -0.6)
  schedule()
}

function goBack(btn: ButtonId = 'b') {
  playing.value = false
  if (quickOpen.value) {
    quickOpen.value = false
  } else if (mode.value !== 'home') {
    mode.value = 'home'
  }
  flashButton(btn, 0, 0)
  schedule()
}

function toggleQuickAccess(btn: ButtonId = 'quick') {
  playing.value = false
  quickOpen.value = !quickOpen.value
  flashButton(btn, 0, 0)
  schedule()
}

function schedule() {
  window.clearTimeout(timer)
  if (!playing.value || !inView || held || reduced || mode.value !== 'home' || quickOpen.value) return
  timer = window.setTimeout(() => show(index.value + 1, 'r1', 0.6), DWELL_MS)
}

function togglePlay() {
  playing.value = !playing.value
  if (playing.value) {
    mode.value = 'home'
    quickOpen.value = false
  }
  schedule()
}

function onPointerMove(event: PointerEvent) {
  if (reduced || event.pointerType !== 'mouse' || !stage.value) return
  const box = stage.value.getBoundingClientRect()
  const x = (event.clientX - box.left) / box.width - 0.5
  const y = (event.clientY - box.top) / box.height - 0.5
  tilt.value = { x: -y * 5.5, y: x * 7 }
}

function hold(on: boolean) {
  held = on
  if (!on) tilt.value = { x: 0, y: 0 }
  schedule()
}

/** Touchscreen & mouse direct interaction on the OLED display. */
function onScreenPointerDown(event: PointerEvent) {
  if (event.button !== 0 && event.pointerType === 'mouse') return
  dragStart = { x: event.clientX, y: event.clientY, time: performance.now() }
}

function onScreenPointerUp(event: PointerEvent) {
  if (!dragStart) return
  const dx = event.clientX - dragStart.x
  const dy = event.clientY - dragStart.y
  dragStart = null

  // Horizontal swipe switches themes.
  if (Math.abs(dx) > 36 && Math.abs(dx) > Math.abs(dy) * 1.2) {
    if (dx < 0) stepNext('dpad-right')
    else stepPrev('dpad-left')
    return
  }

  // Tap/click inside the OLED screen.
  if (Math.hypot(dx, dy) > 14 || !screenEl.value) return
  showRipple(event.clientX, event.clientY)

  if (quickOpen.value) {
    quickOpen.value = false
    return
  }

  const box = screenEl.value.getBoundingClientRect()
  const rx = (event.clientX - box.left) / box.width
  const ry = (event.clientY - box.top) / box.height

  if (mode.value !== 'home') {
    // Top-left back area or bottom-bar B Back returns to Home.
    if ((rx < 0.25 && ry < 0.16) || ry > 0.86) {
      goBack('b')
    } else if (mode.value === 'details' && rx > 0.78 && ry < 0.16) {
      goBack('b')
    }
    return
  }

  // On Home screen:
  // Left/right edge strips cycle themes; bottom-middle Search hint opens OSK; center opens Game Details.
  if (rx < 0.14 && ry > 0.15 && ry < 0.85) {
    stepPrev('dpad-left')
  } else if (rx > 0.86 && ry > 0.15 && ry < 0.85) {
    stepNext('dpad-right')
  } else if (ry > 0.85 && rx >= 0.24 && rx <= 0.45) {
    openMode('osk', 'y')
  } else {
    openMode('details', 'a')
  }
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'ArrowRight') stepNext('dpad-right')
  else if (event.key === 'ArrowLeft') stepPrev('dpad-left')
  else if (event.key === 'y' || event.key === 'Y' || event.key === '/') openMode('osk', 'y')
  else if (event.key === 'Enter' || event.key === 'a' || event.key === 'A') openMode('details', 'a')
  else if (event.key === 'Escape' || event.key === 'Backspace' || event.key === 'b' || event.key === 'B') goBack('b')
  else if (event.key === 'm' || event.key === 'M') toggleQuickAccess('quick')
  else return
  event.preventDefault()
}

/** Event-driven Gamepad API: only active when a physical gamepad is connected AND visible. */
function stopGamepadLoop() {
  if (gamepadRaf !== undefined) {
    cancelAnimationFrame(gamepadRaf)
    gamepadRaf = undefined
  }
}

function pollGamepad() {
  if (!inView || connectedPads <= 0) {
    stopGamepadLoop()
    return
  }
  const pads = navigator.getGamepads ? navigator.getGamepads() : []
  const pad = pads.find((p): p is Gamepad => Boolean(p && p.connected))
  if (pad) {
    const cur = pad.buttons.map((b) => b.pressed)
    const edge = (i: number) => Boolean(cur[i] && !lastPadButtons[i])
    if (edge(4) || edge(14)) stepPrev(edge(4) ? 'l1' : 'dpad-left')
    else if (edge(5) || edge(15)) stepNext(edge(5) ? 'r1' : 'dpad-right')
    else if (edge(3)) openMode('osk', 'y')
    else if (edge(0) || edge(2)) openMode('details', edge(0) ? 'a' : 'x')
    else if (edge(1)) goBack('b')
    else if (edge(9)) toggleQuickAccess('quick')
    lastPadButtons = cur
  }
  gamepadRaf = requestAnimationFrame(pollGamepad)
}

function syncGamepadLoop() {
  if (inView && connectedPads > 0 && gamepadRaf === undefined) {
    gamepadRaf = requestAnimationFrame(pollGamepad)
  } else if (!inView || connectedPads <= 0) {
    stopGamepadLoop()
  }
}

function onGamepadConnected() {
  connectedPads++
  syncGamepadLoop()
}

function onGamepadDisconnected() {
  connectedPads = Math.max(0, connectedPads - 1)
  syncGamepadLoop()
}

onMounted(() => {
  reduced = matchMedia('(prefers-reduced-motion: reduce)').matches
  playing.value = !reduced
  window.addEventListener('gamepadconnected', onGamepadConnected)
  window.addEventListener('gamepaddisconnected', onGamepadDisconnected)
  if (navigator.getGamepads) {
    connectedPads = navigator.getGamepads().filter((p) => p?.connected).length
  }
  if (!stage.value || !('IntersectionObserver' in window)) return
  observer = new IntersectionObserver(
    ([entry]) => {
      inView = !!entry?.isIntersecting
      schedule()
      syncGamepadLoop()
    },
    { threshold: 0.3 },
  )
  observer.observe(stage.value)
})

onBeforeUnmount(() => {
  observer?.disconnect()
  stopGamepadLoop()
  window.removeEventListener('gamepadconnected', onGamepadConnected)
  window.removeEventListener('gamepaddisconnected', onGamepadDisconnected)
  window.clearTimeout(timer)
  window.clearTimeout(pressTimer)
  window.clearTimeout(rippleTimer)
})
</script>

<template>
  <div class="flex flex-col items-center gap-7">
    <figure
      ref="stage"
      class="stage"
      :style="{ '--accent': activeAccent }"
      @pointermove="onPointerMove"
      @pointerenter="hold(true)"
      @pointerleave="hold(false)"
      @focusin="hold(true)"
      @focusout="hold(false)"
    >
      <div class="aura" aria-hidden="true"></div>

      <div class="device" :style="{ transform: `rotateX(${tilt.x}deg) rotateY(${tilt.y}deg)` }">
        <!-- Top shoulders & hardware vents -->
        <button
          type="button"
          class="bumper left"
          :class="{ 'is-pressed': pressed === 'l1' }"
          :aria-label="labels.previous"
          title="L1 · Previous theme"
          @click="stepPrev('l1')"
        >
          <span>L1</span>
        </button>

        <div class="top-hardware" aria-hidden="true">
          <span class="vol-rocker"></span>
          <span class="vent-grille">
            <i v-for="n in 8" :key="n"></i>
          </span>
          <span class="power-btn"></span>
          <span class="status-led"></span>
        </div>

        <button
          type="button"
          class="bumper right"
          :class="{ 'is-pressed': pressed === 'r1' }"
          :aria-label="labels.next"
          title="R1 · Next theme"
          @click="stepNext('r1')"
        >
          <span>R1</span>
        </button>

        <!-- Sculpted Steam Deck OLED chassis -->
        <div class="chassis">
          <!-- Left control deck -->
          <div class="deck deck-left">
            <div class="deck-top-row">
              <!-- Sculpted clickable 4-way D-pad -->
              <div class="dpad" role="group" aria-label="D-pad">
                <button
                  type="button"
                  class="dpad-arm up"
                  :class="{ 'is-pressed': pressed === 'dpad-up' }"
                  aria-label="D-pad Up"
                  @click="openMode('home', 'dpad-up')"
                ></button>
                <button
                  type="button"
                  class="dpad-arm down"
                  :class="{ 'is-pressed': pressed === 'dpad-down' }"
                  aria-label="D-pad Down"
                  @click="openMode('details', 'dpad-down')"
                ></button>
                <button
                  type="button"
                  class="dpad-arm left"
                  :class="{ 'is-pressed': pressed === 'dpad-left' }"
                  :aria-label="labels.previous"
                  title="Previous theme"
                  @click="stepPrev('dpad-left')"
                ></button>
                <button
                  type="button"
                  class="dpad-arm right"
                  :class="{ 'is-pressed': pressed === 'dpad-right' }"
                  :aria-label="labels.next"
                  title="Next theme"
                  @click="stepNext('dpad-right')"
                ></button>
                <span class="dpad-center" aria-hidden="true"></span>
              </div>

              <!-- Left recessed OLED analog stick -->
              <button
                type="button"
                class="stick-well"
                :aria-label="labels.previous"
                title="Left stick · Previous theme"
                @click="stepPrev('dpad-left')"
              >
                <span
                  class="stick-cap"
                  :style="{ transform: `translate(${stickBias.x * 16}%, ${stickBias.y * 16}%)` }"
                >
                  <span class="stick-ring"></span>
                </span>
              </button>
            </div>

            <!-- Left square haptic trackpad -->
            <button
              type="button"
              class="trackpad"
              :class="{ down: pressed === 'pad-left' }"
              :aria-label="labels.previous"
              title="Left trackpad · Previous theme"
              @click="stepPrev('pad-left')"
            >
              <span class="trackpad-sheen" aria-hidden="true"></span>
            </button>

            <!-- Bottom left pill (Irori Home) -->
            <div class="deck-bottom-row left-align">
              <button
                type="button"
                class="sys-pill"
                :class="{ down: pressed === 'home', active: mode === 'home' && !quickOpen }"
                :aria-label="labels.modes.home"
                title="Home"
                @click="openMode('home', 'home')"
              >
                <span class="sys-glyph">IRORI</span>
              </button>
            </div>
          </div>

          <!-- Center OLED glass bezel & touchscreen -->
          <div class="screen-column">
            <div class="bezel" tabindex="0" :aria-label="labels.list" @keydown="onKey">
              <div
                ref="screenEl"
                class="screen"
                @pointerdown="onScreenPointerDown"
                @pointerup="onScreenPointerUp"
              >
                <!-- 7 Big Picture Theme frames -->
                <img
                  v-for="(shot, i) in shots"
                  :key="shot.stem"
                  :src="`/screenshots/bigpicture/${shot.stem}.webp`"
                  :srcset="`/screenshots/bigpicture/${shot.stem}.webp 1280w, /screenshots/bigpicture/${shot.stem}@2x.webp 2560w`"
                  sizes="(min-width: 1280px) 820px, 72vw"
                  :alt="mode === 'home' && i === index ? `Irori Big Picture: ${describe(shot)}` : ''"
                  :aria-hidden="mode !== 'home' || i !== index"
                  width="1280"
                  height="800"
                  :loading="i === 0 ? 'eager' : 'lazy'"
                  decoding="async"
                  draggable="false"
                  class="frame"
                  :class="{ on: mode === 'home' && i === index }"
                />

                <!-- Interactive Game Details screen (A / X or tap center) -->
                <img
                  src="/screenshots/bigpicture/details.webp"
                  srcset="/screenshots/bigpicture/details.webp 1280w, /screenshots/bigpicture/details@2x.webp 2560w"
                  sizes="(min-width: 1280px) 820px, 72vw"
                  :alt="mode === 'details' ? `Irori Big Picture: ${labels.modes.details}` : ''"
                  :aria-hidden="mode !== 'details'"
                  width="1280"
                  height="800"
                  loading="lazy"
                  decoding="async"
                  draggable="false"
                  class="frame"
                  :class="{ on: mode === 'details' }"
                />

                <!-- Interactive Controller Virtual Keyboard OSK screen (Y) -->
                <img
                  src="/screenshots/bigpicture/osk.webp"
                  srcset="/screenshots/bigpicture/osk.webp 1280w, /screenshots/bigpicture/osk@2x.webp 2560w"
                  sizes="(min-width: 1280px) 820px, 72vw"
                  :alt="mode === 'osk' ? `Irori Big Picture: ${labels.modes.osk}` : ''"
                  :aria-hidden="mode !== 'osk'"
                  width="1280"
                  height="800"
                  loading="lazy"
                  decoding="async"
                  draggable="false"
                  class="frame"
                  :class="{ on: mode === 'osk' }"
                />

                <!-- Subtle hover touchscreen dock for direct mouse/touch navigation -->
                <div class="touch-hud" :class="{ visible: mode !== 'home' && !quickOpen }" @pointerdown.stop @pointerup.stop>
                  <button
                    v-if="mode !== 'home'"
                    type="button"
                    class="hud-pill is-back"
                    @click="goBack('b')"
                  >
                    ← {{ labels.modes.back }}
                  </button>
                  <div v-else class="hud-group">
                    <button type="button" class="hud-pill" @click="openMode('details', 'a')">
                      <span class="dot-a">A</span> {{ labels.modes.details }}
                    </button>
                    <button type="button" class="hud-pill" @click="openMode('osk', 'y')">
                      <span class="dot-y">Y</span> {{ labels.modes.osk }}
                    </button>
                  </div>
                </div>

                <!-- SteamOS-style Quick Access translucent slide-in drawer (...) -->
                <div
                  class="quick-drawer"
                  :class="{ open: quickOpen }"
                  :aria-hidden="!quickOpen"
                  @pointerdown.stop
                  @pointerup.stop
                >
                  <div class="qa-head">
                    <span>{{ labels.modes.quickAccess }}</span>
                    <button type="button" class="qa-close" aria-label="Close quick access" @click="quickOpen = false">×</button>
                  </div>
                  <div class="qa-section">
                    <button type="button" class="qa-btn" :class="{ active: mode === 'home' }" @click="openMode('home', 'home')">
                      {{ labels.modes.home }}
                    </button>
                    <button type="button" class="qa-btn" :class="{ active: mode === 'details' }" @click="openMode('details', 'a')">
                      {{ labels.modes.details }}
                    </button>
                    <button type="button" class="qa-btn" :class="{ active: mode === 'osk' }" @click="openMode('osk', 'y')">
                      {{ labels.modes.osk }}
                    </button>
                  </div>
                  <div class="qa-divider"></div>
                  <div class="qa-themes">
                    <button
                      v-for="(shot, i) in shots"
                      :key="shot.stem"
                      type="button"
                      class="qa-theme"
                      :class="{ active: mode === 'home' && i === index }"
                      @click="choose(i)"
                    >
                      <span class="qa-dot" :style="{ background: shot.accent }"></span>
                      <span>{{ shot.theme }}</span>
                    </button>
                  </div>
                </div>

                <!-- Capacitive touch ripple -->
                <span
                  v-if="ripple"
                  :key="ripple.id"
                  class="touch-ripple"
                  :style="{ left: `${ripple.x}%`, top: `${ripple.y}%` }"
                  aria-hidden="true"
                ></span>

                <span class="glass" aria-hidden="true"></span>
              </div>
            </div>

            <!-- Dual stereo speaker grilles under the OLED glass -->
            <div class="speakers" aria-hidden="true">
              <span class="speaker-slit"><i></i><i></i><i></i><i></i></span>
              <span class="speaker-slit"><i></i><i></i><i></i><i></i></span>
            </div>
          </div>

          <!-- Right control deck -->
          <div class="deck deck-right">
            <div class="deck-top-row">
              <!-- Right recessed OLED analog stick -->
              <button
                type="button"
                class="stick-well"
                :aria-label="labels.next"
                title="Right stick · Next theme"
                @click="stepNext('dpad-right')"
              >
                <span
                  class="stick-cap"
                  :style="{ transform: `translate(${stickBias.x * 16}%, ${stickBias.y * 16}%)` }"
                >
                  <span class="stick-ring"></span>
                </span>
              </button>

              <!-- Sculpted clickable A/B/X/Y diamond -->
              <div class="face" role="group" aria-label="Action buttons">
                <button
                  type="button"
                  class="face-btn y"
                  :class="{ down: pressed === 'y', active: mode === 'osk' }"
                  :aria-label="labels.modes.osk"
                  title="Y · Controller keyboard (OSK)"
                  @click="openMode('osk', 'y')"
                >
                  Y
                </button>
                <button
                  type="button"
                  class="face-btn x"
                  :class="{ down: pressed === 'x' }"
                  :aria-label="labels.modes.details"
                  title="X · Open game details"
                  @click="openMode('details', 'x')"
                >
                  X
                </button>
                <button
                  type="button"
                  class="face-btn b"
                  :class="{ down: pressed === 'b' }"
                  :aria-label="labels.modes.back"
                  title="B · Back"
                  @click="goBack('b')"
                >
                  B
                </button>
                <button
                  type="button"
                  class="face-btn a"
                  :class="{ down: pressed === 'a', active: mode === 'details' }"
                  :aria-label="labels.modes.details"
                  title="A · Game details"
                  @click="openMode('details', 'a')"
                >
                  A
                </button>
              </div>
            </div>

            <!-- Right square haptic trackpad -->
            <button
              type="button"
              class="trackpad"
              :class="{ down: pressed === 'pad-right' }"
              :aria-label="labels.next"
              title="Right trackpad · Next theme"
              @click="stepNext('pad-right')"
            >
              <span class="trackpad-sheen" aria-hidden="true"></span>
            </button>

            <!-- Bottom right pill (Quick Access ...) -->
            <div class="deck-bottom-row right-align">
              <button
                type="button"
                class="sys-pill"
                :class="{ down: pressed === 'quick', active: quickOpen }"
                :aria-label="labels.modes.quickAccess"
                :aria-pressed="quickOpen"
                title="Quick access menu"
                @click="toggleQuickAccess('quick')"
              >
                <span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>
              </button>
            </div>
          </div>
        </div>
      </div>
      <figcaption class="sr-only" aria-live="polite">{{ liveStatus }}</figcaption>
    </figure>

    <!-- Interactive controls hint + 7 theme switcher chips -->
    <div class="flex w-full max-w-6xl flex-col items-center gap-4">
      <p class="text-center font-mono text-xs text-smoke">{{ labels.hint }}</p>
      <ul class="flex flex-wrap justify-center gap-1.5" :aria-label="labels.list">
        <li v-for="(shot, i) in shots" :key="shot.stem">
          <button
            type="button"
            class="chip"
            :class="{ on: mode === 'home' && i === index, timed: mode === 'home' && i === index && playing && !quickOpen }"
            :style="{ '--chip': shot.accent, '--dwell': `${DWELL_MS}ms` }"
            :aria-pressed="mode === 'home' && i === index"
            @click="choose(i)"
          >
            <span class="dot" aria-hidden="true"></span>
            <span class="font-medium text-paper">{{ shot.theme }}</span>
            <span class="text-smoke">{{ shot.layout }}</span>
            <span class="bar" aria-hidden="true"></span>
          </button>
        </li>
      </ul>
      <div class="flex flex-wrap items-center justify-center gap-4 text-sm">
        <button type="button" class="link" @click="openMode('details', 'a')">
          {{ mode === 'details' ? labels.modes.back : labels.modes.details }}
        </button>
        <span class="text-grain" aria-hidden="true">·</span>
        <button type="button" class="link" @click="openMode('osk', 'y')">
          {{ mode === 'osk' ? labels.modes.back : labels.modes.osk }}
        </button>
        <span class="text-grain" aria-hidden="true">·</span>
        <button type="button" class="link" @click="togglePlay">
          {{ playing ? labels.pause : labels.play }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.stage {
  position: relative;
  width: min(100%, 72rem);
  margin: 0;
  container-type: inline-size;
  perspective: 1800px;
}

/* OLED screen ambient aura bleeding behind the dark matte shell. */
.aura {
  position: absolute;
  inset: 4% 10% -6%;
  border-radius: 50%;
  background: radial-gradient(closest-side, color-mix(in oklab, var(--accent) 62%, transparent), transparent);
  filter: blur(64px);
  opacity: 0.58;
  transition: background 850ms var(--ease-out);
  pointer-events: none;
}

.device {
  position: relative;
  transform-style: preserve-3d;
  transition: transform 420ms var(--ease-out);
  padding-top: 2.75cqw;
}

/* Top vents, volume rocker & OLED orange power button. */
.top-hardware {
  position: absolute;
  top: 1.55cqw;
  left: 27%;
  right: 27%;
  height: 1.3cqw;
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  padding: 0 2cqw;
  pointer-events: none;
}
.vol-rocker {
  width: 5.5cqw;
  height: 0.65cqw;
  border-radius: 0.35cqw 0.35cqw 0 0;
  background: linear-gradient(180deg, #3c3a48, #1c1b23);
  box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.16);
}
.vent-grille {
  display: flex;
  gap: 0.45cqw;
  height: 0.55cqw;
  align-items: flex-end;
}
.vent-grille i {
  display: block;
  width: 0.6cqw;
  height: 0.4cqw;
  border-radius: 0.15cqw 0.15cqw 0 0;
  background: #0d0c12;
  box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.08);
}
.power-btn {
  width: 2.2cqw;
  height: 0.65cqw;
  border-radius: 0.35cqw 0.35cqw 0 0;
  background: linear-gradient(180deg, #ff8c52, #e04f12);
  box-shadow: 0 0 0.85cqw rgb(255 107 44 / 0.65);
}
.status-led {
  width: 0.52cqw;
  height: 0.52cqw;
  border-radius: 50%;
  background: var(--accent);
  box-shadow: 0 0 0.9cqw var(--accent);
  margin-bottom: 0.2cqw;
}

/* Contoured L1 / R1 triggers. */
.bumper {
  position: absolute;
  top: 0.35cqw;
  width: 16.5%;
  height: 4.3cqw;
  border: none;
  border-radius: 3.4cqw 3.4cqw 0.8cqw 0.8cqw;
  background: linear-gradient(180deg, #383644 0%, #201f29 52%, #13121a 100%);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.18),
    inset 0 -1px 0 rgb(0 0 0 / 0.6),
    0 -2px 10px -4px rgb(0 0 0 / 0.5);
  color: rgb(236 233 242 / 0.65);
  font: 600 0.95cqw/1 var(--font-code);
  letter-spacing: 0.06em;
  cursor: pointer;
  transition: transform 140ms var(--ease-out), background 140ms, color 140ms, box-shadow 140ms;
}
.bumper span {
  position: absolute;
  top: 0.68cqw;
}
.bumper.left {
  left: 6.5%;
}
.bumper.left span {
  left: 2.2cqw;
}
.bumper.right {
  right: 6.5%;
}
.bumper.right span {
  right: 2.2cqw;
}
.bumper:hover,
.bumper:focus-visible {
  transform: translateY(-0.28cqw);
  color: var(--paper);
}
.bumper.is-pressed {
  transform: translateY(0.3cqw);
  background: linear-gradient(180deg, var(--ember), var(--flame));
  color: var(--flame-ink);
  box-shadow: 0 0 1.4cqw color-mix(in oklab, var(--flame) 65%, transparent);
}
.bumper:focus-visible {
  outline: 2px solid var(--ember);
  outline-offset: 2px;
}

/* Sculpted matte obsidian Steam Deck OLED body. */
.chassis {
  position: relative;
  display: grid;
  grid-template-columns: 20.5% minmax(0, 1fr) 20.5%;
  align-items: stretch;
  gap: 1.3cqw;
  padding: 1.65cqw 1.85cqw 1.5cqw;
  border-radius: 4.8cqw / 8.5cqw;
  background:
    radial-gradient(90% 45% at 50% 0%, rgb(255 255 255 / 0.08), transparent 60%),
    radial-gradient(28% 100% at 0% 55%, rgb(255 255 255 / 0.04), transparent 70%),
    radial-gradient(28% 100% at 100% 55%, rgb(255 255 255 / 0.04), transparent 70%),
    linear-gradient(180deg, #212028 0%, #15141b 45%, #0e0d13 100%);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.14),
    inset 0 -2px 0 rgb(0 0 0 / 0.75),
    inset 0 0 0 1px color-mix(in oklab, var(--accent) 16%, rgb(255 255 255 / 0.05)),
    0 55px 95px -42px rgb(0 0 0 / 0.85),
    0 24px 44px -26px rgb(0 0 0 / 0.7);
  transition: box-shadow 700ms var(--ease-out);
}

/* Subtle hearth reflection across the bottom edge of the chassis. */
.chassis::after {
  content: '';
  position: absolute;
  inset: auto 22% -0.35cqw;
  height: 0.7cqw;
  border-radius: 999px;
  background: linear-gradient(90deg, transparent, color-mix(in oklab, var(--accent) 80%, var(--flame)), transparent);
  opacity: 0.5;
  filter: blur(0.45cqw);
  pointer-events: none;
}

/* Ergonomic side decks. */
.deck {
  position: relative;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  gap: 1.4cqw;
  padding: 1.2cqw 0.5cqw 0.8cqw;
  border-radius: 3.4cqw / 7cqw;
  background: linear-gradient(180deg, rgb(255 255 255 / 0.025), rgb(0 0 0 / 0.18));
  box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.04);
}

.deck-top-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.8cqw;
  padding: 0 0.35cqw;
}

/* Sculpted clickable D-pad. */
.dpad {
  position: relative;
  width: 6.4cqw;
  aspect-ratio: 1;
  flex: none;
}
.dpad-arm {
  position: absolute;
  border: none;
  padding: 0;
  cursor: pointer;
  background: linear-gradient(180deg, #2b2a34, #14131a);
  box-shadow: inset 0 1px 0 rgb(255 255 255 / 0.12), 0 0.28cqw 0.55cqw rgb(0 0 0 / 0.65);
  transition: background 140ms, transform 140ms, box-shadow 140ms;
}
.dpad-arm:hover {
  background: linear-gradient(180deg, #393746, #1d1c26);
}
.dpad-arm.up,
.dpad-arm.down {
  left: 33%;
  width: 34%;
  height: 38%;
}
.dpad-arm.up {
  top: 0;
  border-radius: 0.45cqw 0.45cqw 0.1cqw 0.1cqw;
}
.dpad-arm.down {
  bottom: 0;
  border-radius: 0.1cqw 0.1cqw 0.45cqw 0.45cqw;
}
.dpad-arm.left,
.dpad-arm.right {
  top: 33%;
  height: 34%;
  width: 38%;
}
.dpad-arm.left {
  left: 0;
  border-radius: 0.45cqw 0.1cqw 0.1cqw 0.45cqw;
}
.dpad-arm.right {
  right: 0;
  border-radius: 0.1cqw 0.45cqw 0.45cqw 0.1cqw;
}
.dpad-center {
  position: absolute;
  inset: 31%;
  border-radius: 0.2cqw;
  background: radial-gradient(circle, #181720, #23222b);
  pointer-events: none;
}
.dpad-arm.is-pressed {
  background: linear-gradient(180deg, var(--ember), var(--flame));
  box-shadow: 0 0 1.2cqw var(--flame);
  transform: scale(0.93);
}
.dpad-arm:focus-visible {
  outline: 2px solid var(--ember);
  outline-offset: 1px;
  z-index: 2;
}

/* Recessed OLED analog thumbsticks with concave cap + orange stem ring. */
.stick-well {
  display: grid;
  place-items: center;
  width: 6.2cqw;
  aspect-ratio: 1;
  padding: 0;
  border: none;
  border-radius: 50%;
  cursor: pointer;
  background: radial-gradient(circle at 50% 42%, #0a090e 0%, #191821 72%, #2b2a36 100%);
  box-shadow:
    inset 0 0.4cqw 0.9cqw rgb(0 0 0 / 0.85),
    inset 0 -1px 0 rgb(255 255 255 / 0.08),
    0 1px 0 rgb(255 255 255 / 0.05);
}
.stick-cap {
  display: grid;
  place-items: center;
  width: 72%;
  aspect-ratio: 1;
  border-radius: 50%;
  background:
    radial-gradient(circle at 42% 32%, #444252, #23222c 58%, #15141b 100%);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.14),
    inset 0 -0.25cqw 0.45cqw rgb(0 0 0 / 0.65),
    0 0.35cqw 0.8cqw rgb(0 0 0 / 0.75),
    0 0 0 0.14cqw rgb(255 107 44 / 0.45);
  transition: transform 180ms var(--ease-out), box-shadow 180ms;
}
.stick-well:hover .stick-cap {
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.2),
    inset 0 -0.25cqw 0.45cqw rgb(0 0 0 / 0.65),
    0 0.35cqw 0.8cqw rgb(0 0 0 / 0.75),
    0 0 0 0.18cqw var(--flame);
}
.stick-ring {
  width: 62%;
  aspect-ratio: 1;
  border-radius: 50%;
  background: radial-gradient(circle at 55% 60%, #2d2c38, #191820);
  box-shadow: inset 0 1px 3px rgb(0 0 0 / 0.7);
}
.stick-well:focus-visible {
  outline: 2px solid var(--ember);
  outline-offset: 2px;
}

/* Sculpted glossy A/B/X/Y buttons. */
.face {
  position: relative;
  width: 7cqw;
  aspect-ratio: 1;
  flex: none;
}
.face-btn {
  position: absolute;
  display: grid;
  place-items: center;
  width: 34%;
  aspect-ratio: 1;
  padding: 0;
  border: none;
  border-radius: 50%;
  cursor: pointer;
  font: 700 1.02cqw/1 var(--font-code);
  background: radial-gradient(circle at 38% 30%, #3a3848 0%, #1c1b24 62%, #111017 100%);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.18),
    0 0.3cqw 0.65cqw rgb(0 0 0 / 0.75);
  transition: transform 130ms var(--ease-out), box-shadow 130ms, background 130ms, color 130ms;
}
.face-btn.y {
  top: 0;
  left: 33%;
  color: #facc15;
}
.face-btn.x {
  top: 33%;
  left: 0;
  color: #60a5fa;
}
.face-btn.b {
  top: 33%;
  right: 0;
  color: #f87171;
}
.face-btn.a {
  bottom: 0;
  left: 33%;
  color: #4ade80;
}
.face-btn:hover {
  transform: translateY(-0.12cqw);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.25),
    0 0.4cqw 0.8cqw rgb(0 0 0 / 0.85),
    0 0 0.9cqw currentColor;
}
.face-btn.active {
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.25),
    0 0 1.1cqw currentColor;
}
.face-btn.down {
  transform: scale(0.9);
  color: var(--flame-ink);
  background: radial-gradient(circle at 45% 35%, var(--ember), var(--flame));
  box-shadow: 0 0 1.4cqw var(--flame);
}
.face-btn:focus-visible {
  outline: 2px solid var(--ember);
  outline-offset: 1px;
  z-index: 2;
}

/* Steam Deck OLED square haptic trackpads. */
.trackpad {
  position: relative;
  align-self: center;
  width: 6.4cqw;
  aspect-ratio: 1;
  padding: 0;
  border: none;
  border-radius: 1cqw;
  cursor: pointer;
  overflow: hidden;
  background:
    radial-gradient(circle at 50% 50%, #1c1b23 0%, #121118 100%);
  box-shadow:
    inset 0 0.25cqw 0.6cqw rgb(0 0 0 / 0.85),
    inset 0 0 0 1px rgb(255 255 255 / 0.06),
    0 1px 0 rgb(255 255 255 / 0.05);
  transition: transform 130ms, box-shadow 130ms;
}
.trackpad-sheen {
  position: absolute;
  inset: 0;
  background: linear-gradient(135deg, rgb(255 255 255 / 0.06) 0%, transparent 45%, rgb(255 255 255 / 0.02) 100%);
  pointer-events: none;
}
.trackpad:hover {
  box-shadow:
    inset 0 0.25cqw 0.6cqw rgb(0 0 0 / 0.8),
    inset 0 0 0 1px color-mix(in oklab, var(--accent) 45%, rgb(255 255 255 / 0.12));
}
.trackpad.down {
  transform: scale(0.96);
  box-shadow:
    inset 0 0.35cqw 0.8cqw rgb(0 0 0 / 0.9),
    inset 0 0 0 1px var(--flame);
}
.trackpad:focus-visible {
  outline: 2px solid var(--ember);
  outline-offset: 2px;
}

/* System pill buttons (IRORI Home & Quick Access ...). */
.deck-bottom-row {
  display: flex;
  padding: 0 0.5cqw;
}
.deck-bottom-row.left-align {
  justify-content: flex-end;
}
.deck-bottom-row.right-align {
  justify-content: flex-start;
}
.sys-pill {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 1.9cqw;
  min-width: 4.4cqw;
  padding: 0 0.7cqw;
  border: none;
  border-radius: 999px;
  cursor: pointer;
  background: linear-gradient(180deg, #272631, #131219);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.12),
    0 0.2cqw 0.45cqw rgb(0 0 0 / 0.65);
  color: rgb(236 233 242 / 0.68);
  transition: transform 130ms, color 130ms, box-shadow 130ms, background 130ms;
}
.sys-pill:hover {
  color: var(--paper);
}
.sys-pill.active {
  color: var(--paper);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 0.18),
    0 0 0 1px color-mix(in oklab, var(--accent) 65%, transparent);
}
.sys-pill.down {
  transform: scale(0.93);
  background: linear-gradient(180deg, var(--ember), var(--flame));
  color: var(--flame-ink);
}
.sys-glyph {
  font: 700 0.72cqw/1 var(--font-code);
  letter-spacing: 0.12em;
}
.dots {
  display: inline-flex;
  gap: 0.35cqw;
}
.dots i {
  width: 0.36cqw;
  height: 0.36cqw;
  border-radius: 50%;
  background: currentColor;
}

/* Center OLED glass bezel & speaker slits. */
.screen-column {
  display: flex;
  flex-direction: column;
  gap: 0.75cqw;
  min-width: 0;
}
.bezel {
  position: relative;
  padding: 0.9cqw;
  border-radius: 1.55cqw;
  background: #050507;
  box-shadow:
    inset 0 0 0 1px rgb(255 255 255 / 0.08),
    inset 0 3px 10px rgb(0 0 0 / 0.9),
    0 1px 0 rgb(255 255 255 / 0.05);
  outline: none;
}
.bezel:focus-visible {
  box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.08), 0 0 0 3px var(--ember);
}

.screen {
  position: relative;
  aspect-ratio: 16 / 10;
  overflow: hidden;
  border-radius: 0.75cqw;
  background: #000;
  cursor: pointer;
  touch-action: pan-y;
  user-select: none;
}

.frame {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  opacity: 0;
  transform: scale(1.015);
  transition: opacity 420ms var(--ease-out), transform 700ms var(--ease-out);
  pointer-events: none;
}
.frame.on {
  opacity: 1;
  transform: none;
}

/* Subtle OLED anti-reflective glass sheen. */
.glass {
  position: absolute;
  inset: 0;
  pointer-events: none;
  background: linear-gradient(118deg, rgb(255 255 255 / 0.085) 0%, rgb(255 255 255 / 0.025) 20%, transparent 36%);
}

/* Floating on-screen touchscreen dock (visible on hover or sub-views). */
.touch-hud {
  position: absolute;
  top: 2.2%;
  right: 2.2%;
  z-index: 4;
  opacity: 0;
  transform: translateY(-4px);
  transition: opacity 220ms var(--ease-out), transform 220ms var(--ease-out);
}
.screen:hover .touch-hud,
.screen:focus-within .touch-hud,
.touch-hud.visible {
  opacity: 1;
  transform: none;
}
.hud-group {
  display: flex;
  gap: 0.45cqw;
}
.hud-pill {
  display: inline-flex;
  align-items: center;
  gap: 0.4cqw;
  padding: 0.42cqw 0.85cqw;
  border: 1px solid rgb(255 255 255 / 0.16);
  border-radius: 999px;
  background: rgb(11 10 16 / 0.78);
  backdrop-filter: blur(10px);
  color: #f4f2f8;
  font: 600 0.9cqw/1 var(--font-sans);
  cursor: pointer;
  transition: background 150ms, border-color 150ms, transform 150ms;
}
.hud-pill:hover {
  background: rgb(26 24 36 / 0.92);
  border-color: var(--accent);
  transform: translateY(-1px);
}
.hud-pill.is-back {
  border-color: color-mix(in oklab, var(--flame) 65%, rgb(255 255 255 / 0.2));
}
.dot-a,
.dot-y {
  display: grid;
  place-items: center;
  width: 1.2cqw;
  height: 1.2cqw;
  border-radius: 50%;
  font: 700 0.72cqw/1 var(--font-code);
  color: #0b0a0f;
}
.dot-a {
  background: #4ade80;
}
.dot-y {
  background: #facc15;
}

/* SteamOS-style Quick Access translucent slide-in drawer. */
.quick-drawer {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: 34%;
  z-index: 6;
  display: flex;
  flex-direction: column;
  gap: 0.7cqw;
  padding: 1.2cqw;
  background: rgb(12 11 18 / 0.88);
  backdrop-filter: blur(16px);
  border-left: 1px solid rgb(255 255 255 / 0.12);
  transform: translateX(102%);
  transition: transform 280ms var(--ease-out);
  color: #f4f2f8;
}
.quick-drawer.open {
  transform: translateX(0);
}
.qa-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font: 700 1cqw/1 var(--font-display);
}
.qa-close {
  border: none;
  background: transparent;
  color: rgb(255 255 255 / 0.7);
  font-size: 1.4cqw;
  line-height: 1;
  cursor: pointer;
  padding: 0 0.2cqw;
}
.qa-close:hover {
  color: #fff;
}
.qa-section,
.qa-themes {
  display: flex;
  flex-direction: column;
  gap: 0.32cqw;
}
.qa-btn,
.qa-theme {
  display: flex;
  align-items: center;
  gap: 0.55cqw;
  width: 100%;
  padding: 0.45cqw 0.7cqw;
  border: 1px solid transparent;
  border-radius: 0.55cqw;
  background: rgb(255 255 255 / 0.05);
  color: rgb(244 242 248 / 0.85);
  font: 500 0.88cqw/1.15 var(--font-sans);
  text-align: left;
  cursor: pointer;
  transition: background 140ms, border-color 140ms;
}
.qa-btn:hover,
.qa-theme:hover {
  background: rgb(255 255 255 / 0.12);
}
.qa-btn.active,
.qa-theme.active {
  background: color-mix(in oklab, var(--accent) 22%, rgb(255 255 255 / 0.06));
  border-color: color-mix(in oklab, var(--accent) 70%, transparent);
  color: #fff;
}
.qa-divider {
  height: 1px;
  background: rgb(255 255 255 / 0.1);
}
.qa-dot {
  width: 0.6cqw;
  height: 0.6cqw;
  border-radius: 50%;
  flex: none;
}

/* Capacitive touch ripple. */
.touch-ripple {
  position: absolute;
  width: 5cqw;
  height: 5cqw;
  margin-left: -2.5cqw;
  margin-top: -2.5cqw;
  border-radius: 50%;
  border: 2px solid rgb(255 255 255 / 0.8);
  background: color-mix(in oklab, var(--accent) 25%, transparent);
  pointer-events: none;
  z-index: 5;
  animation: touch-ring 500ms var(--ease-out) forwards;
}
@keyframes touch-ring {
  from {
    transform: scale(0.35);
    opacity: 0.95;
  }
  to {
    transform: scale(1.75);
    opacity: 0;
  }
}

/* Stereo speaker grilles below the screen. */
.speakers {
  display: flex;
  justify-content: space-between;
  padding: 0 2.4cqw;
}
.speaker-slit {
  display: flex;
  gap: 0.35cqw;
}
.speaker-slit i {
  display: block;
  width: 0.9cqw;
  height: 0.24cqw;
  border-radius: 999px;
  background: #07070a;
  box-shadow: 0 1px 0 rgb(255 255 255 / 0.06);
}

/* Theme chips below handheld. */
.chip {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 0.5rem;
  overflow: hidden;
  padding: 0.45rem 0.8rem;
  border: 1px solid var(--grain);
  border-radius: 999px;
  background: var(--soot);
  font-size: 0.88rem;
  cursor: pointer;
  transition: border-color 200ms, background 200ms, transform 200ms var(--ease-out);
}
.chip:hover {
  transform: translateY(-1px);
}
.chip.on {
  border-color: color-mix(in oklab, var(--chip) 60%, var(--grain));
  background: color-mix(in oklab, var(--chip) 14%, var(--soot));
}
.chip:focus-visible {
  outline: 3px solid var(--ember);
  outline-offset: 2px;
}
.dot {
  width: 0.55rem;
  aspect-ratio: 1;
  border-radius: 50%;
  background: var(--chip);
  box-shadow: 0 0 0.6rem var(--chip);
}
.bar {
  position: absolute;
  left: 0;
  bottom: 0;
  height: 2px;
  width: 100%;
  background: var(--chip);
  transform-origin: left;
  transform: scaleX(0);
}
.chip.timed .bar {
  animation: dwell var(--dwell) linear forwards;
}
@keyframes dwell {
  to {
    transform: scaleX(1);
  }
}

/* Responsive compaction for small phone widths. */
@container (max-width: 560px) {
  .chassis {
    grid-template-columns: 16.5% minmax(0, 1fr) 16.5%;
    gap: 0.8cqw;
    padding: 1.4cqw 1.2cqw;
  }
  .deck-top-row {
    flex-direction: column;
    gap: 0.9cqw;
  }
  .trackpad {
    display: none;
  }
  .quick-drawer {
    width: 56%;
  }
}

@media (prefers-reduced-motion: reduce) {
  .device,
  .frame,
  .aura,
  .dpad-arm,
  .stick-cap,
  .face-btn,
  .bumper,
  .trackpad,
  .sys-pill,
  .quick-drawer,
  .chip {
    transition: none;
  }
  .frame {
    transform: none;
  }
}

@media (prefers-reduced-motion: no-preference) {
  .status-led {
    animation: breathe 3.2s ease-in-out infinite;
  }
  @keyframes breathe {
    50% {
      opacity: 0.4;
    }
  }
}
</style>
