//! The data replaced without a restart (`live`), on a counter of loads rather than an engine.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use engine::live::{Live, ReloadError};

/// Each load gives the number of loads so far: 1, 2, 3…
fn counter() -> Live<usize> {
    let loads = AtomicUsize::new(0);
    Live::new(move || Ok(loads.fetch_add(1, Ordering::SeqCst) + 1)).unwrap()
}

#[test]
fn a_reload_serves_the_new_data() {
    let live = counter();
    assert_eq!(*live.get(), 1);
    assert_eq!(*live.reload().unwrap(), 2);
    assert_eq!(*live.get(), 2);
}

#[test]
fn a_request_keeps_the_data_it_began_with() {
    let live = Arc::new(counter());
    let during = live.get();
    let reloading = {
        let live = Arc::clone(&live);
        std::thread::spawn(move || *live.reload().unwrap())
    };
    // The new data served, while the request still has the old one
    while *live.get() != 2 {
        std::thread::yield_now();
    }
    assert_eq!(*during, 1);
    drop(during);
    assert_eq!(reloading.join().unwrap(), 2);
}

#[test]
fn a_failed_reload_keeps_the_old_data() {
    let loads = AtomicUsize::new(0);
    let live = Live::new(move || match loads.fetch_add(1, Ordering::SeqCst) {
        0 => Ok("first"),
        _ => Err(engine::Error::new("missing file")),
    })
    .unwrap();
    assert!(matches!(live.reload(), Err(ReloadError::Failed(_))));
    assert_eq!(*live.get(), "first");
}

#[test]
fn one_reload_at_a_time_and_requests_go_on_meanwhile() {
    // The second load says it has begun, then waits for the test's signal: the reload is still
    // running below
    let (began, has_begun) = mpsc::channel::<()>();
    let (go, wait) = mpsc::channel::<()>();
    let (began, wait) = (Mutex::new(began), Mutex::new(wait));
    let loads = AtomicUsize::new(0);
    let live = Arc::new(
        Live::new(move || {
            let n = loads.fetch_add(1, Ordering::SeqCst) + 1;
            if n > 1 {
                began.lock().unwrap().send(()).unwrap();
                wait.lock().unwrap().recv().unwrap();
            }
            Ok(n)
        })
        .unwrap(),
    );
    let reloading = {
        let live = Arc::clone(&live);
        std::thread::spawn(move || *live.reload().unwrap())
    };
    has_begun.recv().unwrap();
    assert!(matches!(live.reload(), Err(ReloadError::Busy)));
    assert_eq!(*live.get(), 1, "the old data served during the reload");
    go.send(()).unwrap();
    assert_eq!(reloading.join().unwrap(), 2);
    assert_eq!(*live.get(), 2);
}

/// Counts its drops.
struct Data(Arc<AtomicUsize>);

impl Drop for Data {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_reload_ends_once_the_old_data_is_freed() {
    let drops = Arc::new(AtomicUsize::new(0));
    let live = {
        let drops = Arc::clone(&drops);
        Live::new(move || Ok(Data(Arc::clone(&drops)))).unwrap()
    };
    // A request on the old data, ending 100 ms later
    let request = live.get();
    let ending = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(request);
    });
    live.reload().unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 1, "the old data freed");
    ending.join().unwrap();
}
