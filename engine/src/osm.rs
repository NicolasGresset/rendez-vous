//! Reading the ways a pedestrian may use from an OpenStreetMap extract (`.osm.pbf`).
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

/// The walkable network as read: points (latitude, longitude) and segments between two points,
/// one per pair of consecutive nodes of a walkable way.
pub struct Network {
    pub points: Vec<(f64, f64)>,
    pub segments: Vec<(u32, u32)>,
}

pub fn read_walkable(path: &Path) -> Result<Network> {
    let osm_error = |e: osmpbf::Error| Error(format!("{}: {}", path.display(), e));

    // First pass: the walkable ways, as lists of node ids.
    let mut ways: Vec<Vec<i64>> = Vec::new();
    ElementReader::from_path(path)
        .map_err(osm_error)?
        .for_each(|element| {
            if let Element::Way(way) = element {
                if walkable(way.tags()) {
                    ways.push(way.refs().collect());
                }
            }
        })
        .map_err(osm_error)?;

    // Each needed node gets an index, in the order first met; its coordinates come next.
    let mut index: HashMap<i64, u32> = HashMap::new();
    for &id in ways.iter().flatten() {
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
    let mut segments = Vec::new();
    for way in &ways {
        for pair in way.windows(2) {
            if known(&pair[0]) && known(&pair[1]) && pair[0] != pair[1] {
                segments.push((index[&pair[0]], index[&pair[1]]));
            }
        }
    }
    Ok(Network { points, segments })
}

#[cfg(test)]
mod tests {
    use super::walkable;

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
}
