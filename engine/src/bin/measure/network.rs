//! The data itself: `measure stats` (the timetable) and `measure walks` (the walking graph).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Instant;

use engine::date::Date;
use engine::engine::{MAX_ACCESS, MAX_TRANSFER};
use engine::gtfs::{Feed, Time};
use engine::walk::{self, Graph, Search, Snap};
use engine::{osm, places};

use crate::common::{clock, hhmm, load_feed};
use crate::USAGE;

pub fn stats(dir: &str, date: &str, window: Option<(&str, &str)>) -> Result<(), String> {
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

pub fn walks(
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

pub fn zone_walks(osm_path: &str, places_path: &str, seconds: &str) -> Result<(), String> {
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
