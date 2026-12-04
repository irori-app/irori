/** Lucide icons by the names content files use (`icon: wine`). */
import {
  BookOpen,
  ChartColumn,
  Cpu,
  Download,
  FolderTree,
  Gamepad2,
  Gauge,
  Joystick,
  Keyboard,
  LifeBuoy,
  Library,
  Link,
  MessageCircleQuestion,
  Newspaper,
  Puzzle,
  Rocket,
  SlidersHorizontal,
  Store,
  Tag,
  Terminal,
  Tv,
  Wine,
} from '@lucide/vue'

export const ICONS = {
  library: Library,
  store: Store,
  gamepad: Gamepad2,
  wine: Wine,
  joystick: Joystick,
  cpu: Cpu,
  newspaper: Newspaper,
  puzzle: Puzzle,
  sliders: SlidersHorizontal,
  tag: Tag,
  tv: Tv,
  chart: ChartColumn,
  download: Download,
  gauge: Gauge,
  rocket: Rocket,
  book: BookOpen,
  keyboard: Keyboard,
  link: Link,
  terminal: Terminal,
  folder: FolderTree,
  help: LifeBuoy,
  faq: MessageCircleQuestion,
}

export function icon(name: string) {
  return ICONS[name as keyof typeof ICONS] ?? BookOpen
}
