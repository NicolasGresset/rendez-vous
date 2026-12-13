//! Reading the ways a pedestrian or a cyclist may use from an OpenStreetMap extract (`.osm.pbf`).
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

/// The network as read: points (latitude, longitude), the walkable segments (one per pair of
/// consecutive nodes of a walkable way) and the cyclable ones, each with its way's rules.
pub struct Network {
    pub points: Vec<(f64, f64)>,
    pub segments: Vec<(u32, u32)>,
    pub bike: Vec<(u32, u32, BikeWay)>,
}

/// Reads the walkable and cyclable ways in one go (two passes over the file).
pub fn read(path: &Path) -> Result<Network> {
    let osm_error = |e: osmpbf::Error| Error(format!("{}: {}", path.display(), e));

    // First pass: the ways, as lists of node ids, with what they allow.
    let mut ways: Vec<(Vec<i64>, bool, Option<BikeWay>)> = Vec::new();
    ElementReader::from_path(path)
        .map_err(osm_error)?
        .for_each(|element| {
            if let Element::Way(way) = element {
                let (walk, bike) = (walkable(way.tags()), cyclable(way.tags()));
                if walk || bike.is_some() {
                    ways.push((way.refs().collect(), walk, bike));
                }
            }
        })
        .map_err(osm_error)?;

    // Each needed node gets an index, in the order first met; its coordinates come next.
    let mut index: HashMap<i64, u32> = HashMap::new();
    for &id in ways.iter().flat_map(|(refs, _, _)| refs) {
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
    let (mut segments, mut bike) = (Vec::new(), Vec::new());
    for (refs, walk, cycle) in &ways {
        for pair in refs.windows(2) {
            if known(&pair[0]) && known(&pair[1]) && pair[0] != pair[1] {
                let (a, b) = (index[&pair[0]], index[&pair[1]]);
                if *walk {
                    segments.push((a, b));
                }
                if let Some(way) = cycle {
                    bike.push((a, b, *way));
                }
            }
        }
    }
    Ok(Network {
        points,
        segments,
        bike,
    })
}

#[cfg(test)]
mod tests {
    use super::{cyclable, walkable, BikeWay};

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
}
