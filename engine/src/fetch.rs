//! What the update asks of the Internet (`update.rs`): downloading a file, and telling a monitoring
//! service how it went. The serving engine never calls this.

use std::fs::File;
use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use ureq::Agent;

use crate::{Error, Result};

/// The largest file taken, in bytes: the disk is not filled by an address gone wrong.
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

const TRIES: u32 = 3;
const BETWEEN_TRIES: Duration = Duration::from_secs(10);

/// Writes what an address gives into a file, replaced if there is one.
pub fn download(url: &str, to: &Path) -> Result<()> {
    // Geofabrik gives about 600 KB a second: 15 min for a region of 500 MB
    let agent = agent(Duration::from_secs(2 * 3600));
    retry(|| {
        let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
        let mut body = response.body_mut().with_config().limit(MAX_BYTES).reader();
        let mut file = File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
        io::copy(&mut body, &mut file).map_err(|e| e.to_string())?;
        Ok(())
    })
    .map_err(Error)
}

/// Tells the address given that the update went well (`GET <url>`) or what is wrong (`POST
/// <url>/fail`, the message as its body), as healthchecks.io and its likes expect. Never an error:
/// the update is done or failed already, and the service's silence is itself an alert there.
pub fn notify(url: &str, problem: Option<&str>) {
    let agent = agent(Duration::from_secs(10));
    let url = url.trim_end_matches('/');
    let told = retry(|| {
        match problem {
            None => agent.get(url).call(),
            Some(message) => agent.post(format!("{url}/fail")).send(message),
        }
        .map(drop)
        .map_err(|e| e.to_string())
    });
    if let Err(e) = told {
        // Without the address: whoever has it can speak in our name
        eprintln!("notification not sent: {e}");
    }
}

/// The text an address gives, with these parameters.
pub fn get(url: &str, query: &[(&str, &str)]) -> Result<String> {
    let agent = agent(Duration::from_secs(60));
    ask(|| agent.get(url).query_pairs(query.iter().copied()).call())
}

/// The text an address answers to this one.
pub fn post(url: &str, content_type: &str, body: &str) -> Result<String> {
    let agent = agent(Duration::from_secs(5 * 60));
    ask(|| agent.post(url).content_type(content_type).send(body))
}

fn ask(
    request: impl Fn() -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<String> {
    retry(|| {
        let mut response = request().map_err(|e| e.to_string())?;
        response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())
    })
    .map_err(Error)
}

fn agent(timeout: Duration) -> Agent {
    Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn retry<T>(
    mut attempt: impl FnMut() -> std::result::Result<T, String>,
) -> std::result::Result<T, String> {
    let mut tried = 1;
    loop {
        match attempt() {
            Err(_) if tried < TRIES => {
                tried += 1;
                thread::sleep(BETWEEN_TRIES);
            }
            outcome => return outcome,
        }
    }
}
