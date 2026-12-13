//! Cycling (decided by the user 2026-12-13): the graph of cyclable ways, its costs in
//! milliseconds. 15 km/h, as MOTIS; 11 km/h among pedestrians (footways, pedestrian streets,
//! paths) unless bikes are allowed there; one-way streets kept but for contraflow lanes; no
//! stairs (`osm::cyclable`). No slope: Toulouse is rather flat, and MOTIS has none either.

use crate::osm::Network;
use crate::walk::{Graph, Link};

/// 15 km/h, in millimetres per millisecond.
pub const SPEED: f64 = 15_000_000.0 / 3_600_000.0;

/// 11 km/h among pedestrians, and off the graph (to and from the street).
pub const SLOW_SPEED: f64 = 11_000_000.0 / 3_600_000.0;

/// The cycling graph of a network read from OSM.
pub fn graph(network: &Network) -> Graph {
    let links: Vec<Link> = network
        .bike
        .iter()
        .map(|&(a, b, way)| {
            let speed = if way.slow { SLOW_SPEED } else { SPEED };
            Link {
                a,
                b,
                forward: way.forward.then_some(speed),
                backward: way.backward.then_some(speed),
            }
        })
        .collect();
    Graph::with_links(&network.points, &links, SLOW_SPEED)
}

/// Seconds for a cost in milliseconds, rounded up.
pub fn seconds(milliseconds: u32) -> u32 {
    milliseconds.div_ceil(1000)
}

/// Milliseconds in a number of seconds.
pub fn reach(seconds: u32) -> u32 {
    seconds * 1000
}
