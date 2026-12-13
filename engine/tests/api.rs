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
