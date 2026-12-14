//! The engine's HTTP API, called by the middleware only (Docker network `backend`), as JSON:
//!
//! - `GET /v1/health`: the data versions and the timetable's days.
//! - `POST /v1/times` {meetingTime "YYYY-MM-DDTHH:MM" (Toulouse time), placeType station | bar |
//!   cafe | restaurant, participants 1–10 of {lat, lon, walk, transit, bike, car}}: each
//!   participant's times to every candidate of the type, in the places file's order
//!   (`Engine::times`).
//! - `POST /v1/trips` {meetingTime, trips 1–500 of {from {lat, lon}, to (a candidate's id)}}: the
//!   transit trip of each, or null (`Engine::trips`).
//! - `POST /v1/paths` {paths 1–500 of {from {lat, lon}, to (a candidate's id), mode walk | bike |
//!   car}}: the trip on the streets of each, {seconds, path}, or null (`Engine::paths`).
//! - `POST /v1/proposals` {meetingTime, placeType, participants 1–10 of {lat, lon, walk, transit,
//!   bike, car, people 1–15}}: the proposals, complete (`method::propose`), as the middleware
//!   answers them but with times in seconds from the meeting time and without `meetingTime`.
//! - `POST /v1/place` {meetingTime, placeType, participants, place (an id)}: one place of a zone
//!   of the type, chosen in the page, with its trips (`method::place`); `invalid_place` otherwise.
//!
//! As the middleware's API: unknown fields refused, a body of 64 KB at most, errors as a fixed
//! code (`{"error": "…"}`) that never echoes the input. `handle` is the whole API without the
//! network, so tests call it directly.

use serde_json::{json, Map, Value};

use crate::date::Date;
use crate::engine::{self, Engine, Leg, Participant, PlaceType, StreetMode, Trip};
use crate::gtfs::Time;
use crate::method::{self, Scored, Shown};

/// The largest body read.
pub const MAX_BODY: usize = 64 * 1024;
const MAX_PARTICIPANTS: usize = 10;
const MAX_TRIPS: usize = 500;
const MAX_PATHS: usize = 500;
const MAX_PEOPLE: u64 = 15;
/// An id is looked up only after this bound (an OSM id such as "node/13013557499").
const MAX_PLACE_ID: usize = 64;

/// An answer: the HTTP status and the JSON body.
pub type Answer = (u16, String);

fn error(status: u16, code: &str) -> Answer {
    (status, json!({ "error": code }).to_string())
}

/// Answers a request. `body` is `None` when it was longer than `MAX_BODY`.
pub fn handle(engine: &Engine, method: &str, path: &str, body: Option<&[u8]>) -> Answer {
    let post = |answer: fn(&Engine, &Value) -> Result<Value, &'static str>| {
        if method != "POST" {
            return error(405, "method_not_allowed");
        }
        let Some(body) = body else {
            return error(413, "body_too_large");
        };
        let Ok(request) = serde_json::from_slice::<Value>(body) else {
            return error(400, "bad_json");
        };
        match answer(engine, &request) {
            Ok(value) => (200, value.to_string()),
            Err(code) => error(400, code),
        }
    };
    match path {
        "/v1/health" if method == "GET" => (200, health(engine).to_string()),
        "/v1/health" => error(405, "method_not_allowed"),
        "/v1/times" => post(times),
        "/v1/trips" => post(trips),
        "/v1/paths" => post(paths),
        "/v1/proposals" => post(proposals),
        "/v1/place" => post(place),
        _ => error(404, "not_found"),
    }
}

/// The data versions and the timetable's days.
pub fn health(engine: &Engine) -> Value {
    let days = engine
        .days()
        .map(|(first, last)| json!([first.to_string(), last.to_string()]));
    json!({
        "status": "ok",
        "places": engine.places_version,
        "gtfs": engine.gtfs_version,
        "days": days,
    })
}

/// A question of `/v1/proposals` and `/v1/place`: the meeting, the place type, the participants
/// and the people of each.
struct Question {
    date: Date,
    meeting: Time,
    kind: PlaceType,
    participants: Vec<Participant>,
    people: Vec<u32>,
}

fn question(engine: &Engine, request: &Value) -> Result<Question, &'static str> {
    let (date, meeting) = meeting_time(engine, &request["meetingTime"])?;
    let kind = place_type(&request["placeType"])?;
    let participants = list(
        &request["participants"],
        MAX_PARTICIPANTS,
        "bad_participants",
    )?;
    let mut question = Question {
        date,
        meeting,
        kind,
        participants: Vec::new(),
        people: Vec::new(),
    };
    for p in participants {
        let fields = ["lat", "lon", "walk", "transit", "bike", "car", "people"];
        let p = object(p, &fields).map_err(|_| "bad_participants")?;
        let (lat, lon) = position(p)?;
        let mode = |name: &str| p[name].as_bool().ok_or("bad_participants");
        let people = p["people"]
            .as_u64()
            .filter(|n| (1..=MAX_PEOPLE).contains(n))
            .ok_or("bad_participants")?;
        question.participants.push(Participant {
            lat,
            lon,
            walk: mode("walk")?,
            transit: mode("transit")?,
            bike: mode("bike")?,
            car: mode("car")?,
        });
        question.people.push(people as u32);
    }
    Ok(question)
}

fn place_type(value: &Value) -> Result<PlaceType, &'static str> {
    value
        .as_str()
        .and_then(PlaceType::parse)
        .ok_or("bad_place_type")
}

fn proposals(engine: &Engine, request: &Value) -> Result<Value, &'static str> {
    let request = object(request, &["meetingTime", "placeType", "participants"])?;
    let q = question(engine, request)?;
    let proposals = method::propose(
        engine,
        q.date,
        q.meeting,
        q.kind,
        &q.participants,
        &q.people,
    );
    // The tables of the answer: the zones kept (a station has none), every place shown, the
    // proposals as indices of the places
    let (mut zones, mut places, mut proposed) = (Vec::new(), Vec::new(), Vec::new());
    for proposal in proposals {
        let zone_index = proposal.zone.map(|z| {
            let zone = &engine.zones()[z as usize];
            let others: Vec<Value> = proposal
                .others
                .iter()
                .map(|&m| {
                    let t = engine.target(m);
                    json!({ "id": t.id, "name": t.name, "category": t.category,
                            "lat": t.lat, "lon": t.lon })
                })
                .collect();
            zones.push(json!({ "name": zone.name, "kind": zone.kind.name(),
                               "places": [], "others": others }));
            zones.len() - 1
        });
        for (k, scored) in proposal.places.iter().enumerate() {
            let mut value = place_value(engine, scored);
            if let Some(z) = zone_index {
                value.insert("zone".into(), json!(z));
                zones[z]["places"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(places.len()));
            }
            value.insert("score".into(), json!(scored.score));
            let trips: Vec<Value> = scored.trips.iter().map(shown).collect();
            value.insert("trips".into(), json!(trips));
            if k == 0 {
                proposed.push(places.len());
            }
            places.push(Value::Object(value));
        }
    }
    Ok(json!({
        "proposals": proposed,
        "zones": zones,
        "places": places,
        "data": data(engine),
    }))
}

fn place(engine: &Engine, request: &Value) -> Result<Value, &'static str> {
    let request = object(
        request,
        &["meetingTime", "placeType", "participants", "place"],
    )?;
    let q = question(engine, request)?;
    // A place of a zone of the type: only looked up among the candidates, never used otherwise
    let target = request["place"]
        .as_str()
        .filter(|id| id.len() <= MAX_PLACE_ID)
        .and_then(|id| engine.find(id))
        .filter(|&t| {
            let zone = engine.target(t).zone;
            zone.is_some_and(|z| engine.zones()[z as usize].kind == q.kind)
        })
        .ok_or("invalid_place")?;
    let scored = method::place(
        engine,
        q.date,
        q.meeting,
        q.kind,
        &q.participants,
        &q.people,
        target,
    );
    let mut value = place_value(engine, &scored);
    value.insert("reachable".into(), json!(scored.score.is_some()));
    if let Some(score) = scored.score {
        value.insert("score".into(), json!(score));
    }
    let trips: Vec<Value> = scored.trips.iter().map(shown).collect();
    value.insert("trips".into(), json!(trips));
    Ok(json!({ "place": value, "data": data(engine) }))
}

/// A place's description: id, name, category, position and the parts of its address known.
fn place_value(engine: &Engine, scored: &Scored) -> Map<String, Value> {
    let t = engine.target(scored.target);
    let mut value = Map::new();
    value.insert("id".into(), json!(t.id));
    value.insert("name".into(), json!(t.name));
    value.insert("category".into(), json!(t.category));
    value.insert("lat".into(), json!(t.lat));
    value.insert("lon".into(), json!(t.lon));
    for (name, text) in [
        ("street", &t.street),
        ("postcode", &t.postcode),
        ("city", &t.city),
    ] {
        if !text.is_empty() {
            value.insert(name.into(), json!(text));
        }
    }
    value
}

/// A participant's trip as shown, or null.
fn shown(trip: &Option<Shown>) -> Value {
    let Some(trip) = trip else {
        return Value::Null;
    };
    let mut value = Map::new();
    value.insert("mode".into(), json!(trip.mode.name()));
    value.insert("seconds".into(), json!(trip.seconds));
    value.insert("travel".into(), json!(trip.travel));
    if let (Some(departure), Some(arrival)) = (trip.departure, trip.arrival) {
        value.insert("departure".into(), json!(departure));
        value.insert("arrival".into(), json!(arrival));
    }
    let legs: Vec<Value> = trip.legs.iter().map(leg).collect();
    value.insert("legs".into(), json!(legs));
    Value::Object(value)
}

/// The places file's version, as the answers give it.
fn data(engine: &Engine) -> Value {
    json!({ "sources": engine.sources, "sha256": engine.places_version })
}

fn times(engine: &Engine, request: &Value) -> Result<Value, &'static str> {
    let request = object(request, &["meetingTime", "placeType", "participants"])?;
    let (date, meeting) = meeting_time(engine, &request["meetingTime"])?;
    let kind = place_type(&request["placeType"])?;
    let participants = list(
        &request["participants"],
        MAX_PARTICIPANTS,
        "bad_participants",
    )?
    .iter()
    .map(|p| {
        let p = object(p, &["lat", "lon", "walk", "transit", "bike", "car"])
            .map_err(|_| "bad_participants")?;
        let (lat, lon) = position(p)?;
        let mode = |name: &str| p[name].as_bool().ok_or("bad_participants");
        // Optional: a middleware of before the bike or the car asks without them
        let optional_mode = |name: &str| match p.get(name) {
            None => Ok(false),
            Some(value) => value.as_bool().ok_or("bad_participants"),
        };
        Ok(Participant {
            lat,
            lon,
            walk: mode("walk")?,
            transit: mode("transit")?,
            bike: optional_mode("bike")?,
            car: optional_mode("car")?,
        })
    })
    .collect::<Result<Vec<_>, &str>>()?;
    let times: Vec<Value> = engine
        .times(date, meeting, kind, &participants)
        .into_iter()
        .map(|t| json!({ "walk": t.walk, "transit": t.transit, "bike": t.bike, "car": t.car }))
        .collect();
    Ok(json!({
        "places": engine.places_version,
        "gtfs": engine.gtfs_version,
        "times": times,
    }))
}

fn trips(engine: &Engine, request: &Value) -> Result<Value, &'static str> {
    let request = object(request, &["meetingTime", "trips"])?;
    let (date, meeting) = meeting_time(engine, &request["meetingTime"])?;
    let asked = list(&request["trips"], MAX_TRIPS, "bad_trips")?
        .iter()
        .map(|t| {
            let t = object(t, &["from", "to"]).map_err(|_| "bad_trips")?;
            let from = object(&t["from"], &["lat", "lon"]).map_err(|_| "bad_trips")?;
            let to = t["to"].as_str().ok_or("bad_trips")?;
            if !engine.knows(to) {
                return Err("unknown_place");
            }
            Ok((position(from)?, to))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    let trips: Vec<Value> = engine
        .trips(date, meeting, &asked)
        .iter()
        .map(|t| t.as_ref().map_or(Value::Null, trip))
        .collect();
    Ok(json!({ "gtfs": engine.gtfs_version, "trips": trips }))
}

fn paths(engine: &Engine, request: &Value) -> Result<Value, &'static str> {
    let request = object(request, &["paths"])?;
    let asked = list(&request["paths"], MAX_PATHS, "bad_paths")?
        .iter()
        .map(|p| {
            let p = object(p, &["from", "to", "mode"]).map_err(|_| "bad_paths")?;
            let from = object(&p["from"], &["lat", "lon"]).map_err(|_| "bad_paths")?;
            let to = p["to"].as_str().ok_or("bad_paths")?;
            let mode = p["mode"]
                .as_str()
                .and_then(StreetMode::parse)
                .ok_or("bad_paths")?;
            if !engine.knows(to) {
                return Err("unknown_place");
            }
            Ok((position(from)?, to, mode))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    let paths: Vec<Value> = engine
        .paths(&asked)
        .iter()
        .map(|p| {
            p.as_ref().map_or(Value::Null, |p| {
                json!({
                    "seconds": p.seconds,
                    "path": { "points": engine::polyline(&p.path), "precision": 5 },
                })
            })
        })
        .collect();
    Ok(json!({ "paths": paths }))
}

/// A leg as the middleware's `Leg` reads it, times as seconds from the meeting time.
fn leg(leg: &Leg) -> Value {
    let mut value = Map::new();
    value.insert("mode".into(), json!(leg.mode));
    value.insert("departure".into(), json!(leg.departure));
    value.insert("arrival".into(), json!(leg.arrival));
    value.insert(
        "path".into(),
        json!({ "points": engine::polyline(&leg.path), "precision": 5 }),
    );
    // Left out when empty, as the middleware's `omitempty`.
    for (name, text) in [
        ("from", &leg.from),
        ("to", &leg.to),
        ("line", &leg.line),
        ("headsign", &leg.headsign),
        ("color", &leg.color),
    ] {
        if !text.is_empty() {
            value.insert(name.into(), json!(text));
        }
    }
    if leg.stops > 0 {
        value.insert("stops".into(), json!(leg.stops));
    }
    Value::Object(value)
}

/// A trip as the middleware's `Trip` reads it, times as seconds from the meeting time.
fn trip(trip: &Trip) -> Value {
    let legs: Vec<Value> = trip.legs.iter().map(leg).collect();
    json!({
        "seconds": trip.seconds,
        "wait": trip.wait,
        "departure": trip.departure,
        "arrival": trip.arrival,
        "legs": legs,
    })
}

/// An object with only these fields. Kept a `Value`: a field missing reads as null (a `Map`
/// would panic).
fn object<'a>(value: &'a Value, fields: &[&str]) -> Result<&'a Value, &'static str> {
    let object = value.as_object().ok_or("bad_request")?;
    if object.keys().any(|k| !fields.contains(&k.as_str())) {
        return Err("unknown_field");
    }
    Ok(value)
}

/// A list of 1 to `max` items.
fn list<'a>(value: &'a Value, max: usize, code: &'static str) -> Result<&'a [Value], &'static str> {
    match value.as_array() {
        Some(items) if (1..=max).contains(&items.len()) => Ok(items),
        _ => Err(code),
    }
}

fn position(object: &Value) -> Result<(f64, f64), &'static str> {
    let lat = object.get("lat").and_then(Value::as_f64);
    let lon = object.get("lon").and_then(Value::as_f64);
    match (lat, lon) {
        (Some(lat), Some(lon)) if lat.abs() <= 90.0 && lon.abs() <= 180.0 => Ok((lat, lon)),
        _ => Err("bad_position"),
    }
}

/// "YYYY-MM-DDTHH:MM", a day of the timetable: the date and the seconds since its midnight.
fn meeting_time(engine: &Engine, value: &Value) -> Result<(Date, Time), &'static str> {
    let text = value.as_str().ok_or("bad_meeting_time")?;
    let digits = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = text.get(range)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let bytes = text.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':')];
    let shape = bytes.len() == 16 && separators.iter().all(|&(i, c)| bytes[i] == c);
    let parsed = shape
        .then(|| {
            let date = Date::from_ymd(digits(0..4)? as i32, digits(5..7)?, digits(8..10)?)?;
            let (hour, minute) = (digits(11..13)?, digits(14..16)?);
            (hour < 24 && minute < 60).then_some((date, (hour * 3600 + minute * 60) as Time))
        })
        .flatten();
    let (date, time) = parsed.ok_or("bad_meeting_time")?;
    match engine.days() {
        Some((first, last)) if first <= date && date <= last => Ok((date, time)),
        _ => Err("outside_timetable"),
    }
}
