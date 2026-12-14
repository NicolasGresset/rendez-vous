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
//!
//! As the middleware's API: unknown fields refused, a body of 64 KB at most, errors as a fixed
//! code (`{"error": "…"}`) that never echoes the input. `handle` is the whole API without the
//! network, so tests call it directly.

use serde_json::{json, Map, Value};

use crate::date::Date;
use crate::engine::{self, Engine, Participant, PlaceType, StreetMode, Trip};
use crate::gtfs::Time;

/// The largest body read.
pub const MAX_BODY: usize = 64 * 1024;
const MAX_PARTICIPANTS: usize = 10;
const MAX_TRIPS: usize = 500;
const MAX_PATHS: usize = 500;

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

fn times(engine: &Engine, request: &Value) -> Result<Value, &'static str> {
    let request = object(request, &["meetingTime", "placeType", "participants"])?;
    let (date, meeting) = meeting_time(engine, &request["meetingTime"])?;
    let kind = request["placeType"]
        .as_str()
        .and_then(PlaceType::parse)
        .ok_or("bad_place_type")?;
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

/// A trip as the middleware's `Trip` reads it, times as seconds from the meeting time.
fn trip(trip: &Trip) -> Value {
    let legs: Vec<Value> = trip
        .legs
        .iter()
        .map(|leg| {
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
        })
        .collect();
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
