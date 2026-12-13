//! The engine on `tests/fixtures/mini` and a street from Saint-Cyprien (stop C) to Carmes (A),
//! then up to Esquirol (B). On Monday 2026-12-14, T1 (line B, a tram) leaves Carmes at 08:00 and
//! reaches Saint-Cyprien at 08:10, passing Esquirol without stopping for anyone.

mod common;

use common::mini_engine;
use engine::date::Date;
use engine::engine::{Participant, PlaceType};

const MONDAY: &str = "20261214";
/// Next to Carmes (A), 16 m west of it.
const ORIGIN: (f64, f64) = (43.5978, 1.4455);

fn hm(h: i32, m: i32) -> i32 {
    h * 3600 + m * 60
}

fn person(walk: bool, transit: bool) -> Participant {
    Participant {
        lat: ORIGIN.0,
        lon: ORIGIN.1,
        walk,
        transit,
        bike: false,
        car: false,
    }
}

#[test]
fn candidates_follow_the_file() {
    let engine = mini_engine();
    let bars: Vec<&str> = engine.candidates(PlaceType::Bar).collect();
    assert_eq!(
        bars,
        ["node/1", "node/3"],
        "bars and pubs, in the file's order"
    );
    let stations: Vec<&str> = engine.candidates(PlaceType::Station).collect();
    assert_eq!(stations, ["stop/A"]);
    assert!(engine.knows("node/2"));
    assert!(!engine.knows("a bakery"));
    assert_eq!(engine.gtfs_version, "20261201-20261231");
    assert_eq!(engine.places_version.len(), 12);
}

#[test]
fn times_on_foot_and_by_transit() {
    let engine = mini_engine();
    let monday = Date::parse(MONDAY).unwrap();
    let people = [person(true, true), person(false, true), person(true, false)];
    let times = engine.times(monday, hm(8, 10), PlaceType::Bar, &people);

    // On foot and transit: the walk all the way to Saint-Cyprien (1.1 km), and the tram (16 m to
    // Carmes, 08:00 → 08:10, 16 m to the bar).
    let walk = times[0].walk.as_ref().unwrap();
    let transit = times[0].transit.as_ref().unwrap();
    assert!((750..900).contains(&walk[0].unwrap()), "{walk:?}");
    assert!((600..660).contains(&transit[0].unwrap()), "{transit:?}");
    assert!(walk[1].unwrap() < 60, "the pub next door: {walk:?}");
    assert_eq!(transit[1], None, "the walk mode gives the pub, not transit");

    // Transit only: places within 15 min are still reached on foot (the bar is 13 min away).
    assert_eq!(times[1].walk.as_ref(), Some(walk));
    assert_eq!(times[1].transit.as_ref(), Some(transit));
    let esquirol = Participant {
        lat: 43.6000,
        lon: 1.4442,
        walk: false,
        transit: true,
        bike: false,
        car: false,
    };
    let from_esquirol = engine.times(monday, hm(8, 10), PlaceType::Bar, &[esquirol]);
    let far = from_esquirol[0].walk.as_ref().unwrap();
    assert_eq!(
        far[0], None,
        "17 min on foot: beyond the 15 min of transit only"
    );
    assert!(far[1].is_some());

    // On foot only.
    assert_eq!(times[2].walk.as_ref(), Some(walk));
    assert_eq!(times[2].transit, None);
}

#[test]
fn transit_within_the_tolerance() {
    let engine = mini_engine();
    let monday = Date::parse(MONDAY).unwrap();
    let at = |meeting| engine.times(monday, meeting, PlaceType::Bar, &[person(true, true)]);
    // The tram reaches Saint-Cyprien at 08:10, the bar 12 s later.
    let late = at(hm(8, 0))[0].transit.clone().unwrap();
    assert_eq!(late[0], None, "arriving after 08:10, more than 10 min late");
    let early = at(hm(8, 15))[0].transit.clone().unwrap();
    let on_time = at(hm(8, 10))[0].transit.clone().unwrap();
    assert!(
        early[0].unwrap() > on_time[0].unwrap(),
        "the wait until 08:15 counts"
    );
}

#[test]
fn far_from_any_street() {
    let engine = mini_engine();
    let monday = Date::parse(MONDAY).unwrap();
    let away = Participant {
        lat: 43.0,
        lon: 1.0,
        walk: true,
        transit: true,
        bike: true,
        car: true,
    };
    let times = engine.times(monday, hm(8, 10), PlaceType::Bar, &[away]);
    assert_eq!(times[0].walk, Some(vec![None, None]));
    assert_eq!(times[0].transit, Some(vec![None, None]));
    assert_eq!(times[0].bike, Some(vec![None, None]));
    assert_eq!(times[0].car, Some(vec![None, None]));
}

#[test]
fn a_trip_and_its_legs() {
    let engine = mini_engine();
    let monday = Date::parse(MONDAY).unwrap();
    let meeting = hm(8, 10);
    let trips = engine.trips(
        monday,
        meeting,
        &[
            (ORIGIN, "node/1"),
            (ORIGIN, "node/3"),
            ((43.0, 1.0), "node/1"),
            (ORIGIN, "node/1"),
        ],
    );
    let trip = trips[0].as_ref().unwrap();
    let modes: Vec<&str> = trip.legs.iter().map(|l| l.mode).collect();
    assert_eq!(modes, ["WALK", "TRAM", "WALK"]);
    let ride = &trip.legs[1];
    assert_eq!(
        (ride.from.as_str(), ride.to.as_str()),
        ("Carmes, quai 1", "Saint-Cyprien")
    );
    assert_eq!((ride.departure, ride.arrival), (-600, 0), "08:00 → 08:10");
    assert_eq!(
        (
            ride.line.as_str(),
            ride.headsign.as_str(),
            ride.color.as_str()
        ),
        ("B", "Terminus B", ""),
        "B's colour `red` is not valid"
    );
    assert_eq!(ride.stops, 2, "Esquirol passed, Saint-Cyprien");
    assert_eq!(ride.path.len(), 3, "through the three stops");
    assert_eq!(trip.legs[0].to, "Carmes, quai 1");
    assert_eq!(trip.legs[0].path[0], ORIGIN);
    assert_eq!(trip.legs[2].from, "Saint-Cyprien");
    assert_eq!(trip.legs[0].departure, trip.departure);
    assert_eq!(trip.legs[2].arrival, trip.arrival);
    assert_eq!(trip.wait, 0);

    // As `times` counts it.
    let times = engine.times(monday, meeting, PlaceType::Bar, &[person(true, true)]);
    let counted = times[0].transit.as_ref().unwrap()[0].unwrap();
    assert_eq!(trip.seconds as u32, counted);

    assert_eq!(trips[1], None, "the pub is reached on foot only");
    assert_eq!(trips[2], None, "an origin far from any street");
    assert_eq!(trips[3], trips[0], "an origin met again");
}

#[test]
fn a_trip_arriving_early_waits() {
    let engine = mini_engine();
    let monday = Date::parse(MONDAY).unwrap();
    let trip = engine.trips(monday, hm(8, 20), &[(ORIGIN, "node/1")])[0]
        .clone()
        .unwrap();
    assert_eq!(trip.wait, -trip.arrival);
    assert!(trip.wait > 9 * 60);
    assert_eq!(
        trip.seconds, -trip.departure,
        "from leaving to the meeting time"
    );
}

#[test]
fn a_trip_of_the_day_before() {
    // Monday's T3 leaves Carmes at 23:50, Esquirol at 00:10 and reaches Saint-Cyprien at 00:20
    // on Tuesday: boarded at Esquirol (3 min 30 s on foot), the latest departure.
    let engine = mini_engine();
    let tuesday = Date::parse("20261215").unwrap();
    let trip = engine.trips(tuesday, hm(0, 25), &[(ORIGIN, "node/1")])[0]
        .clone()
        .unwrap();
    let ride = &trip.legs[1];
    assert_eq!(ride.from, "Esquirol");
    assert_eq!((ride.departure, ride.arrival), (-hm(0, 15), -hm(0, 5)));
    assert_eq!((ride.line.as_str(), ride.mode), ("A", "SUBWAY"));
    assert_eq!(ride.headsign, "Terminus A");
    assert_eq!(ride.color, "#E3007A");
    assert_eq!(ride.stops, 1);
}

#[test]
fn by_bike_one_way_streets_kept() {
    let engine = mini_engine();
    let monday = Date::parse(MONDAY).unwrap();
    let at = |lat, lon, bike| Participant {
        lat,
        lon,
        walk: false,
        transit: false,
        bike,
        car: false,
    };
    // From Carmes: the bar by Saint-Cyprien, 1.1 km at 15 km/h (4.5 min), and the pub next door;
    // nothing else asked.
    let times = engine.times(
        monday,
        hm(8, 10),
        PlaceType::Bar,
        &[at(ORIGIN.0, ORIGIN.1, true)],
    );
    let rides = times[0].bike.as_ref().unwrap();
    assert!((260..300).contains(&rides[0].unwrap()), "{rides:?}");
    assert!(rides[1].unwrap() < 60, "{rides:?}");
    assert_eq!(
        (times[0].walk.as_ref(), times[0].transit.as_ref()),
        (None, None)
    );
    // To the café by Esquirol, with the one-way street; back from Esquirol, not against it but by
    // Saint-Cyprien: the bar there first, then the pub by Carmes (2.1 km, 8.4 min, not 80 s).
    let cafe = engine.times(
        monday,
        hm(8, 10),
        PlaceType::Cafe,
        &[at(ORIGIN.0, ORIGIN.1, true)],
    );
    assert!(cafe[0].bike.as_ref().unwrap()[0].is_some());
    let back = engine.times(
        monday,
        hm(8, 10),
        PlaceType::Bar,
        &[at(43.6000, 1.4442, true)],
    );
    let back = back[0].bike.as_ref().unwrap();
    let (bar, pub_) = (back[0].unwrap(), back[1].unwrap());
    assert!(
        (230..280).contains(&bar) && (470..530).contains(&pub_),
        "{back:?}"
    );
    // Without the bike mode, no bike times.
    let walker = engine.times(
        monday,
        hm(8, 10),
        PlaceType::Bar,
        &[at(ORIGIN.0, ORIGIN.1, false)],
    );
    assert_eq!(walker[0].bike, None);
}

#[test]
fn by_car_then_on_foot_to_the_door() {
    let engine = mini_engine();
    let monday = Date::parse(MONDAY).unwrap();
    let driver = Participant {
        lat: ORIGIN.0,
        lon: ORIGIN.1,
        walk: false,
        transit: false,
        bike: false,
        car: true,
    };
    // From Carmes: the bar by Saint-Cyprien, 1.1 km at 50 km/h (80 s), plus a few metres on foot.
    let times = engine.times(monday, hm(8, 10), PlaceType::Bar, &[driver]);
    let drives = times[0].car.as_ref().unwrap();
    assert!((70..120).contains(&drives[0].unwrap()), "{drives:?}");
    assert!(drives[1].unwrap() < 30, "the pub next door: {drives:?}");
    assert_eq!(times[0].bike, None);
    // The café by Esquirol: no road there; parked at Carmes, ~250 m on foot at 5 km/h (3 min).
    let cafe = engine.times(monday, hm(8, 10), PlaceType::Cafe, &[driver]);
    let on_foot = cafe[0].car.as_ref().unwrap()[0].unwrap();
    assert!((150..240).contains(&on_foot), "{on_foot}");
}
