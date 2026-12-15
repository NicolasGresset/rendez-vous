//! The engine's program: the service, and what its operation needs.
//!
//! - `engine serve <city.toml> <data-folder> [address:port]`: the HTTP API (`api.rs`) for the city
//!   described (`city.rs`), on the data of its folder (`data.rs`), taking a new version when there
//!   is one; on 127.0.0.1:8091 by default.
//! - `engine update <city.toml> <data-folder> [--force]`: downloads the city's timetables, checks them
//!   and makes a new version of them in the folder (`update.rs`); `--force` takes a timetable whose
//!   comparison with the one served is refused. `NOTIFY_URL`, in the environment, is the address of a
//!   monitoring service told how it went (`fetch::notify`).
//! - `engine update <city.toml> <data-folder> --every <12h|3d>`: the same again and again, without end.
//! - `engine zone-walks <osm.pbf> <places.json> <seconds>`: the walks of at most that many seconds
//!   between the candidate places, as JSON on the standard output (`places::walks_between_places`),
//!   for the zones of `scripts/build-zones.js`; what it did on the error output.
//! - `engine health [address:port]`: exits 0 when the service there answers `GET /v1/health` with 200
//!   (127.0.0.1:8091 by default). Docker's health check: the image has no shell nor HTTP client.
//!
//! The measures on real data, for development, are another program: `src/bin/measure/`.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use engine::city::City;
use engine::date::Date;
use engine::update::{self, Update};
use engine::walk::Graph;
use engine::{client, data, fetch, osm, places, server, Error, Result};

const USAGE: &str = "usage:
  engine serve <city.toml> <data-folder> [address:port]
  engine update <city.toml> <data-folder> [--force | --every <12h|3d>]
  engine zone-walks <osm.pbf> <places.json> <seconds>
  engine health [address:port]";

/// Where the service listens, and is asked, when no address is given.
const ADDRESS: &str = "127.0.0.1:8091";

/// With `--every`, how long after a failed update it is tried again, if that is sooner.
const RETRY_AFTER: Duration = Duration::from_secs(6 * 3600);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = match args.as_slice() {
        ["serve", city, folder] => serve(city, folder, ADDRESS),
        ["serve", city, folder, address] => serve(city, folder, address),
        ["update", city, folder] => update_once(city, folder, false),
        ["update", city, folder, "--force"] => update_once(city, folder, true),
        ["update", city, folder, "--every", period] => update_every(city, folder, period),
        ["zone-walks", osm, places, seconds] => zone_walks(osm, places, seconds),
        ["health"] => client::health(ADDRESS),
        ["health", address] => client::health(address),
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

fn serve(city: &str, folder: &str, address: &str) -> Result<()> {
    // Read again with each version: a feed added to the city comes with the data that has it
    let city = PathBuf::from(city);
    server::serve(
        Path::new(folder),
        move |version| data::load(&city, version),
        address,
    )
}

fn update_once(city: &str, folder: &str, force: bool) -> Result<()> {
    let start = Instant::now();
    let city_file = Path::new(city);
    let outcome = City::load(city_file).and_then(|city| {
        Update {
            city: &city,
            folder: Path::new(folder),
            force,
            today: Date::today(),
            download: &fetch::download,
            load: &|version| data::load(city_file, version).map(drop),
        }
        .run()
    });
    match &outcome {
        Err(e) => notify(Some(&format!("update of {city} failed: {e}"))),
        Ok(done) if done.warnings.is_empty() => notify(None),
        Ok(done) => notify(Some(&format!(
            "update of {city} done, but {}",
            done.warnings.join("; ")
        ))),
    }
    if let Some(version) = outcome?.version {
        let seconds = start.elapsed().as_secs_f64();
        println!("version {version} ready in {seconds:.1} s");
    }
    Ok(())
}

/// Updates whenever the last success is old enough, each time in a process of its own: its memory is
/// given back, and one that crashes does not end the next ones.
fn update_every(city: &str, folder: &str, period: &str) -> Result<()> {
    let every = update::parse_period(period)
        .ok_or_else(|| Error::new(format!("not a period: {period}\n{USAGE}")))?;
    // Now rather than at each update: a mistake to correct
    City::load(Path::new(city))?;
    let program = std::env::current_exe().map_err(|e| Error::new(e.to_string()))?;
    println!("an update every {period}");
    loop {
        if !update::due(Path::new(folder), every) {
            thread::sleep(Duration::from_secs(60));
            continue;
        }
        let status = Command::new(&program)
            .args(["update", city, folder])
            .status()
            .map_err(|e| Error::new(format!("{}: {e}", program.display())))?;
        if !status.success() {
            // 1: it has told its failure itself. Otherwise it died before: killed, out of memory
            if status.code() != Some(1) {
                let message = format!("update of {city} cut short: {status}");
                eprintln!("{message}");
                notify(Some(&message));
            }
            thread::sleep(every.min(RETRY_AFTER));
        }
    }
}

fn notify(problem: Option<&str>) {
    if let Some(url) = std::env::var("NOTIFY_URL").ok().filter(|u| !u.is_empty()) {
        fetch::notify(&url, problem);
    }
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
