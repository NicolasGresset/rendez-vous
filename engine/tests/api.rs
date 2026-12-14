//! The HTTP API without the network (`api::handle`), on the engine of `common`.

mod common;

use common::mini_engine;
use engine::api::handle;
use engine::engine::Engine;
use serde_json::{json, Value};

fn call(engine: &Engine, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let text = body.to_string();
    let (status, answer) = handle(engine, method, path, Some(text.as_bytes()));
    (
        status,
        serde_json::from_str(&answer).expect("the answer is JSON"),
    )
}

fn error(engine: &Engine, path: &str, body: &Value) -> String {
    let (status, answer) = call(engine, "POST", path, body);
    assert_eq!(status, 400, "{answer}");
    answer["error"].as_str().unwrap().to_string()
}

fn times_request() -> Value {
    json!({
        "meetingTime": "2026-12-14T08:10",
        "placeType": "bar",
        "participants": [
            {"lat": 43.5978, "lon": 1.4455, "walk": true, "transit": true},
            {"lat": 43.5978, "lon": 1.4455, "walk": false, "transit": true},
            {"lat": 43.6000, "lon": 1.4442, "walk": false, "transit": true},
            {"lat": 43.5978, "lon": 1.4455, "walk": false, "transit": false, "bike": true},
            {"lat": 43.5978, "lon": 1.4455, "walk": false, "transit": false, "car": true},
        ],
    })
}

#[test]
fn health() {
    let engine = mini_engine();
    let (status, answer) = call(&engine, "GET", "/v1/health", &Value::Null);
    assert_eq!(status, 200);
    assert_eq!(answer["gtfs"], "20261201-20261231");
    assert_eq!(answer["days"], json!(["20261201", "20261231"]));
    assert_eq!(answer["places"], engine.places_version.as_str());
}

#[test]
fn times() {
    let engine = mini_engine();
    let (status, answer) = call(&engine, "POST", "/v1/times", &times_request());
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["places"], engine.places_version.as_str());
    let first = &answer["times"][0];
    assert_eq!(first["walk"].as_array().unwrap().len(), 2, "two bars");
    assert!(first["transit"][0].as_u64().unwrap() > 600);
    assert_eq!(first["transit"][1], Value::Null);
    let short = &answer["times"][1]["walk"];
    assert_eq!(
        short, &first["walk"],
        "transit only: the walks of 15 min at most"
    );
    let far = &answer["times"][2]["walk"];
    assert_eq!(
        far[0],
        Value::Null,
        "from Esquirol, the bar is 17 min on foot"
    );
    // The bike mode is optional: absent, no bike times
    assert_eq!(first["bike"], Value::Null);
    let rides = &answer["times"][3];
    assert!(rides["bike"][0].as_u64().unwrap() > 200, "{rides}");
    assert_eq!(
        (&rides["walk"], &rides["transit"]),
        (&Value::Null, &Value::Null)
    );
    let drives = &answer["times"][4];
    assert!(drives["car"][0].as_u64().unwrap() > 60, "{drives}");
    assert_eq!(
        (&rides["car"], &drives["bike"]),
        (&Value::Null, &Value::Null)
    );
    let mut bad = times_request();
    bad["participants"][3]["bike"] = json!("yes");
    assert_eq!(
        call(&engine, "POST", "/v1/times", &bad).1["error"],
        "bad_participants"
    );
}

#[test]
fn trips() {
    let engine = mini_engine();
    let request = json!({
        "meetingTime": "2026-12-14T08:10",
        "trips": [
            {"from": {"lat": 43.5978, "lon": 1.4455}, "to": "node/1"},
            {"from": {"lat": 43.5978, "lon": 1.4455}, "to": "node/3"},
        ],
    });
    let (status, answer) = call(&engine, "POST", "/v1/trips", &request);
    assert_eq!(status, 200, "{answer}");
    let trip = &answer["trips"][0];
    let ride = &trip["legs"][1];
    assert_eq!(ride["mode"], "TRAM");
    assert_eq!(ride["line"], "B");
    assert_eq!(ride["stops"], 2);
    assert_eq!(ride["departure"], -600);
    assert_eq!(ride["path"]["precision"], 5);
    assert!(ride.get("color").is_none(), "left out when empty");
    let walk = &trip["legs"][0];
    assert!(walk.get("from").is_none(), "the origin has no name");
    assert!(walk.get("stops").is_none());
    assert_eq!(walk["to"], "Carmes, quai 1");
    assert_eq!(answer["trips"][1], Value::Null);
}

#[test]
fn paths() {
    let engine = mini_engine();
    let request = json!({
        "paths": [
            {"from": {"lat": 43.5978, "lon": 1.4455}, "to": "node/1", "mode": "walk"},
            {"from": {"lat": 43.5978, "lon": 1.4455}, "to": "node/2", "mode": "car"},
            {"from": {"lat": 43.0, "lon": 1.0}, "to": "node/1", "mode": "bike"},
        ],
    });
    let (status, answer) = call(&engine, "POST", "/v1/paths", &request);
    assert_eq!(status, 200, "{answer}");
    let walk = &answer["paths"][0];
    assert!(walk["seconds"].as_u64().unwrap() > 0);
    assert_eq!(walk["path"]["precision"], 5);
    assert!(walk["path"]["points"].as_str().unwrap().len() > 10);
    assert!(answer["paths"][1]["seconds"].is_u64());
    assert_eq!(answer["paths"][2], Value::Null);

    let one = |path: Value| json!({ "paths": [path] });
    let from = json!({"lat": 43.5978, "lon": 1.4455});
    let bad = [
        (
            one(json!({"from": from, "to": "node/1", "mode": "plane"})),
            "bad_paths",
        ),
        (one(json!({"from": from, "to": "node/1"})), "bad_paths"),
        (
            one(json!({"from": from, "to": "node/1", "mode": "walk", "x": 1})),
            "bad_paths",
        ),
        (
            one(json!({"from": from, "to": "node/99", "mode": "walk"})),
            "unknown_place",
        ),
        (
            one(json!({"from": {"lat": 91, "lon": 1}, "to": "node/1", "mode": "walk"})),
            "bad_position",
        ),
        (json!({"paths": []}), "bad_paths"),
    ];
    for (body, code) in bad {
        assert_eq!(error(&engine, "/v1/paths", &body), code, "{body}");
    }
}

#[test]
fn routes_and_methods() {
    let engine = mini_engine();
    let body = times_request().to_string();
    let some = Some(body.as_bytes());
    assert_eq!(handle(&engine, "GET", "/v1/times", some).0, 405);
    assert_eq!(handle(&engine, "POST", "/v1/health", some).0, 405);
    assert_eq!(handle(&engine, "POST", "/v1/elsewhere", some).0, 404);
    let (status, answer) = handle(&engine, "POST", "/v1/times", None);
    assert_eq!(
        (status, answer.as_str()),
        (413, r#"{"error":"body_too_large"}"#)
    );
    let (status, answer) = handle(&engine, "POST", "/v1/times", Some(b"{not json"));
    assert_eq!((status, answer.as_str()), (400, r#"{"error":"bad_json"}"#));
}

#[test]
fn requests_refused() {
    let engine = mini_engine();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut request = times_request();
        change(&mut request);
        error(&engine, "/v1/times", &request)
    };
    assert_eq!(with(&|r| r["extra"] = json!(1)), "unknown_field");
    assert_eq!(
        with(&|r| r["participants"][0]["people"] = json!(2)),
        "bad_participants"
    );
    assert_eq!(with(&|r| r["placeType"] = json!("pub")), "bad_place_type");
    // A field missing is refused, not a panic.
    let without = |name: &str| {
        let mut request = times_request();
        request.as_object_mut().unwrap().remove(name);
        error(&engine, "/v1/times", &request)
    };
    assert_eq!(without("meetingTime"), "bad_meeting_time");
    assert_eq!(without("placeType"), "bad_place_type");
    assert_eq!(without("participants"), "bad_participants");
    assert_eq!(
        with(&|r| {
            r["participants"][0].as_object_mut().unwrap().remove("walk");
        }),
        "bad_participants"
    );
    let trip = json!({"meetingTime": "2026-12-14T08:10", "trips": [{"from": {"lat": 43.5978, "lon": 1.4455}}]});
    assert_eq!(error(&engine, "/v1/trips", &trip), "bad_trips");
    assert_eq!(with(&|r| r["participants"] = json!([])), "bad_participants");
    let eleven: Vec<Value> = (0..11)
        .map(|_| times_request()["participants"][0].clone())
        .collect();
    assert_eq!(
        with(&|r| r["participants"] = json!(eleven)),
        "bad_participants"
    );
    assert_eq!(
        with(&|r| r["participants"][0]["walk"] = json!("yes")),
        "bad_participants"
    );
    assert_eq!(
        with(&|r| r["participants"][0]["lat"] = json!(91)),
        "bad_position"
    );
    assert_eq!(
        with(&|r| r["participants"][1]["lon"] = json!("1.4")),
        "bad_position"
    );
    for bad in [
        "2026-12-14 08:10",
        "2026-12-14T24:00",
        "2026-02-30T08:10",
        "2026-12-14T8:10",
        "２026-12-14T08:1",
    ] {
        assert_eq!(
            with(&|r| r["meetingTime"] = json!(bad)),
            "bad_meeting_time",
            "{bad}"
        );
    }
    assert_eq!(
        with(&|r| r["meetingTime"] = json!("2027-01-04T08:10")),
        "outside_timetable"
    );
    assert_eq!(
        with(&|r| r["meetingTime"] = json!("2026-11-30T08:10")),
        "outside_timetable"
    );
    assert_eq!(error(&engine, "/v1/times", &json!([1])), "bad_request");

    let trip = |to: &str| json!({"meetingTime": "2026-12-14T08:10", "trips": [{"from": {"lat": 43.6, "lon": 1.44}, "to": to}]});
    assert_eq!(
        error(&engine, "/v1/trips", &trip("node/9")),
        "unknown_place"
    );
    assert_eq!(
        error(&engine, "/v1/trips", &trip("a bakery")),
        "unknown_place"
    );
    assert_eq!(
        error(
            &engine,
            "/v1/trips",
            &json!({"meetingTime": "2026-12-14T08:10", "trips": []})
        ),
        "bad_trips"
    );
}

#[test]
fn errors_never_echo_the_input() {
    let engine = mini_engine();
    let mut request = times_request();
    request["placeType"] = json!("<script>secret</script>");
    let text = request.to_string();
    let (_, answer) = handle(&engine, "POST", "/v1/times", Some(text.as_bytes()));
    assert!(!answer.contains("secret"), "{answer}");
}

/// A participant of /v1/proposals and /v1/place: modes among walk, transit, bike, car.
fn person(lat: f64, lon: f64, modes: &[&str], people: u32) -> Value {
    let has = |mode: &str| modes.contains(&mode);
    json!({"lat": lat, "lon": lon, "walk": has("walk"), "transit": has("transit"),
           "bike": has("bike"), "car": has("car"), "people": people})
}

const CARMES: (f64, f64) = (43.5978, 1.4455);
const SAINT_CYPRIEN: (f64, f64) = (43.5979, 1.4318);

fn question(kind: &str, participants: Vec<Value>) -> Value {
    json!({"meetingTime": "2026-12-14T08:10", "placeType": kind, "participants": participants})
}

/// The time of a participant (its index in /v1/times's request) to a bar by a mode, from /v1/times.
fn time_to(engine: &Engine, participant: Value, mode: &str, bar: usize) -> u64 {
    let mut request = question("bar", vec![participant]);
    for p in request["participants"].as_array_mut().unwrap() {
        p.as_object_mut().unwrap().remove("people");
    }
    let (_, answer) = call(engine, "POST", "/v1/times", &request);
    answer["times"][0][mode][bar].as_u64().unwrap()
}

#[test]
fn proposals() {
    let engine = mini_engine();
    let participants = vec![
        person(CARMES.0, CARMES.1, &["walk", "transit"], 2),
        person(SAINT_CYPRIEN.0, SAINT_CYPRIEN.1, &["walk"], 1),
    ];
    let (status, answer) = call(
        &engine,
        "POST",
        "/v1/proposals",
        &question("bar", participants),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["data"]["sha256"], engine.places_version.as_str());
    assert_eq!(answer["data"]["sources"]["osm"], "2026-12-01");
    // Two bars 1 km apart, each a zone of its own: both proposed, best first
    assert_eq!(answer["proposals"], json!([0, 1]));
    let places = answer["places"].as_array().unwrap();
    let zones = answer["zones"].as_array().unwrap();
    assert_eq!((places.len(), zones.len()), (2, 2));
    assert!(places[0]["score"].as_f64() <= places[1]["score"].as_f64());
    for (k, place) in places.iter().enumerate() {
        let zone = &zones[place["zone"].as_u64().unwrap() as usize];
        assert_eq!(zone["kind"], "bar");
        assert_eq!(zone["places"], json!([k]));
        assert_eq!(zone["others"], json!([]));
        // The score: the mean per person (the first participant counts twice), plus the longest,
        // halved
        let seconds: Vec<f64> = place["trips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["seconds"].as_f64().unwrap())
            .collect();
        let mean = (2.0 * seconds[0] + seconds[1]) / 3.0;
        assert_eq!(
            place["score"].as_f64().unwrap(),
            (mean + seconds[0].max(seconds[1])) / 2.0
        );
        for trip in place["trips"].as_array().unwrap() {
            match trip["mode"].as_str().unwrap() {
                // On the streets: one leg arriving at the meeting time, as long as the trip
                "walk" => {
                    let leg = &trip["legs"][0];
                    assert_eq!(leg["mode"], "WALK");
                    assert_eq!(leg["arrival"], 0);
                    assert_eq!(
                        leg["departure"].as_f64().unwrap(),
                        -trip["seconds"].as_f64().unwrap()
                    );
                    assert!(trip.get("departure").is_none());
                }
                "transit" => assert!(trip["departure"].as_i64().unwrap() < 0),
                mode => panic!("{mode}"),
            }
        }
    }
    let le_bar = places.iter().find(|p| p["id"] == "node/1").unwrap();
    assert_eq!(le_bar["name"], "Le Bar");
    assert_eq!(le_bar["street"], "1 rue de la République");
    assert_eq!(
        zones[le_bar["zone"].as_u64().unwrap() as usize]["name"],
        "Saint-Cyprien"
    );
    let le_pub = places.iter().find(|p| p["id"] == "node/3").unwrap();
    assert!(
        le_pub.get("street").is_none(),
        "an address unknown is left out"
    );
}

#[test]
fn proposals_of_stations_have_no_zone() {
    let engine = mini_engine();
    let participants = vec![
        person(CARMES.0, CARMES.1, &["walk"], 1),
        person(SAINT_CYPRIEN.0, SAINT_CYPRIEN.1, &["bike"], 1),
    ];
    let (status, answer) = call(
        &engine,
        "POST",
        "/v1/proposals",
        &question("station", participants),
    );
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["zones"], json!([]));
    assert_eq!(answer["proposals"], json!([0]));
    assert_eq!(answer["places"][0]["id"], "stop/A");
    assert!(answer["places"][0].get("zone").is_none());
}

#[test]
fn a_car_counts_its_parking_and_a_short_walk_its_minutes() {
    let engine = mini_engine();
    let driver = person(SAINT_CYPRIEN.0, SAINT_CYPRIEN.1, &["car"], 1);
    // Transit only, next to the pub: no ride there, but a short walk is a way to go
    let rider = person(CARMES.0, CARMES.1, &["transit"], 1);
    let (status, answer) = call(
        &engine,
        "POST",
        "/v1/proposals",
        &question("bar", vec![driver.clone(), rider]),
    );
    assert_eq!(status, 200, "{answer}");
    let le_pub = answer["places"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "node/3")
        .unwrap();
    let (by_car, on_foot) = (&le_pub["trips"][0], &le_pub["trips"][1]);
    assert_eq!(by_car["mode"], "car");
    let drive = time_to(&engine, driver, "car", 1);
    assert_eq!(by_car["seconds"].as_f64().unwrap(), (drive + 300) as f64);
    assert_eq!(by_car["legs"][0]["mode"], "CAR");
    assert_eq!(on_foot["mode"], "walk");
    assert!(on_foot["seconds"].as_f64().unwrap() < 900.0);
}

#[test]
fn a_place_of_a_zone() {
    let engine = mini_engine();
    let mut request = question(
        "bar",
        vec![
            person(CARMES.0, CARMES.1, &["walk", "transit"], 1),
            person(SAINT_CYPRIEN.0, SAINT_CYPRIEN.1, &["walk"], 1),
        ],
    );
    request["place"] = json!("node/1");
    let (status, answer) = call(&engine, "POST", "/v1/place", &request);
    assert_eq!(status, 200, "{answer}");
    let place = &answer["place"];
    assert_eq!(
        (place["id"].as_str(), place["reachable"].as_bool()),
        (Some("node/1"), Some(true))
    );
    assert!(place["score"].as_f64().unwrap() > 0.0);
    assert_eq!(place["trips"].as_array().unwrap().len(), 2);
    assert_eq!(answer["data"]["sha256"], engine.places_version.as_str());

    // A station (no zone), a café for a bar, an unknown id, a long one
    for (kind, id) in [
        ("bar", "stop/A".to_string()),
        ("bar", "node/2".to_string()),
        ("bar", "node/9".to_string()),
        ("bar", "x".repeat(65)),
        ("station", "stop/A".to_string()),
    ] {
        request["placeType"] = json!(kind);
        request["place"] = json!(id);
        assert_eq!(
            error(&engine, "/v1/place", &request),
            "invalid_place",
            "{kind} {id}"
        );
    }
}

#[test]
fn a_place_someone_cannot_reach() {
    let engine = mini_engine();
    // The second participant, on foot, is far from any street
    let mut request = question(
        "cafe",
        vec![
            person(CARMES.0, CARMES.1, &["walk"], 1),
            person(43.7, 1.5, &["walk"], 1),
        ],
    );
    request["place"] = json!("node/2");
    let (status, answer) = call(&engine, "POST", "/v1/place", &request);
    assert_eq!(status, 200, "{answer}");
    let place = &answer["place"];
    assert_eq!(place["reachable"], false);
    assert!(place.get("score").is_none());
    assert_eq!(place["trips"][0]["mode"], "walk");
    assert_eq!(place["trips"][1], Value::Null);
    // Nobody reaches every café: no proposal
    request.as_object_mut().unwrap().remove("place");
    let (status, answer) = call(&engine, "POST", "/v1/proposals", &request);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["proposals"], json!([]));
    assert_eq!(answer["places"], json!([]));
}

#[test]
fn proposals_refused() {
    let engine = mini_engine();
    let ok = person(CARMES.0, CARMES.1, &["walk"], 1);
    let mut no_people = ok.clone();
    no_people.as_object_mut().unwrap().remove("people");
    let mut no_car = ok.clone();
    no_car.as_object_mut().unwrap().remove("car");
    for (participants, code) in [
        (
            vec![person(CARMES.0, CARMES.1, &["walk"], 0)],
            "bad_participants",
        ),
        (
            vec![person(CARMES.0, CARMES.1, &["walk"], 16)],
            "bad_participants",
        ),
        (vec![no_people], "bad_participants"),
        (vec![no_car], "bad_participants"),
        (vec![ok.clone(); 11], "bad_participants"),
        (vec![], "bad_participants"),
    ] {
        let body = question("bar", participants);
        assert_eq!(error(&engine, "/v1/proposals", &body), code, "{body}");
    }
    let mut body = question("bar", vec![ok]);
    body["place"] = json!("node/1");
    assert_eq!(error(&engine, "/v1/proposals", &body), "unknown_field");
    body.as_object_mut().unwrap().remove("place");
    body["placeType"] = json!("pub");
    assert_eq!(error(&engine, "/v1/proposals", &body), "bad_place_type");
}
