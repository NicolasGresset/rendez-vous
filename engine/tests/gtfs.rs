//! Loading `tests/fixtures/mini`: stations left out, a quoted name, rows out of order, a
//! service with weekdays and exceptions, a trip running past midnight, boarding and getting off
//! forbidden at some stops.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use engine::csa::{by_arrival, by_departure, Day};
use engine::date::Date;
use engine::gtfs::{Connection, Feed, Run};

const DAY: i32 = 24 * 3600;

fn mini() -> Feed {
    Feed::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mini")).unwrap()
}

fn date(text: &str) -> Date {
    Date::parse(text).unwrap()
}

fn hm(h: i32, m: i32) -> i32 {
    h * 3600 + m * 60
}

/// (from, to, departure, arrival) by stop ids, easier to read than indices.
fn hops(feed: &Feed, connections: &[Connection]) -> Vec<(String, String, i32, i32)> {
    connections
        .iter()
        .map(|c| {
            (
                feed.stops[c.from as usize].id.clone(),
                feed.stops[c.to as usize].id.clone(),
                c.departure,
                c.arrival,
            )
        })
        .collect()
}

fn owned(rows: &[(&str, &str, i32, i32)]) -> Vec<(String, String, i32, i32)> {
    rows.iter()
        .map(|&(a, b, d, r)| (a.to_string(), b.to_string(), d, r))
        .collect()
}

#[test]
fn stops_and_trips() {
    let feed = mini();
    let ids: Vec<&str> = feed.stops.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["A", "B", "C"], "the station S is left out");
    assert_eq!(feed.stops[0].name, "Carmes, quai 1");
    assert_eq!(feed.trips.len(), 3);
    let t1 = &feed.trips[0];
    let stops: Vec<u32> = feed.stop_times_of(t1).iter().map(|s| s.stop).collect();
    assert_eq!(stops, [0, 1, 2], "stop times sorted by stop_sequence");
    assert_eq!(t1.headsign, "Terminus B");
    assert_eq!(feed.trips[1].headsign, "");
}

#[test]
fn routes() {
    let feed = mini();
    let a = &feed.routes["A"];
    assert_eq!((a.name.as_str(), a.kind), ("A", 1));
    assert_eq!(a.color.as_deref(), Some("E3007A"));
    let b = &feed.routes["B"];
    assert_eq!(b.kind, 0);
    assert_eq!(
        b.color, None,
        "`red` is not a colour of six hexadecimal digits"
    );
}

#[test]
fn a_weekday_with_a_trip_past_midnight() {
    let feed = mini();
    let monday = date("20261214");
    let (connections, runs) = feed.connections(monday, 0, 2 * DAY);
    assert_eq!(
        hops(&feed, &connections),
        owned(&[
            ("A", "B", hm(8, 0), hm(8, 4)),
            ("B", "C", hm(8, 5), hm(8, 10)),
            ("A", "B", hm(23, 50), hm(24, 10)),
            ("B", "C", hm(24, 10), hm(24, 20)),
        ])
    );
    assert!(runs.iter().all(|r| r.service_day == monday));

    let (until_midnight, _) = feed.connections(monday, 0, DAY);
    assert_eq!(
        until_midnight.len(),
        2,
        "arriving after the window's end, left out"
    );
}

#[test]
fn exceptions_and_the_day_before() {
    let feed = mini();
    let tuesday = date("20261215");
    let (connections, runs) = feed.connections(tuesday, 0, DAY);
    // WEEK is removed that day and EXTRA added; Monday's T3 is still running after midnight.
    assert_eq!(
        hops(&feed, &connections),
        owned(&[
            ("B", "C", hm(0, 10), hm(0, 20)),
            ("A", "B", hm(9, 0), hm(9, 6))
        ])
    );
    let first = runs[connections[0].run as usize];
    assert_eq!(feed.trips[first.trip as usize].id, "T3");
    assert_eq!(first.service_day, date("20261214"));

    let (from_the_evening_before, _) = feed.connections(tuesday, -hm(1, 0), DAY);
    assert_eq!(
        hops(&feed, &from_the_evening_before)[0],
        ("A".to_string(), "B".to_string(), -hm(0, 10), hm(0, 10))
    );

    // WEEK runs Monday to Friday: on Saturday, only Friday's T3 after midnight.
    let (saturday, _) = feed.connections(date("20261219"), 0, DAY);
    assert_eq!(
        hops(&feed, &saturday),
        owned(&[("B", "C", hm(0, 10), hm(0, 20))])
    );
    let (sunday, _) = feed.connections(date("20261220"), 0, DAY);
    assert!(sunday.is_empty());
}

#[test]
fn boarding_and_getting_off() {
    let feed = mini();
    let (connections, _) = feed.connections(date("20261214"), 0, DAY);
    // T1: A (no getting off) → B (neither boarding nor getting off) → C (no boarding).
    assert!(connections[0].boarding && !connections[0].alighting);
    assert!(!connections[1].boarding && connections[1].alighting);
}

/// A fresh directory with the given files, another one at each call: the tests run side by side.
fn feed_dir(name: &str, files: &[(&str, &str)]) -> PathBuf {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("engine-test-{id}-{call}-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, content) in files {
        std::fs::write(dir.join(file), content).unwrap();
    }
    dir
}

#[test]
fn errors_name_the_file_and_the_line() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon\nA,a,43.6,1.4\n";
    let trips = "route_id,service_id,trip_id\nR,S,T\n";
    let routes = "route_id,route_short_name,route_type\nR,R,3\n";

    let dir = feed_dir(
        "column",
        &[("stops.txt", "stop_id,stop_lat,stop_lon\nA,43.6,1.4\n")],
    );
    let error = Feed::load(&dir).unwrap_err().to_string();
    assert_eq!(error, "stops.txt: no column stop_name");

    let dir = feed_dir(
        "stop",
        &[
            ("stops.txt", stops),
            ("routes.txt", routes),
            ("trips.txt", trips),
            (
                "stop_times.txt",
                "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT,08:00:00,08:00:00,A,1\nT,,,Z,2\n",
            ),
        ],
    );
    let error = Feed::load(&dir).unwrap_err().to_string();
    assert_eq!(
        error,
        "stop_times.txt line 3: unknown stop_id, or not a stop point"
    );

    let dir = feed_dir("missing", &[("stops.txt", stops)]);
    let error = Feed::load(&dir).unwrap_err().to_string();
    assert!(error.contains("routes.txt"), "{error}");
}

/// 40 stops passed within the same minute, as a bus does along a street: the hops all have the
/// same departure and arrival, and must stay in the trip's order. Earlier trips listed after it
/// make the sort move things around.
fn within_the_same_minute() -> Feed {
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    let mut stop_times =
        String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    for i in 0..40 {
        stops.push_str(&format!("S{i},s,43.6,1.4\n"));
        stop_times.push_str(&format!("T,10:00:00,10:00:00,S{i},{i}\n"));
    }
    let mut trips = String::from("route_id,service_id,trip_id\nR,S,T\n");
    for u in 0..40 {
        trips.push_str(&format!("R,S,U{u}\n"));
        stop_times.push_str(&format!("U{u},09:{u:02}:00,09:{u:02}:00,S0,1\n"));
        stop_times.push_str(&format!("U{u},09:{u:02}:30,09:{u:02}:30,S1,2\n"));
    }
    let dir = feed_dir(
        "minute",
        &[
            ("stops.txt", &stops),
            (
                "routes.txt",
                "route_id,route_short_name,route_type\nR,R,3\n",
            ),
            ("trips.txt", &trips),
            (
                "calendar_dates.txt",
                "service_id,date,exception_type\nS,20261215,1\n",
            ),
            ("stop_times.txt", &stop_times),
        ],
    );
    Feed::load(&dir).unwrap()
}

#[test]
fn hops_within_the_same_minute_keep_their_order() {
    let feed = within_the_same_minute();
    let (connections, _) = feed.connections(date("20261215"), 0, DAY);
    let from: Vec<u32> = connections
        .iter()
        .filter(|c| c.departure == 10 * 3600)
        .map(|c| c.from)
        .collect();
    assert_eq!(from, (0..39).collect::<Vec<u32>>());
}

/// A connection as a request sees it: its hop, its trip and the trip's service day.
fn ridden(
    feed: &Feed,
    runs: &[Run],
    connections: &[Connection],
) -> Vec<(u32, u32, i32, i32, String, Date)> {
    connections
        .iter()
        .map(|c| {
            let run = runs[c.run as usize];
            let trip = feed.trips[run.trip as usize].id.clone();
            (c.from, c.to, c.departure, c.arrival, trip, run.service_day)
        })
        .collect()
}

#[test]
fn a_window_cut_from_the_day_is_the_feeds() {
    // Every meeting of the day, each quarter hour: the window of [meeting − 90 min, meeting +
    // 10 min] cut from the day's connections holds the feed's, in the same order by arrival, and
    // by departure once sorted back; the day before's trips included (Tuesday).
    let mini = mini();
    let minute = within_the_same_minute();
    for (feed, day) in [
        (&mini, "20261214"),
        (&mini, "20261215"),
        (&minute, "20261215"),
    ] {
        let date = date(day);
        let whole = Day::new(feed, date, -hm(1, 30), DAY + hm(0, 10));
        for quarter in 0..96 {
            let meeting = quarter * 15 * 60;
            let (from, to) = (meeting - hm(1, 30), meeting + hm(0, 10));
            let (connections, runs) = feed.connections(date, from, to);
            let window = whole.window(from, to);
            assert_eq!(
                ridden(feed, &whole.runs, &window),
                ridden(feed, &runs, &by_arrival(&connections)),
                "{day}, meeting at {meeting} s, by arrival"
            );
            assert_eq!(
                ridden(feed, &whole.runs, &by_departure(&window)),
                ridden(feed, &runs, &connections),
                "{day}, meeting at {meeting} s, by departure"
            );
        }
    }
}

#[test]
fn transfers() {
    use engine::gtfs::{Transfer, TransferKind};
    let feed = mini();
    // The row from the station S is left out: only stops where vehicles stop.
    assert_eq!(
        feed.transfers,
        [
            Transfer {
                from: 1,
                to: 1,
                kind: TransferKind::AtLeast(180)
            },
            Transfer {
                from: 0,
                to: 2,
                kind: TransferKind::Forbidden
            },
            Transfer {
                from: 1,
                to: 2,
                kind: TransferKind::Possible
            },
        ]
    );
}

#[test]
fn shapes_cut_between_two_stops() {
    let feed = mini();
    let trip = |id: &str| feed.trips.iter().find(|t| t.id == id).unwrap();
    // T1 along SB (its rows out of order): from Carmes to Esquirol, its first bend only.
    assert_eq!(
        feed.shape_between(trip("T1"), 0, 1),
        Some(vec![
            (43.5978, 1.4457),
            (43.5990, 1.4455),
            (43.6000, 1.4442)
        ])
    );
    // From Esquirol on: the second bend, Esquirol's own point not repeated.
    assert_eq!(
        feed.shape_between(trip("T1"), 1, 2),
        Some(vec![
            (43.6000, 1.4442),
            (43.5995, 1.4380),
            (43.5979, 1.4318)
        ])
    );
    assert_eq!(feed.shape_between(trip("T2"), 0, 1), None, "no shape");
    assert_eq!(feed.shape_between(trip("T3"), 0, 2), None, "no distances");
}

/// `tests/fixtures/rail` after `mini`: its own ids (the same as mini's) prefixed with `rail:`,
/// cut to the box of mini's stops; the stops where trains stop.
fn mini_and_rail() -> Feed {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    Feed::load_all(&[&fixtures.join("mini"), &fixtures.join("rail")]).unwrap()
}

#[test]
fn a_second_feed_is_prefixed_and_cut_to_the_first_ones_box() {
    let feed = mini_and_rail();
    let ids: Vec<&str> = feed.stops.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        ["A", "B", "C", "rail:GT", "rail:GV", "rail:GC", "rail:A"],
        "the first feed's ids kept, Loin (outside) left out"
    );
    assert_eq!(feed.stops[3].station, "rail:G");
    assert_eq!(feed.routes["rail:A"].name, "C1");
    assert_eq!(feed.routes["A"].name, "A");
    let trips: Vec<&str> = feed.trips.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        trips,
        ["T1", "T2", "T3", "rail:T1", "rail:T2", "rail:T3"],
        "rail:T4 left with one stop, and out"
    );
    let stops = |trip: usize| -> Vec<&str> {
        let trip = &feed.trips[trip];
        feed.stop_times_of(trip)
            .iter()
            .map(|s| feed.stops[s.stop as usize].id.as_str())
            .collect()
    };
    assert_eq!(stops(3), ["rail:GT", "rail:A"]);
}

#[test]
fn the_days_served_are_the_first_feeds() {
    let feed = mini_and_rail();
    let mini = Some((date("20261201"), date("20261231")));
    assert_eq!(feed.service_days(), mini);
    assert_eq!(
        feed.sources,
        [
            ("mini".to_string(), mini),
            (
                "rail".to_string(),
                Some((date("20261214"), date("20270530")))
            )
        ]
    );
    // The services keep apart: rail's WEEK runs on Monday 14 only, mini's WEEK every weekday
    let (connections, _) = feed.connections(date("20261214"), 0, DAY);
    assert_eq!(
        connections.len(),
        2 + 3,
        "mini's T1 (T3 ends past midnight), rail:T1, T2, T3"
    );
    let (connections, _) = feed.connections(date("20261216"), 0, DAY);
    assert!(hops(&feed, &connections)
        .iter()
        .all(|h| !h.0.starts_with("rail:")));
}

#[test]
fn the_stops_of_trains() {
    let feed = mini_and_rail();
    let trains: Vec<&str> = feed
        .train_stops()
        .iter()
        .zip(&feed.stops)
        .filter(|&(&train, _)| train)
        .map(|(_, stop)| stop.id.as_str())
        .collect();
    assert_eq!(
        trains,
        ["rail:GT", "rail:GV", "rail:A"],
        "not the coach's stop of the station, nor mini's metro and tram"
    );
}

#[test]
fn a_later_feed_missing_is_left_out() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let feed = Feed::load_all(&[&fixtures.join("mini"), &fixtures.join("absent")]).unwrap();
    assert_eq!(feed.stops.len(), 3);
    assert_eq!(feed.sources[1], ("absent".to_string(), None));
    assert!(
        Feed::load_all(&[&fixtures.join("absent"), &fixtures.join("mini")]).is_err(),
        "the first one is needed"
    );
}
