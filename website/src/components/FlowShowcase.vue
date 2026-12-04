<script setup lang="ts">
/**
 * Interactive workflow showcase for the home page.
 * Switches cleanly between looping 16:9 and ultrawide feature clips inside a
 * consistent 16:9 frame, honors prefers-reduced-motion, and pauses offscreen.
 */
import { ArrowRight, Pause, Play } from '@lucide/vue'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'

export interface FlowItem {
  readonly id: string
  readonly tab: string
  readonly title: string
  readonly caption: string
  readonly href: string
}

const props = defineProps<{
  label: string
  items: readonly FlowItem[]
  pauseLabel: string
  playLabel: string
  readMoreLabel: string
}>()

const activeIndex = ref(0)
const isPaused = ref(false)
const rootEl = ref<HTMLElement | null>(null)
const videoEl = ref<HTMLVideoElement | null>(null)
const tabRefs = ref<HTMLButtonElement[]>([])

let inView = true
let observer: IntersectionObserver | undefined
let motionQuery: MediaQueryList | undefined

const active = computed(() => props.items[activeIndex.value] ?? props.items[0]!)

function syncPlayback() {
  const video = videoEl.value
  if (!video) return
  if (isPaused.value || !inView) {
    video.pause()
  } else {
    video.play().catch(() => {
      // Autoplay may be blocked by browser policy; keep controls consistent.
      isPaused.value = true
    })
  }
}

function selectTab(index: number) {
  if (index < 0 || index >= props.items.length) return
  activeIndex.value = index
}

function togglePlayback() {
  isPaused.value = !isPaused.value
  syncPlayback()
}

function onTabKeydown(event: KeyboardEvent, index: number) {
  const count = props.items.length
  let next = index
  if (event.key === 'ArrowRight') next = (index + 1) % count
  else if (event.key === 'ArrowLeft') next = (index - 1 + count) % count
  else if (event.key === 'Home') next = 0
  else if (event.key === 'End') next = count - 1
  else return

  event.preventDefault()
  selectTab(next)
  nextTick(() => tabRefs.value[next]?.focus())
}

function onMotionChange(event: MediaQueryListEvent) {
  if (event.matches) {
    isPaused.value = true
    syncPlayback()
  }
}

watch(activeIndex, async () => {
  await nextTick()
  syncPlayback()
})

onMounted(() => {
  motionQuery = window.matchMedia('(prefers-reduced-motion: reduce)')
  if (motionQuery.matches) {
    isPaused.value = true
  }
  motionQuery.addEventListener('change', onMotionChange)

  if (rootEl.value && 'IntersectionObserver' in window) {
    observer = new IntersectionObserver(
      ([entry]) => {
        inView = Boolean(entry?.isIntersecting)
        syncPlayback()
      },
      { threshold: 0.2 },
    )
    observer.observe(rootEl.value)
  } else {
    syncPlayback()
  }
})

onBeforeUnmount(() => {
  observer?.disconnect()
  motionQuery?.removeEventListener('change', onMotionChange)
})
</script>

<template>
  <div ref="rootEl" class="flow-showcase flex flex-col gap-6">
    <!-- Tab switcher -->
    <div class="flex flex-wrap items-center justify-between gap-4">
      <div
        role="tablist"
        :aria-label="label"
        class="flow-tablist inline-flex max-w-full flex-wrap gap-1 rounded-full border border-grain bg-hearth p-1"
      >
        <button
          v-for="(item, index) in items"
          :id="`flow-tab-${item.id}`"
          :key="item.id"
          ref="tabRefs"
          type="button"
          role="tab"
          :aria-selected="index === activeIndex"
          :aria-controls="`flow-panel-${item.id}`"
          :tabindex="index === activeIndex ? 0 : -1"
          class="flow-tab rounded-full px-4 py-2 text-[0.93rem] font-medium"
          :class="{ 'is-active': index === activeIndex }"
          @click="selectTab(index)"
          @keydown="onTabKeydown($event, index)"
        >
          {{ item.tab }}
        </button>
      </div>

      <button
        type="button"
        class="flow-control inline-flex items-center gap-2 rounded-full border border-grain bg-ash px-4 py-2 text-sm font-medium text-paper"
        :aria-pressed="isPaused"
        @click="togglePlayback"
      >
        <Play v-if="isPaused" class="size-3.5 shrink-0 text-flame-text" aria-hidden="true" />
        <Pause v-else class="size-3.5 shrink-0 text-flame-text" aria-hidden="true" />
        <span>{{ isPaused ? playLabel : pauseLabel }}</span>
      </button>
    </div>

    <!-- Hearth-framed video panel -->
    <div
      :id="`flow-panel-${active.id}`"
      role="tabpanel"
      :aria-labelledby="`flow-tab-${active.id}`"
      class="flow-frame"
    >
      <div class="relative aspect-video w-full overflow-hidden rounded-[0.9rem] bg-soot">
        <video
          :key="active.id"
          ref="videoEl"
          class="h-full w-full bg-soot object-contain"
          :autoplay="!isPaused"
          loop
          muted
          playsinline
          preload="metadata"
          :poster="`/flows/${active.id}-poster.webp`"
        >
          <source :src="`/flows/${active.id}.webm`" type="video/webm" />
          <source :src="`/flows/${active.id}.mp4`" type="video/mp4" />
        </video>
      </div>
    </div>

    <!-- Caption and feature link -->
    <div class="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between sm:gap-8">
      <div class="flex max-w-2xl flex-col gap-1">
        <h3 class="font-display text-lg font-bold text-paper">{{ active.title }}</h3>
        <p class="text-[0.95rem] leading-relaxed text-smoke">{{ active.caption }}</p>
      </div>
      <a
        :href="active.href"
        class="link inline-flex shrink-0 items-center gap-1 self-start text-[0.95rem] sm:self-auto"
      >
        <span>{{ readMoreLabel }}</span>
        <ArrowRight class="size-4" aria-hidden="true" />
      </a>
    </div>
  </div>
</template>

<style scoped>
.flow-frame {
  padding: clamp(0.35rem, 1vw, 0.75rem);
  border-radius: 1.4rem;
  background: linear-gradient(180deg, color-mix(in oklab, var(--hearth) 70%, var(--wood)), var(--hearth));
  border: 1px solid var(--wood);
  box-shadow:
    0 1px 0 color-mix(in oklab, var(--paper) 10%, transparent) inset,
    0 32px 72px -30px var(--glow),
    0 18px 40px -24px rgb(0 0 0 / 0.45);
}

.flow-tab {
  color: var(--smoke);
  background-color: transparent;
  transition: background-color 180ms var(--ease-out), color 180ms var(--ease-out), box-shadow 180ms var(--ease-out);
}

.flow-tab:hover {
  color: var(--paper);
}

.flow-tab.is-active {
  background-color: var(--ash);
  color: var(--paper);
  box-shadow: 0 1px 2px rgb(0 0 0 / 0.16);
}

.flow-control {
  transition: background-color 180ms var(--ease-out), border-color 180ms var(--ease-out), color 180ms var(--ease-out);
}

.flow-control:hover {
  background-color: var(--hearth);
  border-color: var(--wood);
}

@media (prefers-reduced-motion: reduce) {
  .flow-tab,
  .flow-control {
    transition: none;
  }
}
</style>
