//! The HTTP server of `engine serve`: takes requests, has them answered by the API (`api.rs`) on
//! the data served (`live.rs`), and logs one line for each. A thread of its own watches the data
//! folder (`data.rs`) and reloads when its version changes.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::data::{self, Current};
use crate::engine::Engine;
use crate::live::Live;
use crate::{api, stages, Error, Result};

/// How often the data folder is looked at (decided by the user 2026-12-15).
const WATCH_EVERY: Duration = Duration::from_secs(60);

/// Loads the data, then answers requests on as many threads as the machine has cores: the engine
/// is read-only once loaded, shared by every thread (`Arc`), and each request has its own
/// working memory.
///
/// `folder`: the city's data folder, watched from then on. `load` builds the engine on one of its
/// versions. Returns only if the first load or listening on `address` fails.
pub fn serve(
    folder: &Path,
    load: impl Fn(&Path) -> Result<Engine> + Send + Sync + 'static,
    address: &str,
) -> Result<()> {
    let start = Instant::now();
    let current = Current::new(folder)?;
    let live = Live::new(|| load(current.version()))?;
    let server = tiny_http::Server::http(address).map_err(|e| Error(format!("{address}: {e}")))?;
    let (live, server) = (Arc::new(live), Arc::new(server));
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    eprintln!(
        "ready in {:.1} s, listening on {address} with {workers} threads ({})",
        start.elapsed().as_secs_f64(),
        versions(&live.get(), &current)
    );
    {
        let live = Arc::clone(&live);
        std::thread::spawn(move || watch(&live, current, load));
    }
    // The other threads, then this one, take requests as they come.
    for _ in 1..workers {
        let (live, server) = (Arc::clone(&live), Arc::clone(&server));
        std::thread::spawn(move || work(&live, &server));
    }
    work(&live, &server)
}

/// What is served, for the logs.
fn versions(engine: &Engine, current: &Current) -> String {
    format!(
        "{}, places {}, GTFS {}",
        data::name(current.version()),
        engine.places_version,
        engine.gtfs_version
    )
}

/// Looks at the data folder every `WATCH_EVERY` and serves its new version, if any. Whatever goes
/// wrong, the data already served stays so, and the log says why.
fn watch(
    live: &Live<Engine>,
    mut current: Current,
    load: impl Fn(&Path) -> Result<Engine> + Sync,
) -> ! {
    let mut lost = false;
    loop {
        std::thread::sleep(WATCH_EVERY);
        match current.changed() {
            Ok(false) => lost = false,
            Ok(true) => {
                lost = false;
                reload(live, &current, &load);
            }
            Err(e) => {
                // Said once, not every minute
                if !lost {
                    eprintln!("the data folder cannot be read, the data loaded still served: {e}");
                }
                lost = true;
            }
        }
    }
}

fn reload(
    live: &Live<Engine>,
    current: &Current,
    load: &(impl Fn(&Path) -> Result<Engine> + Sync),
) {
    let start = Instant::now();
    let name = data::name(current.version());
    eprintln!("new data: loading {name}");
    match live.reload(|| load(current.version())) {
        Ok(engine) => {
            release_free_memory();
            eprintln!(
                "reloaded in {:.1} s ({})",
                start.elapsed().as_secs_f64(),
                versions(&engine, current)
            );
        }
        Err(e) => eprintln!("{name} does not load, the old data still served: {e}"),
    }
}

fn work(live: &Live<Engine>, server: &tiny_http::Server) -> ! {
    loop {
        match server.recv() {
            Ok(request) => respond(live, request),
            Err(e) => eprintln!("receiving a request: {e}"),
        }
    }
}

/// Gives the memory freed by the old data back to the system. glibc keeps memory freed in the
/// allocation arena of the thread that took it (one per thread taking requests, as many as the
/// cores), for that thread's next needs: a reload would otherwise keep the old data's ~400 MB
/// (measured when those threads reloaded: +400 MB each time, 3.2 GB after 7). `malloc_trim` is a C
/// function of glibc that Rust's standard library does not wrap: declared here, and `unsafe`
/// because the compiler cannot check a foreign function (this one takes a number and touches no
/// Rust memory).
#[cfg(target_env = "gnu")]
fn release_free_memory() {
    extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    unsafe {
        malloc_trim(0);
    }
}

#[cfg(not(target_env = "gnu"))]
fn release_free_memory() {}

/// Reads a request's body (`api::MAX_BODY` at most), answers it, and logs one line: method,
/// path when it is one of the API's, status, time, then the time of each stage of the
/// computation (`stages`, such as `| walk 12.0 profiles 30.5`; walk, bike and car: the work
/// summed over the participants or origins, spread over threads). Nothing of the body is logged.
fn respond(live: &Live<Engine>, mut request: tiny_http::Request) {
    let start = Instant::now();
    stages::take();
    let method = request.method().as_str().to_string();
    let path = request.url().split('?').next().unwrap_or("").to_string();
    let mut body = Vec::new();
    let read = request
        .as_reader()
        .take(api::MAX_BODY as u64 + 1)
        .read_to_end(&mut body);
    // Kept to the request's end, even if a reload swaps the data meanwhile
    let engine = live.get();
    let mut headers = vec![("Content-Type", "application/json".to_string())];
    let (status, answer) = match read {
        Ok(_) if api::is_places(&method, &path) => {
            headers.push(("Content-Encoding", "gzip".to_string()));
            headers.push(("ETag", format!("\"{}\"", engine.places_version)));
            (200, engine.places_file.clone())
        }
        Ok(_) => {
            let body = (body.len() <= api::MAX_BODY).then_some(body.as_slice());
            let (status, text) = api::handle(&engine, &method, &path, body);
            (status, text.into_bytes())
        }
        Err(_) => (400, br#"{"error":"bad_request"}"#.to_vec()),
    };
    let mut response = tiny_http::Response::from_data(answer).with_status_code(status);
    for (name, value) in headers {
        response.add_header(tiny_http::Header::from_bytes(name, value).unwrap());
    }
    if let Err(e) = request.respond(response) {
        eprintln!("answering a request: {e}");
    }
    let known = [
        "/v1/health",
        "/v1/city",
        "/v1/places",
        "/v1/trips",
        "/v1/proposals",
        "/v1/place",
    ]
    .contains(&path.as_str());
    let spent: String = stages::take()
        .iter()
        .map(|(name, d)| format!(" {name} {:.1}", d.as_secs_f64() * 1000.0))
        .collect();
    eprintln!(
        "{method} {} {status} {:.1} ms{}",
        if known { path.as_str() } else { "(other)" },
        start.elapsed().as_secs_f64() * 1000.0,
        if spent.is_empty() {
            String::new()
        } else {
            format!(" |{spent}")
        }
    );
}
