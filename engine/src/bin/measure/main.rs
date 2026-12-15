//! Measures on real data, for development (the service is `engine`, `src/main.rs`):
//!
//! - `measure stats <gtfs-dirs> <YYYYMMDD> [HH:MM HH:MM]`: a feed's size, the connections of a
//!   day (from its midnight to the next one) and those of a window.
//! - `measure walks <osm.pbf> <gtfs-dirs> <places.json> [<stop name> <stop name>]`: the walking
//!   graph, the stops and places placed on it, the walks between stops (10 min at most) and
//!   between places and stops (15 min); with two stop names or ids, the walk between them.
//! - `measure route <osm.pbf> <gtfs-dirs> <YYYYMMDD> <HH:MM> <lat,lon> <lat,lon>`: the earliest
//!   arrival leaving at that time (Connection Scan), and its steps.
//! - `measure profile <osm.pbf> <gtfs-dirs> <places.json> <YYYYMMDD> <HH:MM> <lat,lon> [category]`:
//!   one participant on foot and transit, a meeting at that time: the best time to every place
//!   (the profile scan), the best places of a category, and the trip to the first one.
//! - `measure oracle <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <oracle-dir> <YYYYMMDD> <HH:MM>`:
//!   for the groups of `scripts/eval/kesako.js` (`drawGroups`, as JSON), each person's transit and
//!   walking times to every bar of its oracle, beside MOTIS's; tab-separated, for comparison.
//! - `measure bench <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <YYYYMMDD> <HH:MM> <category> <k>`:
//!   the work of a request for k participants on foot and transit (the people of the groups taken
//!   k at a time), each participant scanned alone, then all in one pass.
//! - `measure zone-walks <osm.pbf> <places.json> <seconds>`: the walks of at most that many seconds
//!   between the candidate places, as JSON on the standard output, for the figures of
//!   `scripts/zones-steps.js`; what it did on the error output.
//!
//! `<gtfs-dirs>`: one unzipped feed, or several separated by commas, the network's first
//! (`gtfs/,sncf/`: Tisséo's, then the SNCF's cut to its area; `Feed::load_all`).

mod common;
mod compare;
mod network;
mod trips;

use std::process::ExitCode;

const USAGE: &str = "usage:
  measure stats <gtfs-dirs> <YYYYMMDD> [HH:MM HH:MM]
  measure walks <osm.pbf> <gtfs-dirs> <places.json> [<stop name or id> <stop name or id>]
  measure route <osm.pbf> <gtfs-dirs> <YYYYMMDD> <HH:MM> <lat,lon> <lat,lon>
  measure profile <osm.pbf> <gtfs-dirs> <places.json> <YYYYMMDD> <HH:MM> <lat,lon> [category]
  measure oracle <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <oracle-dir> <YYYYMMDD> <HH:MM>
  measure bench <osm.pbf> <gtfs-dirs> <places.json> <groups.json> <YYYYMMDD> <HH:MM> <category> <k>
  measure zone-walks <osm.pbf> <places.json> <seconds>
<gtfs-dirs>: unzipped feeds separated by commas, the network's first";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = match args.as_slice() {
        ["stats", dir, date] => network::stats(dir, date, None),
        ["stats", dir, date, from, to] => network::stats(dir, date, Some((from, to))),
        ["walks", osm, gtfs, places] => network::walks(osm, gtfs, places, None),
        ["walks", osm, gtfs, places, a, b] => network::walks(osm, gtfs, places, Some((a, b))),
        ["route", osm, gtfs, date, time, from, to] => trips::route(osm, gtfs, date, time, from, to),
        ["profile", osm, gtfs, places, date, time, from] => {
            trips::profile(osm, gtfs, places, date, time, from, "amenity=bar")
        }
        ["profile", osm, gtfs, places, date, time, from, category] => {
            trips::profile(osm, gtfs, places, date, time, from, category)
        }
        ["oracle", osm, gtfs, places, groups, dir, date, time] => {
            compare::oracle(osm, gtfs, places, groups, dir, date, time)
        }
        ["bench", osm, gtfs, places, groups, date, time, category, k] => {
            compare::bench(osm, gtfs, places, groups, date, time, category, k)
        }
        ["zone-walks", osm, places, seconds] => network::zone_walks(osm, places, seconds),
        _ => Err(USAGE.to_string()),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
