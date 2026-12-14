//! The candidate places (targets) from the places file `data/pois-toulouse.json`: the places
//! with an `id` (bars, pubs, beer gardens, cafés, restaurants, metro and bus stations); the
//! others only serve the address search of the page.

use std::path::Path;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::walk::{self, Graph};
use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct Target {
    /// The OSM element or GTFS stop it comes from, such as `node/13013557499`.
    pub id: String,
    /// OSM `key=value` such as `amenity=bar`, or `metro`, `bus`.
    pub category: String,
    pub lat: f64,
    pub lon: f64,
}

/// The places file's version as the middleware gives it (`middleware/data.go`): the first 12
/// hexadecimal digits of the SHA-256 of the file.
pub fn version(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

pub fn load_targets(path: &Path) -> Result<Vec<Target>> {
    let text =
        std::fs::read_to_string(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
    parse_targets(&text).map_err(|e| Error(format!("{}: {e}", path.display())))
}

/// The candidate places of a places file's text, in the file's order.
pub fn parse_targets(text: &str) -> Result<Vec<Target>> {
    let error = |message: String| Error(message);
    let file: Value = serde_json::from_str(text).map_err(|e| error(e.to_string()))?;
    let places = file["places"]
        .as_array()
        .ok_or_else(|| error("no list `places`".to_string()))?;
    let mut targets = Vec::new();
    for (i, place) in places.iter().enumerate() {
        let Some(id) = place["id"].as_str() else {
            continue;
        };
        let field = |name: &str| error(format!("place {i}: no {name}"));
        targets.push(Target {
            id: id.to_string(),
            category: place["category"]
                .as_str()
                .ok_or_else(|| field("category"))?
                .to_string(),
            lat: place["lat"].as_f64().ok_or_else(|| field("lat"))?,
            lon: place["lon"].as_f64().ok_or_else(|| field("lon"))?,
        });
    }
    Ok(targets)
}

/// The walks of at most `max_seconds` between the candidate places, for the zones of
/// `scripts/build-zones.js`: `{id: {id reached: seconds}}`, each place with the others it reaches
/// on foot (itself left out). A place reaching none, or too far from any street, is left out.
pub fn walks_between_places(graph: &Graph, targets: &[Target], max_seconds: u32) -> Value {
    let placed: Vec<walk::Placed> = targets
        .iter()
        .map(|t| (t.lat, t.lon, graph.snap(t.lat, t.lon)))
        .collect();
    let walks = walk::walks_between(graph, &placed, &placed, max_seconds, true);
    let mut all = Map::new();
    for (target, reached) in targets.iter().zip(walks) {
        if reached.is_empty() {
            continue;
        }
        let reached: Map<String, Value> = reached
            .into_iter()
            .map(|(i, seconds)| (targets[i as usize].id.clone(), Value::from(seconds)))
            .collect();
        all.insert(target.id.clone(), Value::Object(reached));
    }
    Value::Object(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place `metres` east of 43.6° N, 1.44° E.
    fn east(id: &str, metres: f64) -> Target {
        Target {
            id: id.to_string(),
            category: "amenity=bar".to_string(),
            lat: 43.6,
            lon: 1.44 + metres / (111_195.0 * 43.6f64.to_radians().cos()),
        }
    }

    #[test]
    fn walks_between_places_by_id() {
        // One street of 1 km, west to east; a fourth place 5 km away, off any street.
        let points = [east("", 0.0), east("", 1000.0)].map(|t| (t.lat, t.lon));
        let graph = Graph::new(&points, &[(0, 1)]);
        let targets = [
            east("a", 0.0),
            east("b", 100.0),
            east("c", 900.0),
            east("far", 5000.0),
        ];
        // 300 s at 5 km/h: 416 m. a and b, 100 m apart (72 s); c alone; far not placed.
        let walks = walks_between_places(&graph, &targets, 300);
        let object = walks.as_object().unwrap();
        assert_eq!(object.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(walks["a"].as_object().unwrap().len(), 1);
        assert!(
            walks["a"]["b"].as_u64().unwrap().abs_diff(72) <= 1,
            "{}",
            walks["a"]["b"]
        );
        assert_eq!(walks["a"]["b"], walks["b"]["a"]);
        // 1 km: c reaches a and b, and they reach it.
        let walks = walks_between_places(&graph, &targets, 1000);
        assert_eq!(walks["c"].as_object().unwrap().len(), 2);
        assert!(walks["a"]["c"].is_u64());
        assert!(walks.get("far").is_none());
    }
}
