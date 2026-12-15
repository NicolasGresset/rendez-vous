//! The engine of the tests: `tests/fixtures/mini` and a street from Saint-Cyprien (stop C) to
//! Carmes (A), then up to Esquirol (B). On Monday 2026-12-14, T1 (line B, a tram) leaves Carmes
//! at 08:00 and reaches Saint-Cyprien at 08:10, passing Esquirol without stopping for anyone.
//! By bike, the street from Carmes to Esquirol is one-way, towards Esquirol, and a street from
//! Esquirol back to Saint-Cyprien too (1 km); cars may use neither (pedestrian streets), only the
//! road from Saint-Cyprien to Carmes, at 50 km/h.

use std::path::Path;

use engine::bike;
use engine::city::City;
use engine::engine::Engine;
use engine::gtfs::Feed;
use engine::places;
use engine::walk::{Graph, Link, WALK_SPEED};

const CITY: &str = r#"
id = "mini"
name = "Mini"
timezone = "Europe/Paris"
osm = "https://example.org/mini.osm.pbf"
stations = ["metro"]
area = { min_lat = 43.5, max_lat = 43.7, min_lon = 1.4, max_lon = 1.5 }
gtfs = [
    { id = "network", credit = "The Network", url = "https://example.org/network.zip" },
    { id = "trains", credit = "The Trains", url = "https://example.org/trains.zip" },
]
"#;

const PLACES: &str = r#"{
"sources": {"osm": "2026-12-01", "gtfs": "2026-12-08"},
"zones": [
    {"kind": "bar", "name": "Saint-Cyprien", "lat": 43.5979, "lon": 1.4320},
    {"kind": "cafe", "name": "Esquirol", "lat": 43.6000, "lon": 1.4441},
    {"kind": "bar", "name": "Carmes", "lat": 43.5978, "lon": 1.4450}
],
"places": [
    {"id": "node/1", "category": "amenity=bar", "name": "Le Bar", "lat": 43.5979, "lon": 1.4320,
     "zone": 0, "street": "1 rue de la République", "postcode": "31300", "city": "Toulouse"},
    {"id": "node/2", "category": "amenity=cafe", "name": "Le Café", "lat": 43.6000, "lon": 1.4441, "zone": 1},
    {"name": "a bakery", "category": "shop=bakery", "lat": 43.5979, "lon": 1.4400},
    {"id": "stop/A", "category": "metro", "name": "Carmes", "lat": 43.5978, "lon": 1.4457},
    {"id": "node/3", "category": "amenity=pub", "name": "Le Pub", "lat": 43.5978, "lon": 1.4450, "zone": 2}
]}"#;

/// Places: a bar by Saint-Cyprien, a café by Esquirol, a bakery (not a candidate), Carmes metro
/// station and a pub by Carmes.
pub fn mini_engine() -> Engine {
    let feed =
        Feed::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mini")).unwrap();
    let points = [(43.5979, 1.4318), (43.5978, 1.4457), (43.6000, 1.4442)];
    let graph = Graph::new(&points, &[(0, 1), (1, 2)]);
    let both = Some(bike::SPEED);
    let links = [
        Link {
            a: 0,
            b: 1,
            forward: both,
            backward: both,
        },
        Link {
            a: 1,
            b: 2,
            forward: both,
            backward: None,
        },
        Link {
            a: 2,
            b: 0,
            forward: both,
            backward: None,
        },
    ];
    let cycling = Graph::with_links(&points, &links, bike::SLOW_SPEED);
    let fifty = Some(50.0 / 3.6);
    let road = [Link {
        a: 0,
        b: 1,
        forward: fifty,
        backward: fifty,
    }];
    let driving = Graph::with_links(&points, &road, WALK_SPEED / 1000.0);
    let places = places::parse(PLACES).unwrap();
    Engine::new(
        City::parse(CITY).unwrap(),
        graph,
        cycling,
        driving,
        feed,
        places,
        places::version(PLACES.as_bytes()),
    )
}
