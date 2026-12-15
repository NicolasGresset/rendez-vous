//! A town's streets and places made from `tests/fixtures/town` (an OpenStreetMap file and a
//! timetable): what is a place, which ones are one, what the engine then reads.

use std::fs;
use std::path::{Path, PathBuf};

use engine::build::addresses::{Address, Addresses, Locality};
use engine::build::build;
use engine::city::City;
use engine::date::Date;
use engine::{osm, places, Result};
use serde_json::{json, Value};

const TOWN: &str = r#"
id = "town"
name = "Town"
timezone = "Europe/Paris"
osm = "https://example.org/town.osm.pbf"
stations = ["metro", "bus"]
[area]
min_lat = 43.59
max_lat = 43.61
min_lon = 1.435
max_lon = 1.455
[[gtfs]]
id = "net"
credit = "Net"
url = "https://example.org/net.zip"
"#;

/// The same address for all.
struct Here;

impl Addresses for Here {
    fn nearest(&self, positions: &[(f64, f64)]) -> Result<Vec<Option<Address>>> {
        let here = Address {
            street: "1 rue du Test".into(),
            postcode: "31001".into(),
            city: "Town".into(),
            distance: 50.0,
        };
        Ok(vec![Some(here); positions.len()])
    }
    fn locality(&self, _: f64, _: f64) -> Result<Option<Locality>> {
        unreachable!("every place has an address")
    }
}

/// Makes the town with other `stations`; gives the folder of its two files and the streets' count.
fn town(test: &str, stations: &str) -> (PathBuf, usize) {
    let city = City::parse(&TOWN.replace(r#"["metro", "bus"]"#, stations)).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/town");
    let folder = std::env::temp_dir().join(format!("engine-build-{test}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let streets = build(
        &city,
        &fixture.join("town.osm.pbf"),
        &fixture.join("gtfs"),
        Date::parse("20261215").unwrap(),
        &Here,
        &folder.join("osm.pbf"),
        &folder.join("places.json"),
    );
    (folder, streets.unwrap())
}

fn read(folder: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(folder.join("places.json")).unwrap()).unwrap()
}

#[test]
fn the_places_of_a_town() {
    let (folder, _) = town("places", r#"["metro", "bus"]"#);
    let file = read(&folder);
    assert_eq!(
        file["sources"],
        json!({"osm": "2026-12-01", "gtfs": "2026-12-15", "addresses": "2026-12-15"})
    );
    assert_eq!(file["categories"]["amenity=townhall"], "mairie");

    // The bar and its building, a restaurant: one place, a bar, the node's position and address,
    // the commune's postcode rather than a company's
    assert_eq!(
        file["places"][1],
        json!({
            "id": "node/10", "category": "amenity=bar", "name": "Le Zinc", "lat": 43.6001, "lon": 1.4401,
            "street": "3 bis Rue de l'Est", "postcode": "31001", "city": "Town", "addrSrc": 0,
            "aliases": ["Zinc", "Le Comptoir"], "zone": 1
        })
    );
    let summary: Vec<Value> = file["places"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| json!([p["category"], p["name"], p["id"], p["lat"], p["lon"]]))
        .collect();
    assert_eq!(
        Value::from(summary),
        json!([
            ["amenity=bar", "Bout du Monde", "node/12", 43.6001, 1.4491],
            ["amenity=bar", "Le Zinc", "node/10", 43.6001, 1.4401],
            ["amenity=pub", "Écluse", "node/11", 43.6001, 1.4411],
            // The school named after the stop stays, the bus station is the stop
            ["amenity=school", "Place", null, 43.6002, 1.4425],
            // A border in two halves
            ["amenity=townhall", "Mairie", null, 43.6021, 1.4401],
            // Two stops without a station near each other are one; the third is far
            ["bus", "Église", "E1", 43.6002, 1.448],
            ["bus", "Église", "E3", 43.6, 1.44],
            ["metro", "Capitole", "SA", 43.6001, 1.4405],
            ["metro", "Place", "SB", 43.6001, 1.445],
            ["shop=books", "Livres", null, 43.6012, 1.4402]
        ])
    );
    let old = &file["places"][0];
    assert_eq!(old["oldNames"], json!(["Chez Léon"]));
    assert_eq!((&old["addrSrc"], &old["near"]), (&json!(1), &json!(true)));

    // A lone place's name, then the one of the station closest to the zone
    let zones: Vec<&Value> = file["zones"].as_array().unwrap().iter().collect();
    let names: Vec<&Value> = zones.iter().map(|z| &z["name"]).collect();
    assert_eq!(names, ["Bout du Monde", "Église"]);
    let loaded = places::parse(&fs::read_to_string(folder.join("places.json")).unwrap()).unwrap();
    assert_eq!(loaded.zones[1].members, [1, 2]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_kinds_of_stations_asked_for() {
    let names = |test, kinds| {
        let (folder, _) = town(test, kinds);
        let file = read(&folder);
        fs::remove_dir_all(folder).unwrap();
        let places = file["places"].as_array().unwrap().clone();
        let stops = places
            .into_iter()
            .filter(|p| ["metro", "bus"].map(Value::from).contains(&p["category"]));
        stops
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(names("metro", r#"["metro"]"#), ["SA", "SB"]);
    // A metro station where buses stop too is then a bus one
    assert_eq!(names("bus", r#"["bus"]"#), ["SA", "E1", "E3", "SB"]);
}

#[test]
fn the_streets_of_a_town() {
    let (folder, streets) = town("streets", r#"["bus"]"#);
    assert_eq!(streets, 1);
    let network = osm::read(&folder.join("osm.pbf")).unwrap();
    // Whole, though its end is out of the margin; the far street is not there
    let lons = network.points.iter().map(|p| (p.1 * 1e7).round() as i32);
    assert_eq!(
        lons.collect::<Vec<_>>(),
        [14_400_000, 14_500_000, 17_000_000]
    );
    assert_eq!(network.segments, [(0, 1), (1, 2)]);
    fs::remove_dir_all(folder).unwrap();
}
