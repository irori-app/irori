/**
 * The numbered points on the home page's library screenshot, in percent of its
 * width and height. Their titles and texts are in the dictionaries (`hotspots`),
 * in the same order. To use another screenshot, change `screen` and move the points.
 */
import type { ScreenId } from './site'

export const TOUR: { screen: ScreenId; points: { x: number; y: number }[] } = {
  screen: 'library',
  points: [
    { x: 12.5, y: 19.4 },
    { x: 63.5, y: 2.6 },
    { x: 67.2, y: 37.0 },
    { x: 56.0, y: 42.7 },
    { x: 58.6, y: 74.0 },
    { x: 82.5, y: 10.5 },
    { x: 17.6, y: 94.2 },
  ],
}
