//! Making a city's streets and places from OpenStreetMap and its timetable: the two files of a
//! version that the engine loads besides the timetables (`data.rs`).
//!
//! `osm.pbf` is the region's extract cut to the city's streets (`extract`). `places.json` has every
//! named place, for the page's address search, and among them the candidates, the only ones with an
//! `id`: bars, cafés, restaurants, and the network's stations (`stations`); each with its address
//! (`addresses`), the first three grouped into zones (`zones`). Rules and fields: `docs/pipeline.md` § 6.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use serde::{Serialize, Serializer};

use crate::city::City;
use crate::date::Date;
use crate::engine::PlaceType;
use crate::gtfs::{self, Feed};
use crate::walk::Graph;
use crate::{osm, Error, Result};

pub mod addresses;
mod categories;
mod extract;
mod pbf;
mod stations;
mod text;
mod zones;

use addresses::Addresses;
use extract::Feature;
use text::{by_name, simple};

/// Two features of one name closer than this, in metres, are one place: a node and its buildings.
const SAME_PLACE_M: f64 = 300.0;

/// Other names of a place. `old_name` is kept apart: it is sometimes the previous business's.
const ALIASES: [&str; 3] = ["short_name", "alt_name", "official_name"];

/// Which category a place with several keeps: the first of these it has.
const PRIORITY: [&str; 11] = [
    "amenity=bar",
    "amenity=pub",
    "amenity=biergarten",
    "amenity=cafe",
    "amenity=restaurant",
    "metro",
    "bus",
    "amenity=",
    "office=",
    "shop=",
    "craft=",
];

/// A place being made.
#[derive(Debug, Clone, Default)]
pub struct Place {
    id: String,
    category: String,
    label: &'static str,
    name: String,
    lat: f64,
    lon: f64,
    aliases: Vec<String>,
    old_names: Vec<String>,
    street: Option<String>,
    number: Option<String>,
    postcode: Option<String>,
    city: Option<String>,
    is_node: bool,
}

/// The places file.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct File {
    /// The date of each source.
    sources: Sources,
    /// The label of each category.
    categories: BTreeMap<String, &'static str>,
    address_sources: [&'static str; 2],
    zones: Vec<Zone>,
    places: Vec<Entry>,
}

#[derive(Serialize)]
struct Sources {
    #[serde(skip_serializing_if = "Option::is_none")]
    osm: Option<String>,
    gtfs: String,
    addresses: String,
}

#[derive(Serialize)]
pub struct Zone {
    kind: &'static str,
    name: String,
    #[serde(serialize_with = "degrees")]
    lat: f64,
    #[serde(serialize_with = "degrees")]
    lon: f64,
}

/// A place as the file has it.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    category: String,
    name: String,
    #[serde(serialize_with = "degrees")]
    lat: f64,
    #[serde(serialize_with = "degrees")]
    lon: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    street: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    postcode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    addr_src: Option<u32>,
    /// The address is only near the place.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    near: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    old_names: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    zone: Option<u32>,
}

impl Entry {
    fn position(&self) -> (f64, f64) {
        (self.lat, self.lon)
    }
}

/// `43` rather than `43.0`: JSON does not tell them apart, and it is shorter.
fn degrees<S: Serializer>(value: &f64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.fract() == 0.0 {
        serializer.serialize_i64(*value as i64)
    } else {
        serializer.serialize_f64(*value)
    }
}

/// Writes `streets` and `places` from a region's OpenStreetMap extract and the network's timetable
/// (an unzipped feed); gives the number of streets and paths.
pub fn build(
    city: &City,
    region: &Path,
    network: &Path,
    today: Date,
    addresses: &dyn Addresses,
    streets: &Path,
    places: &Path,
) -> Result<usize> {
    let read = extract::extract(region, &city.area, streets)?;
    let count = read.features.len();
    let found = merge(read.features.into_iter().map(place).collect());
    println!("{} streets and paths", read.ways);
    println!("{count} named features, {} places", found.len());

    let feed = Feed::load(network)?;
    let mut stations = stations::stations(&feed, gtfs::stations(network)?, &city.stations);
    drop(feed);
    for station in &mut stations {
        (station.lat, station.lon) = (round(station.lat), round(station.lon));
    }
    stations.retain(|s| city.area.contains(s.lat, s.lon));
    let stations = merge(stations);
    println!("{} stations", stations.len());

    let mut all = without_stations(found, &stations);
    all.extend(stations);
    let addresses = addresses::find(&all, addresses)?;
    let categories = all.iter().map(|p| (p.category.clone(), p.label)).collect();
    let mut entries: Vec<Entry> = all
        .into_iter()
        .zip(addresses)
        .map(|(place, address)| Entry {
            // The others are for the address search only, and their ids a quarter of the file
            id: PlaceType::of_category(&place.category).map(|_| place.id),
            category: place.category,
            name: place.name,
            lat: place.lat,
            lon: place.lon,
            street: address.street,
            postcode: address.postcode,
            city: address.city,
            addr_src: address.source,
            near: address.near,
            aliases: place.aliases,
            old_names: place.old_names,
            zone: None,
        })
        .collect();
    entries.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| by_name(&a.name, &b.name))
    });

    // Read back from the file just written: the streets the service will walk
    let network = osm::read(streets)?;
    let graph = Graph::new(&network.points, &network.segments);
    drop(network);
    let zones = zones::make(&mut entries, &graph);

    let iso = |date: Date| {
        let (year, month, day) = date.ymd();
        format!("{year:04}-{month:02}-{day:02}")
    };
    let file = File {
        sources: Sources {
            osm: read.timestamp.map(|t| iso(Date::of_timestamp(t))),
            gtfs: iso(today),
            addresses: iso(today),
        },
        categories,
        address_sources: addresses::SOURCES,
        zones,
        places: entries,
    };
    let text = serde_json::to_string(&file).map_err(|e| Error(e.to_string()))?;
    fs::write(places, text + "\n").map_err(|e| Error(format!("{}: {e}", places.display())))?;
    Ok(read.ways)
}

/// What OpenStreetMap says of a place.
fn place(feature: Feature) -> Place {
    let text = |key: &str| {
        let value = feature.tags.get(key).map(|value| value.trim());
        value.filter(|v| !v.is_empty()).map(str::to_string)
    };
    let name = text("name").unwrap_or_default();
    let same = simple(&name);
    // Several values in a tag are separated by ";"
    let others = |keys: &[&str]| -> Vec<String> {
        let values = keys.iter().filter_map(|key| feature.tags.get(*key));
        let values = values.flat_map(|value| value.split(';')).map(str::trim);
        values
            .filter(|value| !value.is_empty() && simple(value) != same)
            .map(str::to_string)
            .collect()
    };
    Place {
        aliases: others(&ALIASES),
        old_names: others(&["old_name"]),
        street: text("addr:street"),
        number: text("addr:housenumber"),
        postcode: text("addr:postcode"),
        city: text("addr:city"),
        is_node: feature.id.starts_with("node/"),
        name,
        lat: round(feature.lat),
        lon: round(feature.lon),
        id: feature.id,
        category: feature.category,
        label: feature.label,
    }
}

/// One place for those of one name near each other, whatever their categories: the position and
/// the address of the best described (an address, then a node), the category first in `PRIORITY`,
/// every other name. A chain's shops are further apart. For one source at a time: a metro station
/// and the car park named after it are two places.
fn merge(places: Vec<Place>) -> Vec<Place> {
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut same_name: Vec<Vec<Place>> = Vec::new();
    for place in places {
        let n = *names.entry(simple(&place.name)).or_insert_with(|| {
            same_name.push(Vec::new());
            same_name.len() - 1
        });
        same_name[n].push(place);
    }
    let described = |p: &Place| (p.street.is_some(), p.is_node);
    let mut merged = Vec::new();
    for mut group in same_name {
        // A stable sort: equals stay in the order read
        group.sort_by_key(|p| std::cmp::Reverse(described(p)));
        let mut clusters: Vec<Vec<Place>> = Vec::new();
        for place in group {
            let near = |c: &&mut Vec<Place>| distance(&c[0], &place) < SAME_PLACE_M;
            match clusters.iter_mut().find(near) {
                Some(cluster) => cluster.push(place),
                None => clusters.push(vec![place]),
            }
        }
        merged.extend(clusters.into_iter().map(one));
    }
    merged
}

fn one(cluster: Vec<Place>) -> Place {
    let first = |p: &&Place| {
        PRIORITY.iter().position(|&priority| {
            p.category == priority || priority.ends_with('=') && p.category.starts_with(priority)
        })
    };
    let tagged = cluster.iter().min_by_key(first).expect("a place at least");
    // A candidate keeps the id of the feature that made it one
    let (id, category, label) = (tagged.id.clone(), tagged.category.clone(), tagged.label);
    let all = |of: fn(&Place) -> &Vec<String>| {
        let mut names: Vec<String> = Vec::new();
        for name in cluster.iter().flat_map(of) {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    };
    let (aliases, old_names) = (all(|p| &p.aliases), all(|p| &p.old_names));
    let best = cluster.into_iter().next().expect("a place at least");
    Place {
        id,
        category,
        label,
        aliases,
        old_names,
        ..best
    }
}

/// Without OpenStreetMap's bus stations that the timetable has too. Any other place named like a
/// station near it (a school, a church) stays: the station is named after it.
fn without_stations(mut places: Vec<Place>, stations: &[Place]) -> Vec<Place> {
    places.retain(|p| {
        let name = simple(&p.name);
        let same = |s: &Place| distance(s, p) < SAME_PLACE_M && simple(&s.name) == name;
        p.category != "amenity=bus_station" || !stations.iter().any(same)
    });
    places
}

fn distance(a: &Place, b: &Place) -> f64 {
    distance_m((a.lat, a.lon), (b.lat, b.lon))
}

/// Great-circle distance in metres between two (latitude, longitude).
fn distance_m(a: (f64, f64), b: (f64, f64)) -> f64 {
    let half_sine = |from: f64, to: f64| ((to - from).to_radians() / 2.0).sin().powi(2);
    let h =
        half_sine(a.0, b.0) + a.0.to_radians().cos() * b.0.to_radians().cos() * half_sine(a.1, b.1);
    2.0 * 6_371_000.0 * h.sqrt().asin()
}

/// To the fifth decimal, about a metre.
fn round(degrees: f64) -> f64 {
    (degrees * 1e5).round() / 1e5
}
