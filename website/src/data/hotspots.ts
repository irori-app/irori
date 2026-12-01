/**
 * The numbered points on the home page's library screenshot, in percent of its
 * width and height. Their titles and texts are in the dictionaries (`hotspots`),
 * in the same order. To use another screenshot, change `screen` and move the points.
 */
import type { ScreenId } from './site'

export const TOUR: { screen: ScreenId; points: { x: number; y: number }[] } = {
  screen: 'library',
  points: [
    { x: 11.8, y: 19.0 },
    { x: 64.0, y: 2.4 },
    { x: 44.2, y: 8.6 },
    { x: 63.6, y: 13.5 },
    { x: 58.5, y: 74.0 },
    { x: 88.4, y: 13.5 },
    { x: 14.2, y: 95.8 },
  ],
}
