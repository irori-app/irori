//! The same bounded, branch-discarding history for both appearance editors.
//! Call once per committed action, not for individual drag events.
pub const STEPS: usize = 100;

pub fn record<T>(past: &mut Vec<T>, future: &mut Vec<T>, before: T) {
    future.clear();
    past.push(before);
    let overflow = past.len().saturating_sub(STEPS);
    past.drain(..overflow);
}

pub fn step<T>(past: &mut Vec<T>, future: &mut Vec<T>, forward: bool, current: T) -> Option<T> {
    let (from, to) = if forward {
        (future, past)
    } else {
        (past, future)
    };
    let target = from.pop()?;
    to.push(current);
    Some(target)
}
