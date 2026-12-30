// Use conventional proportions when exact. The stored value and the
// increment calculations always use the original floating-point number.
pub(super) fn aspect_label(ratio: f32) -> String {
    [
        (2, 3),
        (3, 4),
        (4, 3),
        (3, 2),
        (1, 1),
        (16, 9),
        (16, 10),
        (21, 9),
        (9, 16),
    ]
    .into_iter()
    .find(|(x, y)| ratio == *x as f32 / *y as f32)
    .map_or_else(|| ratio.to_string(), |(x, y)| format!("{x}:{y}"))
}
