//! The candidate places (targets) from the places file `data/pois-toulouse.json`: the places
//! with an `id` (bars, pubs, beer gardens, cafés, restaurants, metro and bus stations); the
//! others only serve the address search of the page.

use std::path::Path;

use serde_json::Value;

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

pub fn load_targets(path: &Path) -> Result<Vec<Target>> {
    let error = |message: String| Error(format!("{}: {}", path.display(), message));
    let text = std::fs::read_to_string(path).map_err(|e| error(e.to_string()))?;
    let file: Value = serde_json::from_str(&text).map_err(|e| error(e.to_string()))?;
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
