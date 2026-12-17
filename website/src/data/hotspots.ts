/**
 * The numbered points on the home page's library screenshot, in percent of its
 * width and height. Their titles and texts are in the dictionaries (`hotspots`),
 * in the same order. To use another screenshot, change `screen` and move the points.
 */
import type { ScreenId } from './site'

export const TOUR: { screen: ScreenId; points: { x: number; y: number }[] } = {
  screen: 'library',
  points: [
    { x: 6.5, y: 15.0 },
    { x: 57.0, y: 2.0 },
    { x: 25.0, y: 24.4 },
    { x: 48.1, y: 24.4 },
    { x: 49.5, y: 56.5 },
    { x: 91.8, y: 24.4 },
    { x: 6.5, y: 96.6 },
  ],
}
