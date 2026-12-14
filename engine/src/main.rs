//! Measures on real data, for development:
//!
//! - `engine stats <gtfs-dirs> <YYYYMMDD> [HH:MM HH:MM]`: a feed's size, the connections of a
//!   day (from its midnight to the next one) and those of a window.
//! - `engine walks <osm.pbf> <gtfs-dirs> <places.json> [<stop name> <stop name>]`: the walking
//!   graph, the stops and places placed on it, the walks between stops (10 min at most) and
//!   between places and stops (15 min); with two stop names or ids, the walk between them.
//! - `engine route <osm.pbf> <gtfs-dirs> <YYYYMMDD> <HH:MM> <lat,lon> <lat,lon>`: the earliest
//!   arrival leaving at that time (Connection Scan), and its steps.
//! - `engine profile <osm.pbf> <gtfs-dirs> <places.json> <YYYYMMDD> <HH:MM> <lat,lon> [category]`:
//!   one participant on foot and transit, a meeting at that time: the best time to every place
//!   (the profile scan), the best places of a category, and the trip to the first one.
//! - `engine oracle <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <oracle-dir> <YYYYMMDD> <HH:MM>`:
//!   for the groups of `scripts/eval/kesako.js` (`drawGroups`, as JSON), each person's transit and
//!   walking times to every bar of its oracle, beside MOTIS's; tab-separated, for comparison.
//! - `engine bench <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <YYYYMMDD> <HH:MM> <category> <k>`:
//!   the work of a request for k participants on foot and transit (the people of the groups taken
//!   k at a time), each participant scanned alone, then all in one pass.
//! - `engine serve <osm.pbf> <gtfs-dirs> <places.json> [address:port]`: the HTTP API (`api.rs`),
//!   on 127.0.0.1:8091 by default; `POST /v1/reload`, from the machine itself only (the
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

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engine::api;
use engine::engine::Engine;
use engine::live::{Live, ReloadError};

use engine::csa::{self, Changes, Step};
use engine::date::Date;
use engine::gtfs::{Feed, Time};
use engine::osm;
use engine::places;
use engine::stages;
use engine::walk::{self, Graph, Search, Snap};

const USAGE: &str = "usage:
  engine stats <gtfs-dirs> <YYYYMMDD> [HH:MM HH:MM]
  engine walks <osm.pbf> <gtfs-dirs> <places.json> [<stop name or id> <stop name or id>]
  engine route <osm.pbf> <gtfs-dirs> <YYYYMMDD> <HH:MM> <lat,lon> <lat,lon>
  engine profile <osm.pbf> <gtfs-dirs> <places.json> <YYYYMMDD> <HH:MM> <lat,lon> [category]
  engine oracle <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <oracle-dir> <YYYYMMDD> <HH:MM>
  engine bench <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <YYYYMMDD> <HH:MM> <category> <k>
  engine serve <osm.pbf> <gtfs-dirs> <places.json> [address:port]
  engine zone-walks <osm.pbf> <places.json> <seconds>
  engine health [address:port]
  engine reload [address:port]
<gtfs-dirs>: unzipped feeds separated by commas, the network's first";

/// Walks between stops, and between a place and a stop (stated by the user 2026-12-09).
const MAX_TRANSFER: u32 = 10 * 60;
const MAX_ACCESS: u32 = 15 * 60;
/// The meeting's late tolerance, and the longest trip looked at (stated by the user 2026-12-09).
const TOLERANCE: Time = 10 * 60;
const LONGEST: Time = 90 * 60;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = match args.as_slice() {
        ["stats", dir, date] => stats(dir, date, None),
        ["stats", dir, date, from, to] => stats(dir, date, Some((from, to))),
        ["walks", osm, gtfs, places] => walks(osm, gtfs, places, None),
        ["walks", osm, gtfs, places, a, b] => walks(osm, gtfs, places, Some((a, b))),
        ["route", osm, gtfs, date, time, from, to] => route(osm, gtfs, date, time, from, to),
        ["profile", osm, gtfs, places, date, time, from] => {
            profile(osm, gtfs, places, date, time, from, "amenity=bar")
        }
        ["profile", osm, gtfs, places, date, time, from, category] => {
            profile(osm, gtfs, places, date, time, from, category)
        }
        ["oracle", osm, gtfs, places, groups, dir, date, time] => {
            oracle(osm, gtfs, places, groups, dir, date, time)
        }
        ["bench", osm, gtfs, places, groups, date, time, category, k] => {
            bench(osm, gtfs, places, groups, date, time, category, k)
        }
        ["serve", osm, gtfs, places] => serve(osm, gtfs, places, "127.0.0.1:8091"),
        ["serve", osm, gtfs, places, address] => serve(osm, gtfs, places, address),
        ["zone-walks", osm, places, seconds] => zone_walks(osm, places, seconds),
        ["health"] => health("127.0.0.1:8091"),
        ["health", address] => health(address),
        ["reload"] => reload("127.0.0.1:8091"),
        ["reload", address] => reload(address),
        _ => Err(USAGE.to_string()),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn zone_walks(osm_path: &str, places_path: &str, seconds: &str) -> Result<(), String> {
    let seconds: u32 = seconds
        .parse()
        .map_err(|_| format!("not a number of seconds: {seconds}\n{USAGE}"))?;
    let start = Instant::now();
    let network = osm::read(Path::new(osm_path)).map_err(|e| e.to_string())?;
    let graph = Graph::new(&network.points, &network.segments);
    drop(network);
    let targets = places::load_targets(Path::new(places_path)).map_err(|e| e.to_string())?;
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

/// `<gtfs-dirs>`: unzipped feeds separated by commas, the network's first (`Feed::load_all`).
fn feed_dirs(list: &str) -> Vec<&Path> {
    list.split(',').map(Path::new).collect()
}

fn load_feed(dirs: &str) -> Result<Feed, String> {
    let start = Instant::now();
    let feed = Feed::load_all(&feed_dirs(dirs)).map_err(|e| e.to_string())?;
    println!(
        "feed loaded in {:.2} s: {} stops, {} trips, {} stop times",
        start.elapsed().as_secs_f64(),
        feed.stops.len(),
        feed.trips.len(),
        feed.stop_times.len()
    );
    Ok(feed)
}

fn stats(dir: &str, date: &str, window: Option<(&str, &str)>) -> Result<(), String> {
    let date = Date::parse(date).ok_or(format!("not a date: {date}\n{USAGE}"))?;
    let window = match window {
        None => None,
        Some((from, to)) => match (clock(from), clock(to)) {
            (Some(from), Some(to)) => Some((from, to)),
            _ => return Err(format!("times are HH:MM\n{USAGE}")),
        },
    };
    let feed = load_feed(dir)?;
    report(&feed, date, 0, 24 * 3600, "the day");
    if let Some((from, to)) = window {
        report(&feed, date, from, to, "the window");
    }
    Ok(())
}

fn report(feed: &Feed, date: Date, from: Time, to: Time, what: &str) {
    let start = Instant::now();
    let (connections, runs) = feed.connections(date, from, to);
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    let previous_day = runs.iter().filter(|r| r.service_day != date).count();
    let served: HashSet<u32> = connections.iter().flat_map(|c| [c.from, c.to]).collect();
    println!(
        "{date}, {what} ({}–{}): {} connections ({} runs, {} of them from the day before), \
         {} stops served, listed in {elapsed:.1} ms",
        hhmm(from),
        hhmm(to),
        connections.len(),
        runs.len(),
        previous_day,
        served.len()
    );
}

fn walks(
    osm_path: &str,
    gtfs: &str,
    places_path: &str,
    between: Option<(&str, &str)>,
) -> Result<(), String> {
    let start = Instant::now();
    let network = osm::read(Path::new(osm_path)).map_err(|e| e.to_string())?;
    let read = start.elapsed().as_secs_f64();
    let graph = Graph::new(&network.points, &network.segments);
    println!(
        "OSM read in {read:.1} s: {} points, {} segments; graph built in {:.1} s: {} nodes, {} segments \
         ({} OSM segments) in its largest connected part",
        network.points.len(),
        network.segments.len(),
        start.elapsed().as_secs_f64() - read,
        graph.node_count(),
        graph.segment_count(),
        graph.piece_count()
    );
    drop(network);

    let feed = load_feed(gtfs)?;
    let targets = places::load_targets(Path::new(places_path)).map_err(|e| e.to_string())?;

    let start = Instant::now();
    let place = |lat: f64, lon: f64| (lat, lon, graph.snap(lat, lon));
    let stops: Vec<_> = feed.stops.iter().map(|s| place(s.lat, s.lon)).collect();
    let places: Vec<_> = targets.iter().map(|t| place(t.lat, t.lon)).collect();
    println!(
        "placed on the graph in {:.2} s: {}; {}",
        start.elapsed().as_secs_f64(),
        placed("stops", &stops),
        placed("places", &places)
    );

    let start = Instant::now();
    let transfers = walk::walks_between(&graph, &stops, &stops, MAX_TRANSFER, true);
    println!(
        "walks between stops (at most {} min) in {:.2} s: {}",
        MAX_TRANSFER / 60,
        start.elapsed().as_secs_f64(),
        spread(&transfers)
    );

    let start = Instant::now();
    let access = walk::walks_between(&graph, &places, &stops, MAX_ACCESS, false);
    println!(
        "walks from places to stops (at most {} min) in {:.2} s: {}",
        MAX_ACCESS / 60,
        start.elapsed().as_secs_f64(),
        spread(&access)
    );
    let mut without: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (target, walks) in targets.iter().zip(&access) {
        let entry = without.entry(&target.category).or_default();
        entry.1 += 1;
        if walks.is_empty() {
            entry.0 += 1;
        }
    }
    let without: Vec<String> = without
        .iter()
        .map(|(category, (none, all))| format!("{category} {none} of {all}"))
        .collect();
    println!(
        "places without any stop within reach: {}",
        without.join(", ")
    );

    if let Some((a, b)) = between {
        between_stops(&graph, &feed, &stops, a, b);
    }
    Ok(())
}

/// The shortest walk between a stop named (or of id) `a` and one named `b` (several stops may
/// share a name).
fn between_stops(graph: &Graph, feed: &Feed, stops: &[(f64, f64, Option<Snap>)], a: &str, b: &str) {
    let named = |name: &str| -> Vec<usize> {
        (0..feed.stops.len())
            .filter(|&i| {
                (feed.stops[i].name == name || feed.stops[i].id == name) && stops[i].2.is_some()
            })
            .collect()
    };
    let (from, to) = (named(a), named(b));
    let max = walk::reach(3600);
    let mut search = Search::default();
    let mut best: Option<(u32, usize, usize)> = None;
    for &i in &from {
        let snap = stops[i].2.unwrap();
        graph.walk(&mut search, &snap, max);
        for &j in &to {
            if let Some(d) = graph.distance(&search, &snap, &stops[j].2.unwrap(), max) {
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, i, j));
                }
            }
        }
    }
    match best {
        None => println!(
            "{a} → {b}: no walk within an hour ({} and {} stops)",
            from.len(),
            to.len()
        ),
        Some((d, i, j)) => println!(
            "{a} → {b}: {:.0} m, {} min {} s on foot ({} → {}; {} and {} stops of these names)",
            d as f64 / 1000.0,
            walk::seconds(d) / 60,
            walk::seconds(d) % 60,
            feed.stops[i].id,
            feed.stops[j].id,
            from.len(),
            to.len()
        ),
    }
}

fn placed(what: &str, points: &[(f64, f64, Option<Snap>)]) -> String {
    let offsets: Vec<u32> = points
        .iter()
        .filter_map(|p| p.2.map(|s| s.offset))
        .collect();
    let mut sorted = offsets.clone();
    sorted.sort_unstable();
    let at = |q: f64| {
        sorted
            .get(((sorted.len() as f64 - 1.0) * q) as usize)
            .map_or(0.0, |&o| o as f64 / 1000.0)
    };
    format!(
        "{} {what} of {} (to the street: median {:.0} m, 99 % {:.0} m, max {:.0} m)",
        offsets.len(),
        points.len(),
        at(0.5),
        at(0.99),
        at(1.0)
    )
}

fn spread(walks: &[Vec<(u32, u32)>]) -> String {
    let total: usize = walks.iter().map(Vec::len).sum();
    let mut counts: Vec<usize> = walks.iter().map(Vec::len).collect();
    counts.sort_unstable();
    format!(
        "{total} pairs, per source median {} and max {}, {} sources with none",
        counts[counts.len() / 2],
        counts.last().unwrap_or(&0),
        counts.iter().filter(|&&c| c == 0).count()
    )
}

fn clock(text: &str) -> Option<Time> {
    let (h, m) = text.split_once(':')?;
    let (h, m): (Time, Time) = (h.parse().ok()?, m.parse().ok()?);
    (h >= 0 && (0..60).contains(&m)).then_some(h * 3600 + m * 60)
}

fn hhmm(time: Time) -> String {
    format!("{:02}:{:02}", time / 3600, time % 3600 / 60)
}

/// The walking graph, the feed, the stops placed on the graph, the walks between them, and how
/// long changes take (Tisséo's `transfers.txt` over the walks).
struct Network {
    graph: Graph,
    feed: Feed,
    stops: Vec<(f64, f64, Option<Snap>)>,
    changes: Changes,
}

fn load_network(osm_path: &str, gtfs: &str) -> Result<Network, String> {
    let start = Instant::now();
    let read = osm::read(Path::new(osm_path)).map_err(|e| e.to_string())?;
    let graph = Graph::new(&read.points, &read.segments);
    drop(read);
    let feed = Feed::load_all(&feed_dirs(gtfs)).map_err(|e| e.to_string())?;
    let stops: Vec<_> = feed
        .stops
        .iter()
        .map(|s| (s.lat, s.lon, graph.snap(s.lat, s.lon)))
        .collect();
    let walks = walk::walks_between(&graph, &stops, &stops, MAX_TRANSFER, true);
    let changes = Changes::new(&feed.train_stops(), &walks, &feed.transfers);
    println!(
        "graph, feed, walks between stops and changes ready in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    Ok(Network {
        graph,
        feed,
        stops,
        changes,
    })
}

fn route(
    osm_path: &str,
    gtfs: &str,
    date: &str,
    time: &str,
    from: &str,
    to: &str,
) -> Result<(), String> {
    let date = Date::parse(date).ok_or(format!("not a date: {date}\n{USAGE}"))?;
    let departure = clock(time).ok_or(format!("not a time: {time}\n{USAGE}"))?;
    let (from, to) = (
        position(from).ok_or(format!("not lat,lon: {from}"))?,
        position(to).ok_or(format!("not lat,lon: {to}"))?,
    );
    let network = load_network(osm_path, gtfs)?;
    let Network {
        graph,
        feed,
        stops,
        changes,
    } = &network;
    let place = |(lat, lon): (f64, f64)| -> Result<(f64, f64, Option<Snap>), String> {
        match graph.snap(lat, lon) {
            Some(snap) => Ok((lat, lon, Some(snap))),
            None => Err(format!("{lat},{lon}: no walkable street within 500 m")),
        }
    };
    let (origin, destination) = (place(from)?, place(to)?);

    let start = Instant::now();
    let access = walk::walks_between(graph, &[origin], stops, MAX_ACCESS, false).remove(0);
    let egress = walk::walks_between(graph, &[destination], stops, MAX_ACCESS, false).remove(0);
    let walks_ms = start.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    let (connections, runs) =
        feed.connections(date, departure, (departure + 4 * 3600).min(2 * 24 * 3600));
    let list_ms = start.elapsed().as_secs_f64() * 1000.0;
    let ready: Vec<(u32, Time)> = access
        .iter()
        .map(|&(stop, seconds)| (stop, departure + seconds as Time))
        .collect();
    let start = Instant::now();
    let scan = csa::earliest_arrival(&connections, runs.len(), feed.stops.len(), changes, &ready);
    let scan_ms = start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{} stops within {} min on foot of the origin, {} of the destination (walks {walks_ms:.1} ms); \
         {} connections listed in {list_ms:.1} ms, scanned in {scan_ms:.2} ms",
        access.len(),
        MAX_ACCESS / 60,
        egress.len(),
        connections.len()
    );

    let best = egress
        .iter()
        .filter(|&&(stop, _)| scan.arrival[stop as usize] != Time::MAX)
        .map(|&(stop, seconds)| (scan.arrival[stop as usize] + seconds as Time, stop, seconds))
        .min();
    let direct = {
        let mut search = Search::default();
        let (a, b) = (origin.2.unwrap(), destination.2.unwrap());
        graph.walk(&mut search, &a, walk::reach(4 * 3600));
        graph
            .distance(&search, &a, &b, walk::reach(4 * 3600))
            .map(walk::seconds)
    };
    if let Some(seconds) = direct {
        println!(
            "on foot all the way: {} min, arriving {}",
            seconds / 60,
            hhmm(departure + seconds as Time)
        );
    }
    let Some((arrival, last, egress_seconds)) = best else {
        println!("no transit trip");
        return Ok(());
    };
    let name = |stop: u32| feed.stops[stop as usize].name.as_str();
    println!("leaving {}:", hhmm(departure));
    for step in scan.journey(&connections, last, departure).unwrap() {
        match step {
            Step::Access { to, arrival, .. } => {
                println!("  walk {} to {}", minutes(arrival - departure), name(to))
            }
            Step::Ride { enter, exit } => {
                let (a, b) = (connections[enter as usize], connections[exit as usize]);
                let trip = &feed.trips[runs[a.run as usize].trip as usize];
                let line = feed
                    .routes
                    .get(&trip.route_id)
                    .map_or("?", |r| r.name.as_str());
                println!(
                    "  line {line}: {} {} → {} {}",
                    hhmm(a.departure),
                    name(a.from),
                    hhmm(b.arrival),
                    name(b.to)
                );
            }
            Step::Change { from, to } if from == to => println!("  change at {}", name(to)),
            Step::Change { from, to } => println!(
                "  change of {} from {} to {}",
                minutes(
                    changes
                        .from(from)
                        .iter()
                        .find(|w| w.0 == to)
                        .map_or(0, |w| w.1)
                ),
                name(from),
                name(to)
            ),
        }
    }
    println!(
        "  walk {} to the destination, arriving {} ({} door to door)",
        minutes(egress_seconds as Time),
        hhmm(arrival),
        minutes(arrival - departure)
    );
    Ok(())
}

fn position(text: &str) -> Option<(f64, f64)> {
    let (lat, lon) = text.split_once(',')?;
    Some((lat.trim().parse().ok()?, lon.trim().parse().ok()?))
}

fn minutes(seconds: Time) -> String {
    format!("{} min {:02} s", seconds / 60, seconds % 60)
}

fn profile(
    osm_path: &str,
    gtfs: &str,
    places_path: &str,
    date: &str,
    time: &str,
    from: &str,
    category: &str,
) -> Result<(), String> {
    let date = Date::parse(date).ok_or(format!("not a date: {date}\n{USAGE}"))?;
    let meeting = clock(time).ok_or(format!("not a time: {time}\n{USAGE}"))?;
    let (lat, lon) = position(from).ok_or(format!("not lat,lon: {from}"))?;
    let network = load_network(osm_path, gtfs)?;
    let Network {
        graph,
        feed,
        stops,
        changes,
    } = &network;
    let targets = places::load_targets(Path::new(places_path)).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let placed: Vec<_> = targets
        .iter()
        .map(|t| (t.lat, t.lon, graph.snap(t.lat, t.lon)))
        .collect();
    let egress = walk::walks_between(graph, &placed, stops, MAX_ACCESS, false);
    println!(
        "{} places and their walks to stops ready in {:.1} s (once, not per request)",
        targets.len(),
        start.elapsed().as_secs_f64()
    );
    let origin = (lat, lon, graph.snap(lat, lon));
    if origin.2.is_none() {
        return Err(format!("{lat},{lon}: no walkable street within 500 m"));
    }

    // Per request, for one participant.
    let start = Instant::now();
    let access = walk::walks_between(graph, &[origin], stops, MAX_ACCESS, false).remove(0);
    let direct = walk::walks_between(graph, &[origin], &placed, MAX_ACCESS, false).remove(0);
    let walks_ms = ms(start);
    let start = Instant::now();
    let (connections, runs) = feed.connections(date, meeting - LONGEST, meeting + TOLERANCE);
    let list_ms = ms(start);
    let start = Instant::now();
    let sorted = csa::by_arrival(&connections);
    let sort_ms = ms(start);
    let start = Instant::now();
    let profiles = csa::profiles(&sorted, runs.len(), feed.stops.len(), changes, &access);
    let scan_ms = ms(start);
    let start = Instant::now();
    let mut best: Vec<Option<(Time, Option<csa::Best>)>> = egress
        .iter()
        .map(|e| {
            profiles
                .best(e, meeting, TOLERANCE)
                .map(|b| (b.time, Some(b)))
        })
        .collect();
    for &(target, seconds) in &direct {
        let walked = seconds as Time;
        let slot = &mut best[target as usize];
        if slot.is_none_or(|(time, _)| walked <= time) {
            *slot = Some((walked, None));
        }
    }
    let best_ms = ms(start);
    let pairs: usize = profiles.pairs.iter().map(Vec::len).sum();
    println!(
        "per request: walks {walks_ms:.1} ms; {} connections ({}–{}) listed {list_ms:.1} ms, sorted by \
         arrival {sort_ms:.1} ms, profile scan {scan_ms:.2} ms ({pairs} pairs kept); best time to the {} \
         places {best_ms:.2} ms",
        connections.len(),
        hhmm(meeting - LONGEST),
        hhmm(meeting + TOLERANCE),
        targets.len()
    );
    let reached = best.iter().filter(|b| b.is_some()).count();
    println!(
        "{reached} places of {} reached by {}",
        targets.len(),
        hhmm(meeting + TOLERANCE)
    );

    let mut ranked: Vec<(Time, usize)> = (0..targets.len())
        .filter(|&i| targets[i].category == category || targets[i].id == category)
        .filter_map(|i| best[i].map(|(time, _)| (time, i)))
        .collect();
    ranked.sort_unstable();
    println!("closest of {category}:");
    for &(time, i) in ranked.iter().take(5) {
        println!("  {} {}", minutes(time), targets[i].id);
    }
    let Some(&(time, first)) = ranked.first() else {
        return Ok(());
    };
    match best[first].unwrap().1 {
        None => println!(
            "{} on foot all the way, {}",
            targets[first].id,
            minutes(time)
        ),
        Some(b) => {
            // The trip itself: a scan at the departure found, as `route` does.
            let (connections, runs) = feed.connections(date, b.departure, meeting + TOLERANCE);
            let ready: Vec<(u32, Time)> = access
                .iter()
                .map(|&(stop, seconds)| (stop, b.departure + seconds as Time))
                .collect();
            let scan =
                csa::earliest_arrival(&connections, runs.len(), feed.stops.len(), changes, &ready);
            let name = |stop: u32| feed.stops[stop as usize].name.as_str();
            println!(
                "{}: leave {}, {} counted (waiting included):",
                targets[first].id,
                hhmm(b.departure),
                minutes(time)
            );
            for step in scan.journey(&connections, b.stop, b.departure).unwrap() {
                match step {
                    Step::Access { to, arrival, .. } => {
                        println!("  walk {} to {}", minutes(arrival - b.departure), name(to))
                    }
                    Step::Ride { enter, exit } => {
                        let (x, y) = (connections[enter as usize], connections[exit as usize]);
                        let trip = &feed.trips[runs[x.run as usize].trip as usize];
                        let line = feed
                            .routes
                            .get(&trip.route_id)
                            .map_or("?", |r| r.name.as_str());
                        println!(
                            "  line {line}: {} {} → {} {}",
                            hhmm(x.departure),
                            name(x.from),
                            hhmm(y.arrival),
                            name(y.to)
                        );
                    }
                    Step::Change { from, to } if from == to => println!("  change at {}", name(to)),
                    Step::Change { from, to } => {
                        println!("  walk from {} to {}", name(from), name(to))
                    }
                }
            }
        }
    }
    Ok(())
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn oracle(
    osm_path: &str,
    gtfs: &str,
    places_path: &str,
    groups_path: &str,
    dir: &str,
    date: &str,
    time: &str,
) -> Result<(), String> {
    let date = Date::parse(date).ok_or(format!("not a date: {date}\n{USAGE}"))?;
    let meeting = clock(time).ok_or(format!("not a time: {time}\n{USAGE}"))?;
    let read_json = |path: &Path| -> Result<serde_json::Value, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    };
    let groups = read_json(Path::new(groups_path))?;
    let network = load_network(osm_path, gtfs)?;
    let Network {
        graph,
        feed,
        stops,
        changes,
    } = &network;
    let targets = places::load_targets(Path::new(places_path)).map_err(|e| e.to_string())?;
    let index: std::collections::HashMap<&str, usize> = targets
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id.as_str(), i))
        .collect();
    let (connections, runs) = feed.connections(date, meeting - LONGEST, meeting + TOLERANCE);
    let sorted = csa::by_arrival(&connections);
    let longest_walk = walk::reach(3 * 3600);
    let mut search = Search::default();

    println!("group\tperson\tbar\tours_transit\tmotis_transit\tours_walk\tmotis_walk");
    for group in groups.as_array().ok_or("groups: not a list")? {
        let id = group["id"].as_str().ok_or("group without id")?;
        let oracle = read_json(&Path::new(dir).join(format!("oracle-{id}.json")))?;
        let bars: Vec<usize> = oracle["bars"]
            .as_array()
            .ok_or("oracle without bars")?
            .iter()
            .map(|b| {
                index
                    .get(b.as_str().unwrap_or(""))
                    .copied()
                    .ok_or(format!("{id}: unknown bar {b}"))
            })
            .collect::<Result<_, _>>()?;
        let placed: Vec<_> = bars
            .iter()
            .map(|&i| {
                (
                    targets[i].lat,
                    targets[i].lon,
                    graph.snap(targets[i].lat, targets[i].lon),
                )
            })
            .collect();
        let egress = walk::walks_between(graph, &placed, stops, MAX_ACCESS, false);
        for (person, point) in group["points"]
            .as_array()
            .ok_or("group without points")?
            .iter()
            .enumerate()
        {
            let (lat, lon) = (
                point["lat"].as_f64().unwrap(),
                point["lon"].as_f64().unwrap(),
            );
            let Some(snap) = graph.snap(lat, lon) else {
                eprintln!("{id} person {person}: not placed");
                continue;
            };
            let access =
                walk::walks_between(graph, &[(lat, lon, Some(snap))], stops, MAX_ACCESS, false)
                    .remove(0);
            let profiles = csa::profiles(&sorted, runs.len(), feed.stops.len(), changes, &access);
            graph.walk(&mut search, &snap, longest_walk);
            let times = &oracle["times"][person];
            for (j, bar) in placed.iter().enumerate() {
                let ours_transit = profiles
                    .best(&egress[j], meeting, TOLERANCE)
                    .map(|b| b.time);
                let ours_walk = bar
                    .2
                    .and_then(|to| graph.distance(&search, &snap, &to, longest_walk))
                    .map(walk::seconds);
                let show = |v: Option<i64>| v.map_or(String::new(), |v| v.to_string());
                println!(
                    "{id}\t{person}\t{}\t{}\t{}\t{}\t{}",
                    targets[bars[j]].id,
                    show(ours_transit.map(i64::from)),
                    show(times["transit"][j].as_f64().map(|v| v.round() as i64)),
                    show(ours_walk.map(i64::from)),
                    show(times["walk"][j].as_f64().map(|v| v.round() as i64)),
                );
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn bench(
    osm_path: &str,
    gtfs: &str,
    places_path: &str,
    groups_path: &str,
    date: &str,
    time: &str,
    category: &str,
    k: &str,
) -> Result<(), String> {
    let date = Date::parse(date).ok_or(format!("not a date: {date}\n{USAGE}"))?;
    let meeting = clock(time).ok_or(format!("not a time: {time}\n{USAGE}"))?;
    let k: usize = k.parse().map_err(|_| format!("not a number: {k}"))?;
    let text = std::fs::read_to_string(groups_path).map_err(|e| format!("{groups_path}: {e}"))?;
    let groups: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let people: Vec<(f64, f64)> = groups
        .as_array()
        .ok_or("groups: not a list")?
        .iter()
        .flat_map(|g| g["points"].as_array().cloned().unwrap_or_default())
        .map(|p| (p["lat"].as_f64().unwrap(), p["lon"].as_f64().unwrap()))
        .collect();
    let network = load_network(osm_path, gtfs)?;
    let Network {
        graph,
        feed,
        stops,
        changes,
    } = &network;
    let targets = places::load_targets(Path::new(places_path)).map_err(|e| e.to_string())?;
    let chosen: Vec<usize> = (0..targets.len())
        .filter(|&i| targets[i].category == category)
        .collect();
    let placed: Vec<_> = chosen
        .iter()
        .map(|&i| {
            (
                targets[i].lat,
                targets[i].lon,
                graph.snap(targets[i].lat, targets[i].lon),
            )
        })
        .collect();
    let egress = walk::walks_between(graph, &placed, stops, MAX_ACCESS, false);

    // Per date and meeting time, the same for every request: could be kept from one to the next.
    let start = Instant::now();
    let (connections, runs) = feed.connections(date, meeting - LONGEST, meeting + TOLERANCE);
    let sorted = csa::by_arrival(&connections);
    let window_ms = ms(start);

    let (mut walks, mut alone, mut group, mut best) = (vec![], vec![], vec![], vec![]);
    for chunk in people.chunks(k).filter(|c| c.len() == k) {
        let start = Instant::now();
        let accesses: Vec<Vec<(u32, u32)>> = chunk
            .iter()
            .map(|&(lat, lon)| {
                let origin = (lat, lon, graph.snap(lat, lon));
                walk::walks_between(graph, &[origin], stops, MAX_ACCESS, false).remove(0)
            })
            .collect();
        walks.push(ms(start));
        let start = Instant::now();
        let separate: Vec<_> = accesses
            .iter()
            .map(|a| csa::profiles(&sorted, runs.len(), feed.stops.len(), changes, a))
            .collect();
        alone.push(ms(start));
        let start = Instant::now();
        let shared =
            csa::profiles_of_group(&sorted, runs.len(), feed.stops.len(), changes, &accesses);
        group.push(ms(start));
        let start = Instant::now();
        let times: Vec<Vec<Option<Time>>> = shared
            .iter()
            .map(|p| {
                egress
                    .iter()
                    .map(|e| p.best(e, meeting, TOLERANCE).map(|b| b.time))
                    .collect()
            })
            .collect();
        best.push(ms(start));
        for (a, b) in separate.iter().zip(&shared) {
            assert_eq!(
                a.pairs, b.pairs,
                "the shared pass differs from a pass alone"
            );
        }
        std::hint::black_box(times);
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let (w, a, g, b) = (
        median(&mut walks),
        median(&mut alone),
        median(&mut group),
        median(&mut best),
    );
    println!(
        "{} requests of {k} people, {} {category} places, {}: window ({} connections) {window_ms:.1} ms \
         once; per request (median): walks to stops {w:.1} ms, profiles alone {a:.1} ms, in one pass \
         {g:.1} ms, best times {b:.1} ms; total with one pass {:.1} ms",
        walks.len(),
        chosen.len(),
        hhmm(meeting),
        connections.len(),
        w + g + b
    );
    Ok(())
}

/// Loads the data, then answers requests on as many threads as the machine has cores: the engine
/// is read-only once loaded, shared by every thread (`Arc`), and each request has its own
/// working memory.
fn serve(osm_path: &str, gtfs: &str, places_path: &str, address: &str) -> Result<(), String> {
    let start = Instant::now();
    let (osm_path, gtfs, places_path) = (
        osm_path.to_string(),
        gtfs.to_string(),
        places_path.to_string(),
    );
    // The same paths at each reload: engine-update puts the new files there before asking
    let live = Live::new(move || {
        Engine::load(
            Path::new(&osm_path),
            &feed_dirs(&gtfs),
            Path::new(&places_path),
        )
    })
    .map_err(|e| e.to_string())?;
    let server = tiny_http::Server::http(address).map_err(|e| format!("{address}: {e}"))?;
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
        "/v1/times",
        "/v1/trips",
        "/v1/paths",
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
        ms(start),
        if spent.is_empty() {
            String::new()
        } else {
            format!(" |{spent}")
        }
    );
}

/// Asks the service at `address` its health: `Ok` when it answers 200 within 2 s.
fn health(address: &str) -> Result<(), String> {
    ask(address, "GET /v1/health", Duration::from_secs(2)).map(|_| ())
}

/// Asks the service at `address` to read its files again, and prints its new versions. Loading
/// takes some 20 s on Toulouse: 5 min allowed.
fn reload(address: &str) -> Result<(), String> {
    let versions = ask(address, "POST /v1/reload", Duration::from_secs(300))?;
    println!("{versions}");
    Ok(())
}

/// Sends `request` (method and path, no body) to the service at `address` and returns the body of
/// its answer when its status is 200. A plain HTTP/1.0 request on a socket: the only client the
/// engine needs, so no HTTP client crate.
fn ask(address: &str, request: &str, timeout: Duration) -> Result<String, String> {
    use std::io::Write;
    use std::net::{TcpStream, ToSocketAddrs};

    let socket = address
        .to_socket_addrs()
        .map_err(|e| format!("{address}: {e}"))?
        .next()
        .ok_or(format!("{address}: no address"))?;
    let mut stream = TcpStream::connect_timeout(&socket, Duration::from_secs(2))
        .map_err(|e| format!("{address}: {e}"))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    // HTTP/1.0: the service closes the connection after its answer, which ends the read
    stream
        .write_all(format!("{request} HTTP/1.0\r\nContent-Length: 0\r\n\r\n").as_bytes())
        .map_err(|e| e.to_string())?;
    let mut answer = String::new();
    stream
        .take(64 * 1024)
        .read_to_string(&mut answer)
        .map_err(|e| e.to_string())?;
    let status = answer.lines().next().unwrap_or("");
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    match status.split_whitespace().nth(1) {
        Some("200") => Ok(body.to_string()),
        _ => Err(format!("{address}: {status} {body}")),
    }
}
