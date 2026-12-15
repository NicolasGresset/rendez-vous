//! One participant's trips: `measure route` (leaving at a given time) and `measure profile` (the
//! best time to every place for a meeting).

use std::path::Path;
use std::time::Instant;

use engine::csa::{self, Step};
use engine::date::Date;
use engine::engine::{LONGEST, MAX_ACCESS, TOLERANCE};
use engine::gtfs::{Connection, Feed, Run, Time};
use engine::places;
use engine::walk::{self, Search, Snap};

use crate::common::{clock, hhmm, load_network, minutes, ms, position, Network};
use crate::USAGE;

pub fn route(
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
    let steps = scan.journey(&connections, last, departure).unwrap();
    print_steps(feed, &connections, &runs, &steps, departure, |from, to| {
        let walk = changes.from(from).iter().find(|w| w.0 == to);
        format!(
            "change of {} from {} to {}",
            minutes(walk.map_or(0, |w| w.1)),
            name(from),
            name(to)
        )
    });
    println!(
        "  walk {} to the destination, arriving {} ({} door to door)",
        minutes(egress_seconds as Time),
        hhmm(arrival),
        minutes(arrival - departure)
    );
    Ok(())
}

pub fn profile(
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
            let steps = scan.journey(&connections, b.stop, b.departure).unwrap();
            print_steps(
                feed,
                &connections,
                &runs,
                &steps,
                b.departure,
                |from, to| format!("walk from {} to {}", name(from), name(to)),
            );
        }
    }
    Ok(())
}

/// Prints a trip's steps, one a line. `change` words a change between two different stops: `route`
/// gives its time, `profile` does not.
fn print_steps(
    feed: &Feed,
    connections: &[Connection],
    runs: &[Run],
    steps: &[Step],
    departure: Time,
    change: impl Fn(u32, u32) -> String,
) {
    let name = |stop: u32| feed.stops[stop as usize].name.as_str();
    for step in steps {
        match *step {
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
            Step::Change { from, to } => println!("  {}", change(from, to)),
        }
    }
}
