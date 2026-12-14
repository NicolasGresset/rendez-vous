//! The data served, replaced without a restart (`docs/architecture.md` § The engine's data
//! reloaded without a restart).
//!
//! Each request takes the current data (`Live::get`: an `Arc`, cloned under a short lock) and
//! keeps it to its end, so a reload never changes the data under a request. A reload builds the
//! new data beside the old one, still served, then swaps them, and waits for the requests still
//! holding the old data (`OLD_WAIT` at most) to free it. A reload that fails changes nothing.

use std::sync::{Arc, Mutex, RwLock, TryLockError};
use std::time::{Duration, Instant};

use crate::{Error, Result};

/// How long a reload waits for the requests on the old data: far longer than any request.
const OLD_WAIT: Duration = Duration::from_secs(60);

/// Why a reload did not happen.
#[derive(Debug)]
pub enum ReloadError {
    /// Another reload is running.
    Busy,
    /// Building the new data failed; the old data is still served.
    Failed(Error),
}

/// Builds the data, from the same files each time.
type Loader<T> = Box<dyn Fn() -> Result<T> + Send + Sync>;

pub struct Live<T> {
    current: RwLock<Arc<T>>,
    /// Held during a reload: one at a time.
    reloading: Mutex<()>,
    load: Loader<T>,
}

impl<T: Send> Live<T> {
    /// Builds the data a first time.
    pub fn new(load: impl Fn() -> Result<T> + Send + Sync + 'static) -> Result<Live<T>> {
        let first = on_a_thread_of_its_own(&load)?;
        Ok(Live {
            current: RwLock::new(Arc::new(first)),
            reloading: Mutex::new(()),
            load: Box::new(load),
        })
    }

    /// The data served now.
    pub fn get(&self) -> Arc<T> {
        // A poisoned lock (a thread panicked while holding it) still holds a valid `Arc`
        Arc::clone(&self.current.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// Builds the data again and serves it from now on; returns it once the old data is freed
    /// (or after `OLD_WAIT`, freed then by the last request holding it).
    pub fn reload(&self) -> std::result::Result<Arc<T>, ReloadError> {
        let _reloading = match self.reloading.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Err(ReloadError::Busy),
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
        };
        // Built without the lock of `current`: requests go on meanwhile, on the old data
        let new = Arc::new(on_a_thread_of_its_own(&self.load).map_err(ReloadError::Failed)?);
        let mut old = std::mem::replace(
            &mut *self.current.write().unwrap_or_else(|e| e.into_inner()),
            Arc::clone(&new),
        );
        // `Arc::try_unwrap` gives the data back only to its last holder: until then, the requests
        // begun before the swap still use it
        let start = Instant::now();
        loop {
            match Arc::try_unwrap(old) {
                Ok(data) => {
                    drop(data);
                    break;
                }
                Err(_) if start.elapsed() > OLD_WAIT => break,
                Err(back) => {
                    old = back;
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        Ok(new)
    }
}

/// Builds the data on a thread that ends with it. With glibc, a thread allocates from an arena of
/// its own, and a new thread takes the arena a finished one left: each load then reuses the room
/// the previous data freed rather than spreading over the arenas of the threads taking requests
/// (measured with `malloc_trim` on Toulouse: +7 MB a reload when loaded by those threads).
fn on_a_thread_of_its_own<T: Send>(load: &(impl Fn() -> Result<T> + Sync)) -> Result<T> {
    std::thread::scope(|scope| scope.spawn(load).join())
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
