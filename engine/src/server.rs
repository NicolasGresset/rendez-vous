//! The HTTP server of `engine serve`: takes requests, has them answered by the API (`api.rs`) on
//! the data served (`live.rs`), and logs one line for each. `POST /v1/reload` is answered here,
//! not in `api.rs`: it changes the data rather than reading it.

use std::io::Read;
use std::sync::Arc;
use std::time::Instant;

use crate::engine::Engine;
use crate::live::{Live, ReloadError};
use crate::{api, stages, Error, Result};

/// Loads the data, then answers requests on as many threads as the machine has cores: the engine
/// is read-only once loaded, shared by every thread (`Arc`), and each request has its own
/// working memory.
///
/// `load` builds the data, at the start and at each reload. Returns only if the first load or
/// listening on `address` fails.
pub fn serve(
    load: impl Fn() -> Result<Engine> + Send + Sync + 'static,
    address: &str,
) -> Result<()> {
    let start = Instant::now();
    let live = Live::new(load)?;
    let server = tiny_http::Server::http(address).map_err(|e| Error(format!("{address}: {e}")))?;
    let (live, server) = (Arc::new(live), Arc::new(server));
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let engine = live.get();
    eprintln!(
        "ready in {:.1} s, listening on {address} with {workers} threads (places {}, GTFS {})",
        start.elapsed().as_secs_f64(),
        engine.places_version,
        engine.gtfs_version
    );
    drop(engine);
    // The other threads, then this one, take requests as they come.
    for _ in 1..workers {
        let (live, server) = (Arc::clone(&live), Arc::clone(&server));
        std::thread::spawn(move || work(&live, &server));
    }
    work(&live, &server)
}

fn work(live: &Live<Engine>, server: &tiny_http::Server) -> ! {
    loop {
        match server.recv() {
            Ok(request) => respond(live, request),
            Err(e) => eprintln!("receiving a request: {e}"),
        }
    }
}

/// `POST /v1/reload`: from the machine itself only (in Docker, a `docker exec` of `engine
/// reload`; the middleware, on another container, is refused as for an unknown path). Answers
/// once the new data is served, with its health; the error itself goes to the log only.
fn reload_request(live: &Live<Engine>, method: &str, local: bool) -> api::Answer {
    let error =
        |status: u16, code: &str| (status, serde_json::json!({ "error": code }).to_string());
    if !local {
        return error(404, "not_found");
    }
    if method != "POST" {
        return error(405, "method_not_allowed");
    }
    let start = Instant::now();
    eprintln!("reloading the data");
    match live.reload() {
        Ok(engine) => {
            release_free_memory();
            eprintln!(
                "reloaded in {:.1} s (places {}, GTFS {})",
                start.elapsed().as_secs_f64(),
                engine.places_version,
                engine.gtfs_version
            );
            (200, api::health(&engine).to_string())
        }
        Err(ReloadError::Busy) => error(409, "reload_in_progress"),
        Err(ReloadError::Failed(e)) => {
            eprintln!("reload failed, the old data still served: {e}");
            error(500, "reload_failed")
        }
    }
}

/// Gives the memory freed by the old data back to the system. glibc keeps memory freed in the
/// allocation arena of the thread that took it (one per thread taking requests, as many as the
/// cores), for that thread's next needs: each reload, run by any of them, would otherwise keep
/// the old data's ~400 MB (measured: +400 MB a reload, 3.2 GB after 7). `malloc_trim` is a C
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
    let (status, text) = match read {
        Ok(_) if path == "/v1/reload" => {
            let local = request.remote_addr().is_some_and(|a| a.ip().is_loopback());
            reload_request(live, &method, local)
        }
        Ok(_) => {
            let body = (body.len() <= api::MAX_BODY).then_some(body.as_slice());
            // Kept to the request's end, even if a reload swaps the data meanwhile
            let engine = live.get();
            api::handle(&engine, &method, &path, body)
        }
        Err(_) => (400, r#"{"error":"bad_request"}"#.to_string()),
    };
    let json = tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap();
    let response = tiny_http::Response::from_string(text)
        .with_status_code(status)
        .with_header(json);
    if let Err(e) = request.respond(response) {
        eprintln!("answering a request: {e}");
    }
    let known = [
        "/v1/health",
        "/v1/city",
        "/v1/trips",
        "/v1/proposals",
        "/v1/place",
        "/v1/reload",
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
