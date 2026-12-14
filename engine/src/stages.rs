//! The time a request spends in each stage of its computation (walks, cycling, driving, the
//! transit scan…), logged with the request (`docs/architecture.md` § Load test), to see where the
//! time goes. Kept per thread: the request's thread records the stages, and the searches it
//! spreads over other threads return their own times for it to record.

use std::cell::RefCell;
use std::time::{Duration, Instant};

thread_local! {
    static STAGES: RefCell<Vec<(&'static str, Duration)>> = const { RefCell::new(Vec::new()) };
}

/// Adds `duration` to the stage `name` of this thread's request.
pub fn record(name: &'static str, duration: Duration) {
    STAGES.with(|stages| {
        let mut stages = stages.borrow_mut();
        match stages.iter_mut().find(|(n, _)| *n == name) {
            Some((_, total)) => *total += duration,
            None => stages.push((name, duration)),
        }
    });
}

/// Runs `work` and records its time in the stage `name`.
pub fn timed<R>(name: &'static str, work: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = work();
    record(name, start.elapsed());
    result
}

/// This thread's stages since the last call, in the order first recorded; empties them.
pub fn take() -> Vec<(&'static str, Duration)> {
    STAGES.with(|stages| std::mem::take(&mut *stages.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_summed_by_name_then_emptied() {
        take();
        record("walk", Duration::from_millis(3));
        assert_eq!(timed("scan", || 7), 7);
        record("walk", Duration::from_millis(4));
        let stages = take();
        assert_eq!(stages.len(), 2);
        assert_eq!(stages[0], ("walk", Duration::from_millis(7)));
        assert_eq!(stages[1].0, "scan");
        assert!(take().is_empty());
        // Another thread has its own.
        record("walk", Duration::from_millis(1));
        std::thread::spawn(|| assert!(take().is_empty()))
            .join()
            .unwrap();
        assert_eq!(take().len(), 1);
    }
}
