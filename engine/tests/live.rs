//! The data replaced without a restart (`live`), on numbers rather than an engine.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

use engine::live::Live;

#[test]
fn a_reload_serves_the_new_data() {
    let live = Live::new(|| Ok(1)).unwrap();
    assert_eq!(*live.get(), 1);
    assert_eq!(*live.reload(|| Ok(2)).unwrap(), 2);
    assert_eq!(*live.get(), 2);
}

#[test]
fn a_request_keeps_the_data_it_began_with() {
    let live = Arc::new(Live::new(|| Ok(1)).unwrap());
    let during = live.get();
    let reloading = {
        let live = Arc::clone(&live);
        std::thread::spawn(move || *live.reload(|| Ok(2)).unwrap())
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
    let live = Live::new(|| Ok("first")).unwrap();
    let failed = live.reload(|| Err(engine::Error::new("missing file")));
    assert_eq!(failed.unwrap_err().to_string(), "missing file");
    assert_eq!(*live.get(), "first");
    let panicked = live.reload(|| panic!("a bug in the load (this test's)"));
    assert!(panicked.is_err());
    assert_eq!(*live.get(), "first");
    assert_eq!(*live.reload(|| Ok("second")).unwrap(), "second");
}

#[test]
fn requests_go_on_during_a_reload() {
    // The second load says it has begun, then waits for the test's signal: the reload is still
    // running below
    let (began, has_begun) = mpsc::channel::<()>();
    let (go, wait) = mpsc::channel::<()>();
    let live = Arc::new(Live::new(|| Ok(1)).unwrap());
    let reloading = {
        let live = Arc::clone(&live);
        std::thread::spawn(move || {
            let load = move || {
                began.send(()).unwrap();
                wait.recv().unwrap();
                Ok(2)
            };
            *live.reload(load).unwrap()
        })
    };
    has_begun.recv().unwrap();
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
    let load = || Ok(Data(Arc::clone(&drops)));
    let live = Live::new(load).unwrap();
    // A request on the old data, ending 100 ms later
    let request = live.get();
    let ending = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(request);
    });
    live.reload(load).unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 1, "the old data freed");
    ending.join().unwrap();
}
