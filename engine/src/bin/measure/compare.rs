//! Groups of participants: `measure oracle` (the engine's times beside MOTIS's) and `measure
//! bench` (the work of a request).

use std::path::Path;
use std::time::Instant;

use engine::csa;
use engine::date::Date;
use engine::engine::{LONGEST, MAX_ACCESS, TOLERANCE};
use engine::gtfs::Time;
use engine::places;
use engine::walk::{self, Search};

use crate::common::{clock, hhmm, load_network, ms, Network};
use crate::USAGE;

pub fn oracle(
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
pub fn bench(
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
