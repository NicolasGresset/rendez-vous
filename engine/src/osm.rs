//! Reading the ways a pedestrian, a cyclist or a driver may use from an OpenStreetMap extract
//! (`.osm.pbf`).
//!
//! OSM has three kinds of elements: nodes (a point: id, latitude, longitude, tags), ways (an
//! ordered list of node ids, with tags such as `highway=footway`) and relations (not used here).
//! A street is a way; two streets meet where they share a node. The file lists the nodes first,
//! then the ways: the ways are read in a first pass, to know which nodes are needed, then the
//! nodes in a second pass, to keep only their coordinates.

use std::collections::HashMap;
use std::path::Path;

use osmpbf::{Element, ElementReader};

use crate::{Error, Result};

/// `highway` values a pedestrian may not use, even with no other tag saying so.
const NOT_FOR_WALKING: [&str; 11] = [
    "motorway",
    "motorway_link",
    "trunk",
    "trunk_link",
    "construction",
    "proposed",
    "abandoned",
    "raceway",
    "bus_guideway",
    "busway",
    "escape",
];

/// Whether a way may be walked, from its tags: any `highway` but those above, unless `foot` or
/// `access` forbids it; `foot=yes` (or `designated`, `permissive`) allows any `highway`.
pub fn walkable<'a>(tags: impl IntoIterator<Item = (&'a str, &'a str)>) -> bool {
    let (mut highway, mut foot, mut access) = (None, None, None);
    for (key, value) in tags {
        match key {
            "highway" => highway = Some(value),
            "foot" => foot = Some(value),
            "access" => access = Some(value),
            _ => {}
        }
    }
    let Some(highway) = highway else {
        return false;
    };
    match foot {
        Some("yes" | "designated" | "permissive") => return true,
        Some("no" | "private" | "use_sidepath") => return false,
        _ => {}
    }
    !NOT_FOR_WALKING.contains(&highway) && !matches!(access, Some("no" | "private"))
}

/// `highway` values a cyclist may not use, even with no other tag saying so (stairs: decided by
/// the user 2026-12-13).
const NOT_FOR_CYCLING: [&str; 14] = [
    "motorway",
    "motorway_link",
    "trunk",
    "trunk_link",
    "steps",
    "construction",
    "proposed",
    "abandoned",
    "raceway",
    "bus_guideway",
    "busway",
    "escape",
    "elevator",
    "corridor",
];

/// `highway` values meant for pedestrians: ridden more slowly unless `bicycle` allows bikes.
const FOR_PEDESTRIANS: [&str; 5] = ["footway", "pedestrian", "path", "bridleway", "platform"];

/// A way a cyclist may use: slowly (among pedestrians), and in which directions (one-way streets
/// are kept, but not for bikes allowed both ways).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BikeWay {
    pub slow: bool,
    pub forward: bool,
    pub backward: bool,
}

/// Whether and how a way may be cycled, from its tags: any `highway` but those above, unless
/// `bicycle` or `access` forbids it (`bicycle=yes`, `designated` or `permissive` allows any but
/// stairs and motorways); among pedestrians (or `bicycle=dismount`), slowly. One-way: `oneway`,
/// or a roundabout, unless `oneway:bicycle=no` or a contraflow lane (`cycleway…=opposite…`,
/// `cycleway:…:oneway=no` or `-1`); `oneway:bicycle` wins over `oneway`.
pub fn cyclable<'a>(tags: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<BikeWay> {
    let (mut highway, mut bicycle, mut access, mut motorroad) = (None, None, None, false);
    let (mut oneway, mut oneway_bicycle, mut roundabout, mut contraflow) =
        (None, None, false, false);
    for (key, value) in tags {
        match key {
            "highway" => highway = Some(value),
            "bicycle" => bicycle = Some(value),
            "access" => access = Some(value),
            "motorroad" => motorroad = value == "yes",
            "oneway" => oneway = Some(value),
            "oneway:bicycle" => oneway_bicycle = Some(value),
            "junction" => roundabout = matches!(value, "roundabout" | "circular"),
            // A contraflow lane: cycleway=opposite…, cycleway:left:oneway=-1…
            _ if key.starts_with("cycleway")
                && (value.starts_with("opposite")
                    || key.ends_with(":oneway") && matches!(value, "no" | "-1")) =>
            {
                contraflow = true;
            }
            _ => {}
        }
    }
    let highway = highway?;
    if NOT_FOR_CYCLING.contains(&highway) {
        return None;
    }
    let allowed = matches!(bicycle, Some("yes" | "designated" | "permissive"));
    if matches!(bicycle, Some("no" | "private" | "use_sidepath"))
        || !allowed && (matches!(access, Some("no" | "private")) || motorroad)
    {
        return None;
    }
    let slow = bicycle == Some("dismount") || !allowed && FOR_PEDESTRIANS.contains(&highway);
    let (forward, backward) = match oneway_bicycle.or(oneway) {
        _ if oneway_bicycle == Some("no") || contraflow => (true, true),
        Some("yes" | "true" | "1") => (true, false),
        Some("-1" | "reverse") => (false, true),
        Some("no" | "false" | "0") => (true, true),
        _ => (true, !roundabout),
    };
    Some(BikeWay {
        slow,
        forward,
        backward,
    })
}

/// The roads a car may use, and their speed when OSM gives none, in km/h (decided by the user
/// 2026-12-13: speed limits, as MOTIS; links below their road's speed).
const CAR_ROADS: [(&str, f64); 16] = [
    ("motorway", 130.0),
    ("motorway_link", 90.0),
    ("trunk", 110.0),
    ("trunk_link", 70.0),
    ("primary", 80.0),
    ("primary_link", 50.0),
    ("secondary", 70.0),
    ("secondary_link", 50.0),
    ("tertiary", 50.0),
    ("tertiary_link", 50.0),
    ("unclassified", 30.0),
    ("residential", 30.0),
    ("road", 30.0),
    ("living_street", 20.0),
    ("service", 20.0),
    ("track", 20.0),
];

/// A way a car may use: its speed in km/h, and in which directions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarWay {
    pub speed: f64,
    pub forward: bool,
    pub backward: bool,
}

/// Whether and how a way may be driven, from its tags: the roads above (a `track` only where cars
/// are allowed), unless `motorcar`, `motor_vehicle`, `vehicle` or `access` (the first given, in
/// this order) says `no`, `private`, `agricultural` or `forestry`; at `maxspeed` when readable,
/// else the road's default. One-way: `oneway`, a roundabout, a motorway (and its links) unless
/// `oneway=no`. No turn restrictions (decided by the user 2026-12-13, to measure).
pub fn drivable<'a>(tags: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<CarWay> {
    let (mut highway, mut maxspeed, mut oneway, mut roundabout) = (None, None, None, false);
    let (mut motorcar, mut motor_vehicle, mut vehicle, mut access) = (None, None, None, None);
    for (key, value) in tags {
        match key {
            "highway" => highway = Some(value),
            "maxspeed" => maxspeed = Some(value),
            "oneway" => oneway = Some(value),
            "junction" => roundabout = matches!(value, "roundabout" | "circular"),
            "motorcar" => motorcar = Some(value),
            "motor_vehicle" => motor_vehicle = Some(value),
            "vehicle" => vehicle = Some(value),
            "access" => access = Some(value),
            _ => {}
        }
    }
    let highway = highway?;
    let &(_, default) = CAR_ROADS.iter().find(|(road, _)| *road == highway)?;
    match motorcar.or(motor_vehicle).or(vehicle).or(access) {
        Some("no" | "private" | "agricultural" | "forestry") => return None,
        Some("yes" | "permissive" | "designated" | "destination") => {}
        _ if highway == "track" => return None,
        _ => {}
    }
    let speed = maxspeed.and_then(speed_limit).unwrap_or(default);
    let one_way_road = roundabout || highway.starts_with("motorway");
    let (forward, backward) = match oneway {
        Some("yes" | "true" | "1") => (true, false),
        Some("-1" | "reverse") => (false, true),
        Some("no" | "false" | "0") => (true, true),
        _ => (true, !one_way_road),
    };
    Some(CarWay {
        speed,
        forward,
        backward,
    })
}

/// A `maxspeed` value in km/h: a number (`50`, `30;50`: the first), in mph, or a French zone
/// (`FR:urban`, `FR:zone30`…); `None` for anything else (`signals`, `none`…).
fn speed_limit(value: &str) -> Option<f64> {
    let value = value.split(';').next()?.trim();
    match value {
        "FR:urban" => return Some(50.0),
        "FR:rural" => return Some(80.0),
        "FR:motorway" => return Some(130.0),
        "FR:zone30" => return Some(30.0),
        "FR:zone20" | "FR:living_street" => return Some(20.0),
        "FR:walk" => return Some(6.0),
        _ => {}
    }
    let (number, factor) = match value.strip_suffix("mph") {
        Some(number) => (number.trim(), 1.609_344),
        None => (value, 1.0),
    };
    let speed = number.parse::<f64>().ok()? * factor;
    (speed > 0.0).then_some(speed)
}

/// The network as read: points (latitude, longitude), the walkable segments (one per pair of
/// consecutive nodes of a walkable way), the cyclable and the drivable ones, each with its way's
/// rules.
pub struct Network {
    pub points: Vec<(f64, f64)>,
    pub segments: Vec<(u32, u32)>,
    pub bike: Vec<(u32, u32, BikeWay)>,
    pub car: Vec<(u32, u32, CarWay)>,
}

/// Reads the walkable, cyclable and drivable ways in one go (two passes over the file).
pub fn read(path: &Path) -> Result<Network> {
    let osm_error = |e: osmpbf::Error| Error(format!("{}: {}", path.display(), e));

    // First pass: the ways, as lists of node ids, with what they allow.
    type Way = (Vec<i64>, bool, Option<BikeWay>, Option<CarWay>);
    let mut ways: Vec<Way> = Vec::new();
    ElementReader::from_path(path)
        .map_err(osm_error)?
        .for_each(|element| {
            if let Element::Way(way) = element {
                let (walk, bike, car) = (
                    walkable(way.tags()),
                    cyclable(way.tags()),
                    drivable(way.tags()),
                );
                if walk || bike.is_some() || car.is_some() {
                    ways.push((way.refs().collect(), walk, bike, car));
                }
            }
        })
        .map_err(osm_error)?;

    // Each needed node gets an index, in the order first met; its coordinates come next.
    let mut index: HashMap<i64, u32> = HashMap::new();
    for &id in ways.iter().flat_map(|(refs, ..)| refs) {
        let next = index.len() as u32;
        index.entry(id).or_insert(next);
    }
    let mut points = vec![(f64::NAN, f64::NAN); index.len()];
    ElementReader::from_path(path)
        .map_err(osm_error)?
        .for_each(|element| {
            let (id, lat, lon) = match element {
                Element::DenseNode(node) => (node.id(), node.lat(), node.lon()),
                Element::Node(node) => (node.id(), node.lat(), node.lon()),
                _ => return,
            };
            if let Some(&i) = index.get(&id) {
                points[i as usize] = (lat, lon);
            }
        })
        .map_err(osm_error)?;

    // A way may cross the border of the extract: its nodes outside have no coordinates.
    let known = |id: &i64| !points[index[id] as usize].0.is_nan();
    let (mut segments, mut bike, mut car) = (Vec::new(), Vec::new(), Vec::new());
    for (refs, walk, cycle, drive) in &ways {
        for pair in refs.windows(2) {
            if known(&pair[0]) && known(&pair[1]) && pair[0] != pair[1] {
                let (a, b) = (index[&pair[0]], index[&pair[1]]);
                if *walk {
                    segments.push((a, b));
                }
                if let Some(way) = cycle {
                    bike.push((a, b, *way));
                }
                if let Some(way) = drive {
                    car.push((a, b, *way));
                }
            }
        }
    }
    Ok(Network {
        points,
        segments,
        bike,
        car,
    })
}

#[cfg(test)]
mod tests {
    use super::{cyclable, drivable, speed_limit, walkable, BikeWay, CarWay};

    #[test]
    fn walkable_ways() {
        assert!(walkable([("highway", "footway")]));
        assert!(walkable([("highway", "residential"), ("name", "Rue X")]));
        assert!(walkable([("highway", "primary"), ("oneway", "yes")]));
        assert!(!walkable([("building", "yes")]));
        assert!(!walkable([("highway", "motorway")]));
        assert!(!walkable([("highway", "service"), ("access", "private")]));
        assert!(!walkable([("highway", "cycleway"), ("foot", "no")]));
        assert!(walkable([("highway", "trunk"), ("foot", "yes")]));
        assert!(walkable([
            ("highway", "service"),
            ("access", "private"),
            ("foot", "permissive")
        ]));
    }

    #[test]
    fn cyclable_ways() {
        let way = |slow, forward, backward| {
            Some(BikeWay {
                slow,
                forward,
                backward,
            })
        };
        assert_eq!(
            cyclable([("highway", "residential")]),
            way(false, true, true)
        );
        assert_eq!(cyclable([("highway", "cycleway")]), way(false, true, true));
        assert_eq!(cyclable([("building", "yes")]), None);
        // Forbidden: stairs (even allowed), motorways, bicycle=no, private ways, motorroads
        assert_eq!(cyclable([("highway", "steps"), ("bicycle", "yes")]), None);
        assert_eq!(cyclable([("highway", "trunk")]), None);
        assert_eq!(cyclable([("highway", "primary"), ("bicycle", "no")]), None);
        assert_eq!(
            cyclable([("highway", "service"), ("access", "private")]),
            None
        );
        assert_eq!(
            cyclable([("highway", "primary"), ("motorroad", "yes")]),
            None
        );
        assert_eq!(
            cyclable([
                ("highway", "service"),
                ("access", "no"),
                ("bicycle", "designated")
            ]),
            way(false, true, true)
        );
        // Among pedestrians, slowly, unless bikes are allowed
        assert_eq!(cyclable([("highway", "pedestrian")]), way(true, true, true));
        assert_eq!(
            cyclable([("highway", "footway"), ("footway", "sidewalk")]),
            way(true, true, true)
        );
        assert_eq!(
            cyclable([("highway", "footway"), ("bicycle", "yes")]),
            way(false, true, true)
        );
        assert_eq!(
            cyclable([("highway", "residential"), ("bicycle", "dismount")]),
            way(true, true, true)
        );
        // One-way streets, and their exceptions for bikes
        assert_eq!(
            cyclable([("highway", "residential"), ("oneway", "yes")]),
            way(false, true, false)
        );
        assert_eq!(
            cyclable([("highway", "residential"), ("oneway", "-1")]),
            way(false, false, true)
        );
        assert_eq!(
            cyclable([("highway", "primary"), ("junction", "roundabout")]),
            way(false, true, false)
        );
        assert_eq!(
            cyclable([
                ("highway", "residential"),
                ("oneway", "yes"),
                ("oneway:bicycle", "no")
            ]),
            way(false, true, true)
        );
        assert_eq!(
            cyclable([
                ("highway", "residential"),
                ("oneway", "yes"),
                ("cycleway", "opposite_lane")
            ]),
            way(false, true, true)
        );
        assert_eq!(
            cyclable([
                ("highway", "residential"),
                ("oneway", "yes"),
                ("cycleway:left", "lane"),
                ("cycleway:left:oneway", "-1")
            ]),
            way(false, true, true)
        );
        assert_eq!(
            cyclable([
                ("highway", "residential"),
                ("oneway", "yes"),
                ("cycleway:right", "lane")
            ]),
            way(false, true, false)
        );
        assert_eq!(
            cyclable([("highway", "residential"), ("oneway:bicycle", "yes")]),
            way(false, true, false)
        );
    }

    #[test]
    fn drivable_ways() {
        let way = |speed, forward, backward| {
            Some(CarWay {
                speed,
                forward,
                backward,
            })
        };
        // The road's default speed, else maxspeed
        assert_eq!(
            drivable([("highway", "residential")]),
            way(30.0, true, true)
        );
        assert_eq!(drivable([("highway", "primary")]), way(80.0, true, true));
        assert_eq!(
            drivable([("highway", "primary"), ("maxspeed", "50")]),
            way(50.0, true, true)
        );
        assert_eq!(
            drivable([("highway", "tertiary"), ("maxspeed", "FR:zone30")]),
            way(30.0, true, true)
        );
        assert_eq!(
            drivable([("highway", "tertiary"), ("maxspeed", "signals")]),
            way(50.0, true, true)
        );
        // Not for cars
        for highway in [
            "footway",
            "pedestrian",
            "cycleway",
            "path",
            "steps",
            "busway",
            "construction",
        ] {
            assert_eq!(drivable([("highway", highway)]), None, "{highway}");
        }
        assert_eq!(drivable([("building", "yes")]), None);
        assert_eq!(drivable([("highway", "track")]), None);
        assert_eq!(
            drivable([("highway", "track"), ("motor_vehicle", "yes")]),
            way(20.0, true, true)
        );
        assert_eq!(
            drivable([("highway", "service"), ("access", "private")]),
            None
        );
        assert_eq!(
            drivable([
                ("highway", "residential"),
                ("motor_vehicle", "agricultural")
            ]),
            None
        );
        assert_eq!(
            drivable([
                ("highway", "service"),
                ("access", "no"),
                ("motorcar", "yes")
            ]),
            way(20.0, true, true)
        );
        assert_eq!(
            drivable([("highway", "residential"), ("access", "destination")]),
            way(30.0, true, true)
        );
        // One-way streets, no exception for cars
        assert_eq!(
            drivable([
                ("highway", "residential"),
                ("oneway", "yes"),
                ("oneway:bicycle", "no")
            ]),
            way(30.0, true, false)
        );
        assert_eq!(
            drivable([("highway", "residential"), ("oneway", "-1")]),
            way(30.0, false, true)
        );
        assert_eq!(drivable([("highway", "motorway")]), way(130.0, true, false));
        assert_eq!(
            drivable([("highway", "motorway"), ("oneway", "no")]),
            way(130.0, true, true)
        );
        assert_eq!(
            drivable([("highway", "primary"), ("junction", "roundabout")]),
            way(80.0, true, false)
        );
    }

    #[test]
    fn speed_limits() {
        assert_eq!(speed_limit("30"), Some(30.0));
        assert_eq!(speed_limit("30;50"), Some(30.0));
        assert_eq!(speed_limit("FR:urban"), Some(50.0));
        assert_eq!(speed_limit("FR:rural"), Some(80.0));
        assert!((speed_limit("20 mph").unwrap() - 32.19).abs() < 0.01);
        assert_eq!(speed_limit("none"), None);
        assert_eq!(speed_limit("0"), None);
    }
}
