//! The zones: the bars, the cafés and the restaurants, each kind apart, grouped so that no two
//! places of a zone are more than 5 minutes apart on foot (`docs/evaluation.md` § Clusters).

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};

use super::text::{by_name, street_name};
use super::{distance_m, Entry, Zone};
use crate::engine::PlaceType;
use crate::places::walks;
use crate::walk::Graph;

/// No two places of a zone are further apart than this on foot, either way, in seconds.
const WALK: u32 = 5 * 60;

struct Group {
    /// Indices in the places, the first by its place in the file first.
    members: Vec<usize>,
    /// The place nearest to the middle: a real one, reachable, unlike the middle.
    center: usize,
    name: String,
}

/// Groups the places into zones, each place given the index of its own.
pub fn make(places: &mut [Entry], graph: &Graph) -> Vec<Zone> {
    let of_type = |kind| {
        let matching = places.iter().enumerate();
        matching.filter(move |(_, p)| PlaceType::of_category(&p.category) == Some(kind))
    };
    let stations: Vec<usize> = of_type(PlaceType::Station).map(|(i, _)| i).collect();
    let mut zones = Vec::new();
    let mut zone_of = Vec::new();
    for kind in PlaceType::ALL {
        if kind == PlaceType::Station {
            continue;
        }
        let members: Vec<usize> = of_type(kind).map(|(i, _)| i).collect();
        let positions: Vec<(f64, f64)> = members.iter().map(|&i| places[i].position()).collect();
        let mut groups: Vec<Group> = cluster(&walks(graph, &positions, WALK), WALK)
            .into_iter()
            .map(|group| {
                let members: Vec<usize> = group.into_iter().map(|m| members[m]).collect();
                Group {
                    center: center(&members, places),
                    members,
                    name: String::new(),
                }
            })
            .collect();
        name(&mut groups, &stations, places);
        // Their order does not depend on how they were made
        groups.sort_by(|a, b| {
            let (p, q) = (places[a.center].position(), places[b.center].position());
            by_name(&a.name, &b.name)
                .then(p.0.total_cmp(&q.0))
                .then(p.1.total_cmp(&q.1))
        });
        let sizes: Vec<usize> = groups.iter().map(|g| g.members.len()).collect();
        println!(
            "{}: {} places in {} zones, the largest of {}",
            kind.name(),
            members.len(),
            groups.len(),
            sizes.iter().max().unwrap_or(&0)
        );
        for group in groups {
            zone_of.extend(group.members.iter().map(|&i| (i, zones.len() as u32)));
            let (lat, lon) = places[group.center].position();
            zones.push(Zone {
                kind: kind.name(),
                name: group.name,
                lat,
                lon,
            });
        }
    }
    for (i, zone) in zone_of {
        places[i].zone = Some(zone);
    }
    zones
}

/// Complete linkage: from one group per place, the two groups whose longest walk once together is
/// the shortest become one, as long as it stays within `limit`. Unlike chaining places near each
/// other, it cannot run away along a street of bars. `walks`: for each place, those it reaches
/// and in how long. Two pairs equal: the first places of the file first.
fn cluster(walks: &[Vec<(u32, u32)>], limit: u32) -> Vec<Vec<usize>> {
    let reached: Vec<HashMap<usize, u32>> = walks
        .iter()
        .map(|walks| {
            walks
                .iter()
                .map(|&(to, time)| (to as usize, time))
                .collect()
        })
        .collect();
    // For each group, named by its first place, the longest walk with each group it may join,
    // both ways; and all these pairs, sorted
    let mut longest: Vec<HashMap<usize, u32>> = vec![HashMap::new(); walks.len()];
    let mut pairs = BTreeSet::new();
    for (i, others) in reached.iter().enumerate() {
        for (&j, &there) in others.iter().filter(|(&j, _)| i < j) {
            let Some(&back) = reached[j].get(&i) else {
                continue;
            };
            let time = there.max(back);
            if time <= limit {
                longest[i].insert(j, time);
                longest[j].insert(i, time);
                pairs.insert((time, i, j));
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = (0..walks.len()).map(|i| vec![i]).collect();
    let pair = |time, a: usize, b: usize| (time, a.min(b), a.max(b));
    while let Some((_, i, j)) = pairs.pop_first() {
        let joined = std::mem::take(&mut groups[j]);
        groups[i].extend(joined);
        // What either could join, only both together still may, and their longest walk is the
        // longer of the two
        let (of_i, of_j) = (
            std::mem::take(&mut longest[i]),
            std::mem::take(&mut longest[j]),
        );
        for (&k, &time) in &of_i {
            pairs.remove(&pair(time, i, k));
            longest[k].remove(&i);
        }
        for (&k, &time) in &of_j {
            pairs.remove(&pair(time, j, k));
            longest[k].remove(&j);
        }
        for (k, time) in of_i {
            if let Some(&other) = of_j.get(&k) {
                let time = time.max(other);
                longest[i].insert(k, time);
                longest[k].insert(i, time);
                pairs.insert(pair(time, i, k));
            }
        }
    }
    groups.retain(|group| !group.is_empty());
    groups
}

fn center(members: &[usize], places: &[Entry]) -> usize {
    let count = members.len() as f64;
    let mean = |of: fn(&Entry) -> f64| members.iter().map(|&i| of(&places[i])).sum::<f64>() / count;
    let middle = (mean(|p| p.lat), mean(|p| p.lon));
    closest(middle, members, places)
        .expect("a group has a place")
        .0
}

/// The closest of some places to a point and its distance, the first one if several are.
fn closest(point: (f64, f64), among: &[usize], places: &[Entry]) -> Option<(usize, f64)> {
    let distances = among
        .iter()
        .map(|&i| (i, distance_m(point, places[i].position())));
    distances.min_by(|a, b| a.1.total_cmp(&b.1))
}

/// A lone place's zone has its name. Any other has the name of the station closest to its center;
/// of several zones on one station, the closest keeps the name, the others take their street with
/// the most places that no zone has taken, or else the station's name and a number.
fn name(groups: &mut [Group], stations: &[usize], places: &[Entry]) {
    let mut by_station: Vec<(&str, Vec<(usize, f64)>)> = Vec::new();
    for (g, group) in groups.iter_mut().enumerate() {
        let closest = closest(places[group.center].position(), stations, places);
        match closest.filter(|_| group.members.len() > 1) {
            Some((station, distance)) => {
                let name = places[station].name.as_str();
                match by_station.iter_mut().find(|(known, _)| *known == name) {
                    Some((_, zones)) => zones.push((g, distance)),
                    None => by_station.push((name, vec![(g, distance)])),
                }
            }
            // Alone, or in a city without stations
            None => group.name = places[group.center].name.clone(),
        }
    }
    let mut used: HashSet<String> = by_station.iter().map(|s| s.0.to_string()).collect();
    by_station.sort_by(|a, b| by_name(a.0, b.0));
    for (station, mut zones) in by_station {
        zones.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (rank, (g, _)) in zones.into_iter().enumerate() {
            groups[g].name = if rank == 0 {
                station.to_string()
            } else {
                let mut streets = streets(&groups[g].members, places).into_iter();
                let free = streets.find(|street| !used.contains(*street));
                free.map_or_else(|| format!("{station} {}", rank + 1), str::to_string)
            };
            used.insert(groups[g].name.clone());
        }
    }
}

/// The streets of some places, those with the most of them first.
fn streets<'a>(members: &[usize], places: &'a [Entry]) -> Vec<&'a str> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for &i in members {
        let street = places[i].street.as_deref().map_or("", street_name);
        if !street.is_empty() {
            *counts.entry(street).or_default() += 1;
        }
    }
    let mut streets: Vec<(&str, usize)> = counts.into_iter().collect();
    streets.sort_by(|a, b| {
        Reverse(a.1)
            .cmp(&Reverse(b.1))
            .then_with(|| by_name(a.0, b.0))
    });
    streets.into_iter().map(|(street, _)| street).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Walks both ways between places, from their times.
    fn walks(count: usize, pairs: &[(u32, u32, u32)]) -> Vec<Vec<(u32, u32)>> {
        let mut walks = vec![Vec::new(); count];
        for &(a, b, time) in pairs {
            walks[a as usize].push((b, time));
            walks[b as usize].push((a, time));
        }
        walks
    }

    #[test]
    fn places_of_a_zone_are_all_within_the_limit() {
        // A street: each place 200 s from the next, 400 from the one after: no chain
        let street = walks(4, &[(0, 1, 200), (1, 2, 200), (2, 3, 200)]);
        assert_eq!(cluster(&street, 300), [vec![0, 1], vec![2, 3]]);
        // The closest pair first, though it leaves the first place alone
        let closer = walks(3, &[(0, 1, 200), (1, 2, 100)]);
        assert_eq!(cluster(&closer, 300), [vec![0], vec![1, 2]]);
        // The longest walk of a group counts: 280 s to the first two, more than between the others
        let four = walks(4, &[(0, 1, 100), (0, 2, 250), (1, 2, 280), (2, 3, 260)]);
        assert_eq!(cluster(&four, 300), [vec![0, 1], vec![2, 3]]);
        // The limit itself is allowed, one way longer than the other counts
        assert_eq!(cluster(&walks(2, &[(0, 1, 300)]), 300), [vec![0, 1]]);
        let one_way = vec![vec![(1, 100)], vec![(0, 301)]];
        assert_eq!(cluster(&one_way, 300), [vec![0], vec![1]]);
        let unreachable = vec![vec![(1, 100)], vec![]];
        assert_eq!(cluster(&unreachable, 300), [vec![0], vec![1]]);
        assert!(cluster(&[], 300).is_empty());
    }

    fn entry(name: &str, street: &str, north: f64) -> Entry {
        Entry {
            name: name.into(),
            street: Some(street.into()),
            lat: 43.6 + north / 111_195.0,
            lon: 1.44,
            ..Entry::default()
        }
    }

    #[test]
    fn zones_of_one_station_take_a_street_each() {
        let places = [
            entry("Capitole", "", 0.0),
            entry("a", "1 Rue A", 100.0),
            entry("b", "2 bis Rue A", 110.0),
            entry("c", "1 Rue A", 200.0),
            entry("d", "3 Rue A", 210.0),
            entry("e", "1 Rue A", 300.0),
            entry("f", "2 Rue B", 310.0),
            entry("g", "2 Rue B", 320.0),
            entry("h", "1 Rue A", 400.0),
            entry("i", "1 Rue A", 410.0),
            entry("j", "1 Rue A", 500.0),
        ];
        let zones = [vec![8, 9], vec![5, 6, 7], vec![1, 2], vec![3, 4], vec![10]];
        let mut groups: Vec<Group> = zones
            .into_iter()
            .map(|members| Group {
                center: members[0],
                members,
                name: String::new(),
            })
            .collect();
        name(&mut groups, &[0], &places);
        let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Capitole 4", "Rue B", "Capitole", "Rue A", "j"]);
        name(&mut groups, &[], &places);
        assert_eq!(groups[0].name, "h", "no station");
    }
}
