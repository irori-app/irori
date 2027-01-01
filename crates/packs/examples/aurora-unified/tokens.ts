export const PALETTE = {
  background: "#0b1018",
  surface: "#141c2a",
  foreground: "#eef5fc",
  accent: "#4fd1c5",
  highlight: "#7ce8df",
} as const;

export const ORBIT_DEFAULTS = {
  visible: 9,
  follow_selection: true,
  curve: "arc" as const,
  card_width_rem: 9.5,
  card_height_rem: 13.5,
  focus_scale: 1.18,
};
