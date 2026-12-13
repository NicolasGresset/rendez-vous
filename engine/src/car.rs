//! Driving (decided by the user 2026-12-13): the graph of drivable roads, its costs in
//! milliseconds. At the speed limit (`maxspeed`, else a default per kind of road), as MOTIS: no
//! traffic, no traffic lights; one-way streets kept; turn restrictions ignored (to measure). From
//! a point to its road and back, on foot at the walking speed: one parks, then walks to the door.
//! The 5 min to park are the middleware's.

use crate::osm::Network;
use crate::walk::{Graph, Link, WALK_SPEED};

/// Millimetres per millisecond at a speed in km/h.
fn per_millisecond(km_h: f64) -> f64 {
    km_h * 1_000_000.0 / 3_600_000.0
}

/// The driving graph of a network read from OSM.
pub fn graph(network: &Network) -> Graph {
    let links: Vec<Link> = network
        .car
        .iter()
        .map(|&(a, b, way)| {
            let speed = per_millisecond(way.speed);
            Link {
                a,
                b,
                forward: way.forward.then_some(speed),
                backward: way.backward.then_some(speed),
            }
        })
        .collect();
    // WALK_SPEED is in millimetres per second
    Graph::with_links(&network.points, &links, WALK_SPEED / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::osm::CarWay;
    use crate::walk::{seconds_of, Search};

    #[test]
    fn driven_then_walked_to_the_door() {
        // A road of 1 km eastwards at 50 km/h (72 s); a door 100 m north of its start (72 s on
        // foot at 5 km/h).
        let (lat, lon): (f64, f64) = (43.6, 1.44);
        let metres_east =
            1000.0 / (6_371_008.8 * std::f64::consts::PI / 180.0 * lat.to_radians().cos());
        let metres_north = 100.0 / (6_371_008.8 * std::f64::consts::PI / 180.0);
        let way = CarWay {
            speed: 50.0,
            forward: true,
            backward: true,
        };
        let network = Network {
            points: vec![(lat, lon), (lat, lon + metres_east)],
            segments: Vec::new(),
            bike: Vec::new(),
            car: vec![(0, 1, way)],
        };
        let graph = graph(&network);
        let door = graph.snap(lat + metres_north, lon).unwrap();
        let end = graph.snap(lat, lon + metres_east).unwrap();
        let mut search = Search::default();
        graph.walk(&mut search, &door, u32::MAX - 1);
        let seconds = seconds_of(graph.distance(&search, &door, &end, u32::MAX - 1).unwrap());
        assert!((142..=146).contains(&seconds), "{seconds}");
    }
}
