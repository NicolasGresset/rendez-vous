//! `engine stats <gtfs-dir> <YYYYMMDD> [HH:MM HH:MM]`: loads a feed and tells its size, the
//! connections of a day (from its midnight to the next one) and those of a window.

use std::collections::HashSet;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use engine::date::Date;
use engine::gtfs::{Feed, Time};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: engine stats <gtfs-dir> <YYYYMMDD> [HH:MM HH:MM]";
    let (dir, date, window) = match args.as_slice() {
        [command, dir, date] if command == "stats" => (dir, date, None),
        [command, dir, date, from, to] if command == "stats" => {
            (dir, date, Some((from.as_str(), to.as_str())))
        }
        _ => {
            eprintln!("{usage}");
            return ExitCode::FAILURE;
        }
    };
    let Some(date) = Date::parse(date) else {
        eprintln!("not a date: {date}\n{usage}");
        return ExitCode::FAILURE;
    };
    let window = match window.map(|(from, to)| (clock(from), clock(to))) {
        None => None,
        Some((Some(from), Some(to))) => Some((from, to)),
        Some(_) => {
            eprintln!("times are HH:MM\n{usage}");
            return ExitCode::FAILURE;
        }
    };

    let start = Instant::now();
    let feed = match Feed::load(Path::new(dir)) {
        Ok(feed) => feed,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "loaded in {:.2} s: {} stops, {} trips, {} stop times",
        start.elapsed().as_secs_f64(),
        feed.stops.len(),
        feed.trips.len(),
        feed.stop_times.len()
    );

    report(&feed, date, 0, 24 * 3600, "the day");
    if let Some((from, to)) = window {
        report(&feed, date, from, to, "the window");
    }
    ExitCode::SUCCESS
}

fn report(feed: &Feed, date: Date, from: Time, to: Time, what: &str) {
    let start = Instant::now();
    let (connections, runs) = feed.connections(date, from, to);
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    let previous_day = runs.iter().filter(|r| r.service_day != date).count();
    let served: HashSet<u32> = connections.iter().flat_map(|c| [c.from, c.to]).collect();
    println!(
        "{date}, {what} ({}–{}): {} connections ({} runs, {} of them from the day before), \
         {} stops served, listed in {elapsed:.1} ms",
        hhmm(from),
        hhmm(to),
        connections.len(),
        runs.len(),
        previous_day,
        served.len()
    );
}

fn clock(text: &str) -> Option<Time> {
    let (h, m) = text.split_once(':')?;
    let (h, m): (Time, Time) = (h.parse().ok()?, m.parse().ok()?);
    (h >= 0 && (0..60).contains(&m)).then_some(h * 3600 + m * 60)
}

fn hhmm(time: Time) -> String {
    format!("{:02}:{:02}", time / 3600, time % 3600 / 60)
}
