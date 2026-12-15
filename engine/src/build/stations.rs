//! The stops proposed as meeting places, from the network's timetable: each station once, whatever
//! its platforms and the lines that stop there.

use std::collections::HashMap;

use super::text::simple;
use super::{distance_m, Place, SAME_PLACE_M};
use crate::city::Station;
use crate::engine::mode;
use crate::gtfs::{Feed, Stop};

/// The stations where the kinds of `wanted` stop, a metro one before all: `metro` if the metro stops
/// there, else `bus`. Those of the trams or the cable car alone are left out.
///
/// `parents`: the feed's own stations (`gtfs::stations`). Some feeds have none for part of their
/// stops (Lyon's buses): the stops of one name that are near each other then make one.
pub fn stations(feed: &Feed, parents: Vec<Stop>, wanted: &[Station]) -> Vec<Place> {
    // Which kinds stop at each stop, as [metro, bus, any]
    let mut served = vec![[false; 3]; feed.stops.len()];
    for trip in &feed.trips {
        let route = feed.routes.get(&trip.route_id);
        let mode = route.map_or("BUS", |route| mode(route.kind));
        for stop_time in feed.stop_times_of(trip) {
            let kinds = &mut served[stop_time.stop as usize];
            kinds[0] |= mode == "SUBWAY";
            kinds[1] |= mode == "BUS";
            kinds[2] = true;
        }
    }

    let mut stations: Vec<(Stop, [bool; 3])> =
        parents.into_iter().map(|stop| (stop, [false; 3])).collect();
    let index: HashMap<String, usize> = stations
        .iter()
        .enumerate()
        .map(|(i, (station, _))| (station.id.clone(), i))
        .collect();
    let mut alone: Vec<(&Stop, [bool; 3])> = Vec::new();
    for (stop, kinds) in feed.stops.iter().zip(served) {
        match index.get(&stop.station) {
            Some(&station) => add(&mut stations[station].1, kinds),
            None if kinds[2] => alone.push((stop, kinds)),
            None => {}
        }
    }
    for (stop, kinds) in by_name(&alone) {
        let name = simple(&stop.name);
        let near = |s: &Stop| {
            distance_m((s.lat, s.lon), (stop.lat, stop.lon)) < SAME_PLACE_M
                && simple(&s.name) == name
        };
        match stations.iter_mut().find(|(station, _)| near(station)) {
            Some((_, known)) => add(known, kinds),
            None => stations.push((stop, kinds)),
        }
    }

    let kind = |[metro, bus, _]: [bool; 3]| {
        if metro && wanted.contains(&Station::Metro) {
            Some(("metro", "métro"))
        } else if bus && wanted.contains(&Station::Bus) {
            Some(("bus", "arrêt de bus"))
        } else {
            None
        }
    };
    stations
        .into_iter()
        .filter_map(|(stop, kinds)| {
            let (category, label) = kind(kinds)?;
            Some(Place {
                id: stop.id,
                category: category.to_string(),
                label,
                name: stop.name,
                lat: stop.lat,
                lon: stop.lon,
                is_node: true,
                ..Place::default()
            })
        })
        .collect()
}

fn add(kinds: &mut [bool; 3], others: [bool; 3]) {
    for (kind, other) in kinds.iter_mut().zip(others) {
        *kind |= other;
    }
}

/// Groups stops without a station: one name, each stop near another of its group. The group has
/// its first stop's id and name, and its mean position.
fn by_name(stops: &[(&Stop, [bool; 3])]) -> Vec<(Stop, [bool; 3])> {
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut same_name: Vec<Vec<usize>> = Vec::new();
    for (i, (stop, _)) in stops.iter().enumerate() {
        let n = *names.entry(simple(&stop.name)).or_insert_with(|| {
            same_name.push(Vec::new());
            same_name.len() - 1
        });
        same_name[n].push(i);
    }
    let at = |i: usize| (stops[i].0.lat, stops[i].0.lon);
    let mut groups = Vec::new();
    for mut left in same_name {
        while !left.is_empty() {
            let mut group = vec![left.remove(0)];
            let mut looked = 0;
            while looked < group.len() {
                let from = at(group[looked]);
                let (near, far) = left
                    .into_iter()
                    .partition(|&i| distance_m(from, at(i)) < SAME_PLACE_M);
                let near: Vec<usize> = near;
                group.extend(near);
                left = far;
                looked += 1;
            }
            let mean = |of: fn((f64, f64)) -> f64| {
                group.iter().map(|&i| of(at(i))).sum::<f64>() / group.len() as f64
            };
            let first = stops[group[0]].0;
            let mut kinds = [false; 3];
            group.iter().for_each(|&i| add(&mut kinds, stops[i].1));
            let stop = Stop {
                id: first.id.clone(),
                name: first.name.clone(),
                lat: mean(|p| p.0),
                lon: mean(|p| p.1),
                station: String::new(),
            };
            groups.push((stop, kinds));
        }
    }
    groups
}
