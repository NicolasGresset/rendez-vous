//! The candidate places (targets) from the places file `data/pois-toulouse.json`: the places
//! with an `id` (bars, pubs, beer gardens, cafés, restaurants, metro and bus stations); the
//! others only serve the address search of the page. Also the zones (`build::zones`:
//! places within a short walk of each other) and the dates of the file's sources.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::engine::PlaceType;
use crate::walk::{self, Graph};
use crate::{Error, Result};

#[derive(Debug, Clone, Default)]
pub struct Target {
    /// The OSM element or GTFS stop it comes from, such as `node/13013557499`.
    pub id: String,
    /// OSM `key=value` such as `amenity=bar`, or `metro`, `bus`.
    pub category: String,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    /// Index in `Places::zones`; `None` for a station (each station is a zone of its own).
    pub zone: Option<u32>,
    /// As far as it is known, empty otherwise.
    pub street: String,
    pub postcode: String,
    pub city: String,
}

/// A group of places of one type within a short walk of each other (`docs/evaluation.md` §
/// Zones).
#[derive(Debug, Clone)]
pub struct Zone {
    pub kind: PlaceType,
    pub name: String,
    /// Indices in `Places::targets`, in the file's order.
    pub members: Vec<u32>,
}

/// What the engine keeps of the places file.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub targets: Vec<Target>,
    pub zones: Vec<Zone>,
    /// The dates of the extracts the file was built from (`osm`, `gtfs`, `addresses`), given
    /// with the answers.
    pub sources: Map<String, Value>,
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

/// The candidate places of a places file's text, in the file's order, their zones not checked.
pub fn parse_targets(text: &str) -> Result<Vec<Target>> {
    targets_of(&read(text)?)
}

fn read(text: &str) -> Result<Value> {
    serde_json::from_str(text).map_err(|e| Error(e.to_string()))
}

/// The candidate places, the zones and the sources of a places file's text. The file comes from
/// the repository, but a broken one must stop the start-up rather than give wrong proposals: a
/// position out of bounds, an id twice, a zone of a wrong kind or without places, a candidate
/// (but a station) without zone are refused.
pub fn parse(text: &str) -> Result<Places> {
    let error = |message: String| Error(message);
    let file = read(text)?;
    let mut sources = Map::new();
    if let Some(given) = file.get("sources") {
        for (name, date) in given.as_object().ok_or(error("bad `sources`".into()))? {
            if !date.is_string() {
                return Err(error(format!("source {name}: not a string")));
            }
            sources.insert(name.clone(), date.clone());
        }
    }
    let mut zones = Vec::new();
    for (i, zone) in file["zones"].as_array().into_iter().flatten().enumerate() {
        let kind = zone["kind"].as_str().and_then(PlaceType::parse);
        let position = (zone["lat"].as_f64(), zone["lon"].as_f64());
        match (kind, position) {
            (Some(kind), (Some(lat), Some(lon)))
                if kind != PlaceType::Station && within_bounds(lat, lon) =>
            {
                zones.push(Zone {
                    kind,
                    name: zone["name"].as_str().unwrap_or("").to_string(),
                    members: Vec::new(),
                })
            }
            _ => return Err(error(format!("zone {i}: kind or position invalid"))),
        }
    }
    let targets = targets_of(&file)?;
    for (t, target) in targets.iter().enumerate() {
        let id = &target.id;
        let kind = PlaceType::of_category(&target.category);
        match (target.zone, kind) {
            (Some(z), _) if z as usize >= zones.len() => {
                return Err(error(format!("place {id}: zone invalid")))
            }
            (Some(z), Some(kind)) if zones[z as usize].kind != kind => {
                return Err(error(format!("place {id}: zone of another kind")))
            }
            (Some(z), Some(_)) => zones[z as usize].members.push(t as u32),
            (None, Some(kind)) if kind != PlaceType::Station => {
                return Err(error(format!("place {id}: a {} without zone", kind.name())))
            }
            _ => {}
        }
    }
    if let Some((i, zone)) = zones.iter().enumerate().find(|(_, z)| z.members.is_empty()) {
        return Err(error(format!("zone {i} ({}) has no place", zone.name)));
    }
    Ok(Places {
        targets,
        zones,
        sources,
    })
}

/// The places with an `id` of a places file, each one's zone only read as a number.
fn targets_of(file: &Value) -> Result<Vec<Target>> {
    let error = |message: String| Error(message);
    let places = file["places"]
        .as_array()
        .ok_or_else(|| error("no list `places`".to_string()))?;
    let mut targets = Vec::new();
    let mut ids = HashSet::new();
    for (i, place) in places.iter().enumerate() {
        let Some(id) = place["id"].as_str() else {
            continue;
        };
        let field = |name: &str| error(format!("place {i}: no {name}"));
        let text = |name: &str| place[name].as_str().unwrap_or("").to_string();
        let target = Target {
            id: id.to_string(),
            category: place["category"]
                .as_str()
                .ok_or_else(|| field("category"))?
                .to_string(),
            name: text("name"),
            lat: place["lat"].as_f64().ok_or_else(|| field("lat"))?,
            lon: place["lon"].as_f64().ok_or_else(|| field("lon"))?,
            zone: match &place["zone"] {
                Value::Null => None,
                zone => Some(
                    zone.as_u64()
                        .and_then(|z| u32::try_from(z).ok())
                        .ok_or_else(|| error(format!("place {id}: zone invalid")))?,
                ),
            },
            street: text("street"),
            postcode: text("postcode"),
            city: text("city"),
        };
        if !within_bounds(target.lat, target.lon) {
            return Err(error(format!("place {id}: position invalid")));
        }
        if !ids.insert(id) {
            return Err(error(format!("place {id}: twice")));
        }
        targets.push(target);
    }
    Ok(targets)
}

fn within_bounds(lat: f64, lon: f64) -> bool {
    lat.abs() <= 90.0 && lon.abs() <= 180.0
}

/// For each position, the others it reaches on foot in at most `max_seconds`, as indices, and in
/// how long.
pub fn walks(graph: &Graph, positions: &[(f64, f64)], max_seconds: u32) -> Vec<Vec<(u32, u32)>> {
    let placed: Vec<walk::Placed> = positions
        .iter()
        .map(|&(lat, lon)| (lat, lon, graph.snap(lat, lon)))
        .collect();
    walk::walks_between(graph, &placed, &placed, max_seconds, true)
}

/// The walks of at most `max_seconds` between the candidate places, for the figures
/// of `scripts/zones-steps.js`: `{id: {id reached: seconds}}`, each place with the others it reaches
/// on foot (itself left out). A place reaching none, or too far from any street, is left out.
pub fn walks_between_places(graph: &Graph, targets: &[Target], max_seconds: u32) -> Value {
    let positions: Vec<(f64, f64)> = targets.iter().map(|t| (t.lat, t.lon)).collect();
    let walks = walks(graph, &positions, max_seconds);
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
            ..Target::default()
        }
    }

    #[test]
    fn broken_files_are_refused() {
        let zone = r#"{"kind": "bar", "name": "Z", "lat": 43.6, "lon": 1.44}"#;
        let bar = |id: &str, zone: &str| {
            format!(
                r#"{{"id": "{id}", "category": "amenity=bar", "name": "B", "lat": 43.6, "lon": 1.44{zone}}}"#
            )
        };
        let file = |zones: &str, places: &[String]| {
            format!(
                r#"{{"zones": [{zones}], "places": [{}]}}"#,
                places.join(",")
            )
        };
        let cases = [
            ("not JSON", r#"{"places": ["#.to_string()),
            (
                "zone out of range",
                file(zone, &[bar("node/1", r#", "zone": 1"#)]),
            ),
            (
                "negative zone",
                file(zone, &[bar("node/1", r#", "zone": -1"#)]),
            ),
            (
                "bar without zone",
                file(zone, &[bar("node/1", r#", "zone": 0"#), bar("node/2", "")]),
            ),
            ("zone without place", file(zone, &[])),
            (
                "zone of a station",
                file(
                    r#"{"kind": "station", "name": "S", "lat": 43.6, "lon": 1.44}"#,
                    &[],
                ),
            ),
            (
                "zone of another kind",
                file(
                    r#"{"kind": "cafe", "name": "C", "lat": 43.6, "lon": 1.44}"#,
                    &[bar("node/1", r#", "zone": 0"#)],
                ),
            ),
            (
                "an id twice",
                file(
                    zone,
                    &[
                        bar("node/1", r#", "zone": 0"#),
                        bar("node/1", r#", "zone": 0"#),
                    ],
                ),
            ),
            (
                "position out of bounds",
                file(
                    zone,
                    &[bar("node/1", r#", "zone": 0"#).replace("43.6,", "93.6,")],
                ),
            ),
        ];
        for (name, text) in cases {
            assert!(parse(&text).is_err(), "{name} accepted");
        }
        let good = file(zone, &[bar("node/1", r#", "zone": 0"#)]);
        assert_eq!(parse(&good).unwrap().zones[0].members, [0]);
    }

    /// Enough to count places or walk between them, not to serve proposals.
    #[test]
    fn a_file_without_zones_gives_its_places() {
        let text = r#"{"places": [
            {"id": "node/1", "category": "amenity=bar", "name": "B", "lat": 43.6, "lon": 1.44},
            {"category": "shop=books", "name": "S", "lat": 43.6, "lon": 1.44},
            {"id": "stop/A", "category": "metro", "name": "M", "lat": 43.6, "lon": 1.44}]}"#;
        let targets = parse_targets(text).unwrap();
        let ids: Vec<&str> = targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["node/1", "stop/A"]);
        assert!(parse(text).is_err());
        // The other checks still apply
        assert!(parse_targets(&text.replace("43.6", "93.6")).is_err());
    }

    #[test]
    fn the_repository_file_loads() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/pois-toulouse.json");
        let places = parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(places.zones.len() > 100 && places.targets.len() > 3000);
        assert!(places.sources["osm"].is_string());
        // Every member of a zone is of its kind, and points back to it
        for (z, zone) in places.zones.iter().enumerate() {
            for &m in &zone.members {
                let target = &places.targets[m as usize];
                assert_eq!(target.zone, Some(z as u32));
                assert_eq!(PlaceType::of_category(&target.category), Some(zone.kind));
            }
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
