//! The engine's program: the service, and what its operation needs.
//!
//! - `engine serve <city.toml> <osm.pbf> <gtfs-dirs> <places.json> [address:port]`: the HTTP API
//!   (`api.rs`) for the city described (`city.rs`), on 127.0.0.1:8091 by default; `POST /v1/reload`, from the machine itself only (the
//!   container's), reads the files again and serves them without a restart (`live.rs`).
//! - `engine zone-walks <osm.pbf> <places.json> <seconds>`: the walks of at most that many seconds
//!   between the candidate places, as JSON on the standard output (`places::walks_between_places`),
//!   for the zones of `scripts/build-zones.js`; what it did on the error output.
//! - `engine health [address:port]`: exits 0 when the service there answers `GET /v1/health` with 200
//!   (127.0.0.1:8091 by default). Docker's health check: the image has no shell nor HTTP client.
//! - `engine reload [address:port]`: asks the service there to read its files again (`POST
//!   /v1/reload`), waits for it, prints its new versions and exits 0 once it serves them; else 1,
//!   the old data still served.
//!
//! `<gtfs-dirs>`: one unzipped feed, or several separated by commas, the network's first
//! (`gtfs/,sncf/`: Tisséo's, then the SNCF's cut to its area; `Feed::load_all`).
//!
//! The measures on real data, for development, are another program: `src/bin/measure/`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use engine::engine::Engine;
use engine::gtfs::feed_dirs;
use engine::walk::Graph;
use engine::{client, osm, places, server, Error, Result};

const USAGE: &str = "usage:
  engine serve <city.toml> <osm.pbf> <gtfs-dirs> <places.json> [address:port]
  engine zone-walks <osm.pbf> <places.json> <seconds>
  engine health [address:port]
  engine reload [address:port]
<gtfs-dirs>: unzipped feeds separated by commas, the network's first";

/// Where the service listens, and is asked, when no address is given.
const ADDRESS: &str = "127.0.0.1:8091";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = match args.as_slice() {
        ["serve", city, osm, gtfs, places] => serve(city, osm, gtfs, places, ADDRESS),
        ["serve", city, osm, gtfs, places, address] => serve(city, osm, gtfs, places, address),
        ["zone-walks", osm, places, seconds] => zone_walks(osm, places, seconds),
        ["health"] => client::health(ADDRESS),
        ["health", address] => client::health(address),
        ["reload"] => reload(ADDRESS),
        ["reload", address] => reload(address),
        _ => Err(Error::new(USAGE)),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn serve(city: &str, osm: &str, gtfs: &str, places: &str, address: &str) -> Result<()> {
    // The same paths at each reload: engine-update puts the new files there before asking
    let [city, osm, places] = [city, osm, places].map(PathBuf::from);
    let gtfs = gtfs.to_string();
    server::serve(
        move || Engine::load(&city, &osm, &feed_dirs(&gtfs), &places),
        address,
    )
}

fn reload(address: &str) -> Result<()> {
    println!("{}", client::reload(address)?);
    Ok(())
}

fn zone_walks(osm_path: &str, places_path: &str, seconds: &str) -> Result<()> {
    let seconds: u32 = seconds
        .parse()
        .map_err(|_| Error::new(format!("not a number of seconds: {seconds}\n{USAGE}")))?;
    let start = Instant::now();
    let network = osm::read(Path::new(osm_path))?;
    let graph = Graph::new(&network.points, &network.segments);
    drop(network);
    let targets = places::load_targets(Path::new(places_path))?;
    let walks = places::walks_between_places(&graph, &targets, seconds);
    eprintln!(
        "walks of at most {seconds} s between {} places, {} of them reaching another, in {:.1} s",
        targets.len(),
        walks.as_object().map_or(0, |o| o.len()),
        start.elapsed().as_secs_f64()
    );
    println!("{walks}");
    Ok(())
}
