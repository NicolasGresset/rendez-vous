//! An update of a city's data (`update`), its downloads and the engine's loading replaced: which
//! timetables are taken, kept or refused, and that a failure changes nothing.

use std::cell::Cell;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use engine::city::City;
use engine::date::Date;
use engine::update::{due, parse_period, Outcome, Update};
use engine::{Error, Result};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

/// 7 December 2026, a Monday.
const TODAY: &str = "20261207";

/// A city of two feeds, its data folder, and what their addresses give.
struct Test {
    folder: PathBuf,
    city: City,
    answers: HashMap<String, Vec<u8>>,
    force: bool,
    loads: Cell<bool>,
}

impl Test {
    /// Nothing served yet, the OSM extract and the places laid by hand.
    fn new(name: &str) -> Test {
        let folder =
            std::env::temp_dir().join(format!("engine-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cities/toulouse.toml");
        let test = Test {
            folder,
            city: City::load(&file).unwrap(),
            answers: HashMap::new(),
            force: false,
            loads: Cell::new(true),
        };
        test.lay("osm.pbf", "streets 1");
        test.lay("places.json", "places 1");
        test
    }

    fn lay(&self, name: &str, text: &str) {
        fs::create_dir_all(self.folder.join("incoming")).unwrap();
        fs::write(self.folder.join("incoming").join(name), text).unwrap();
    }

    /// What the address of the city's feed `n` gives from now on.
    fn publish(&mut self, n: usize, zip: Vec<u8>) {
        self.answers.insert(self.city.gtfs[n].url.clone(), zip);
    }

    fn withdraw(&mut self, n: usize) {
        self.answers.remove(&self.city.gtfs[n].url);
    }

    fn run(&self) -> Result<Outcome> {
        let outcome = Update {
            city: &self.city,
            folder: &self.folder,
            force: self.force,
            today: Date::parse(TODAY).unwrap(),
            download: &|url, to| match self.answers.get(url) {
                Some(zip) => fs::write(to, zip).map_err(|e| Error::new(e.to_string())),
                None => Err(Error::new("http status: 404")),
            },
            load: &|_| match self.loads.get() {
                true => Ok(()),
                false => Err(Error::new("does not load")),
            },
        }
        .run();
        assert!(!self.folder.join("next").exists(), "nothing left behind");
        // Versions are named to the second
        if outcome.as_ref().is_ok_and(|o| o.version.is_some()) {
            std::thread::sleep(Duration::from_millis(1100));
        }
        outcome
    }

    /// An update that must bring a new version without any warning.
    fn updated(&self) -> String {
        let outcome = self.run().unwrap();
        assert_eq!(outcome.warnings, Vec::<String>::new());
        outcome.version.expect("a new version")
    }

    /// An update that must fail, for this reason, and leave the version served as it was.
    fn refused(&self, reason: &str) {
        let before = (self.served(), self.versions());
        let error = self.run().unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
        assert_eq!((self.served(), self.versions()), before);
    }

    fn served(&self) -> Option<PathBuf> {
        fs::read_link(self.folder.join("current")).ok()
    }

    fn versions(&self) -> Vec<String> {
        let entries = fs::read_dir(self.folder.join("versions"));
        let mut names: Vec<String> = entries
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.folder.join("current").join(path)).unwrap()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// A feed's files: so many trips a day of each `route_type`, every day until `end`.
fn files(trips: &[(u32, usize)], end: &str) -> Vec<(&'static str, String)> {
    let mut routes = String::from("route_id,route_short_name,route_type\n");
    let mut rows = String::from("route_id,service_id,trip_id\n");
    let mut times = String::from("trip_id,stop_id,stop_sequence,arrival_time,departure_time\n");
    for &(kind, count) in trips {
        routes += &format!("R{kind},{kind},{kind}\n");
        for n in 0..count {
            rows += &format!("R{kind},S,T{kind}-{n}\n");
            times += &format!("T{kind}-{n},A,1,08:00:00,08:00:00\n");
            times += &format!("T{kind}-{n},B,2,08:05:00,08:05:00\n");
        }
    }
    vec![
        (
            "stops.txt",
            "stop_id,stop_name,stop_lat,stop_lon\nA,A,43.60,1.44\nB,B,43.61,1.45\n".into(),
        ),
        ("routes.txt", routes),
        ("trips.txt", rows),
        ("stop_times.txt", times),
        (
            "calendar.txt",
            format!(
                "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
                 S,1,1,1,1,1,1,1,20261201,{end}\n"
            ),
        ),
    ]
}

fn zip(files: &[(&str, String)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const METRO: u32 = 1;
const TRAIN: u32 = 2;
const BUS: u32 = 3;

fn feed(trips: &[(u32, usize)]) -> Vec<u8> {
    zip(&files(trips, "20261231"))
}

/// A city served: 10 metro trips, 90 bus ones, and 5 trains in the second feed.
fn served(name: &str) -> Test {
    let mut test = Test::new(name);
    test.publish(0, feed(&[(METRO, 10), (BUS, 90)]));
    test.publish(1, feed(&[(TRAIN, 5)]));
    test.updated();
    test
}

#[test]
fn a_first_version_is_made_of_the_feeds_and_the_files_laid() {
    let test = served("first");
    let name = &test.versions()[0];
    assert_eq!(test.served().unwrap(), Path::new("versions").join(name));
    assert_eq!(test.read("osm.pbf"), "streets 1");
    assert_eq!(test.read("places.json"), "places 1");
    assert!(test.read("gtfs/tisseo/trips.txt").contains("T3-89"));
    assert!(test.read("gtfs/sncf/trips.txt").contains("T2-4"));
    assert!(!test.folder.join("incoming/osm.pbf").exists(), "taken");
}

#[test]
fn a_first_version_needs_the_files_laid() {
    let mut test = Test::new("laid");
    test.publish(0, feed(&[(BUS, 90)]));
    fs::remove_file(test.folder.join("incoming/osm.pbf")).unwrap();
    test.refused("no osm.pbf yet");
}

#[test]
fn nothing_new_changes_nothing_and_counts_as_a_success() {
    let test = served("unchanged");
    let before = test.served();
    fs::remove_file(test.folder.join("last-success")).unwrap();
    let outcome = test.run().unwrap();
    assert_eq!((outcome.version, outcome.warnings.len()), (None, 0));
    assert_eq!(test.served(), before);
    assert!(test.folder.join("last-success").exists());
}

#[test]
fn a_new_timetable_keeps_the_rest_and_the_version_before() {
    let mut test = served("new");
    let first = test.versions()[0].clone();
    fs::create_dir(test.folder.join("versions/by-hand")).unwrap();
    test.publish(0, feed(&[(METRO, 10), (BUS, 91)]));
    let second = test.updated();
    assert_eq!(test.read("osm.pbf"), "streets 1");
    assert!(test.read("gtfs/sncf/trips.txt").contains("T2-4"));
    assert_eq!(test.versions(), [first, second.clone(), "by-hand".into()]);

    test.publish(0, feed(&[(METRO, 10), (BUS, 92)]));
    let third = test.updated();
    assert_eq!(test.versions(), [second, third, "by-hand".into()]);
}

#[test]
fn files_laid_again_make_a_version_by_themselves() {
    let test = served("laid-again");
    test.lay("places.json", "places 2");
    test.updated();
    assert_eq!(test.read("places.json"), "places 2");
    assert_eq!(test.read("osm.pbf"), "streets 1");
}

#[test]
fn the_network_s_feed_must_be_there_and_sound() {
    let mut test = served("unsound");
    test.withdraw(0);
    test.refused("tisseo: http status: 404");

    let whole = feed(&[(METRO, 10), (BUS, 91)]);
    test.publish(0, whole[..whole.len() / 2].to_vec());
    test.refused("not a sound zip");

    // One byte of a file changed, the zip's structure intact: only the CRC tells
    let mut files = files(&[(METRO, 10), (BUS, 91)], "20261231");
    let mut stored = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let store = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, text) in &files {
        stored.start_file(*name, store).unwrap();
        stored.write_all(text.as_bytes()).unwrap();
    }
    let mut stored = stored.finish().unwrap().into_inner();
    let at = stored.windows(5).position(|w| w == b"43.60").unwrap();
    stored[at + 4] = b'1';
    test.publish(0, stored);
    test.refused("stops.txt in the zip");

    files.retain(|(name, _)| *name != "stop_times.txt");
    test.publish(0, zip(&files));
    test.refused("no stop_times.txt");
}

#[test]
fn a_mode_gone_is_refused_unless_forced() {
    let mut test = served("gone");
    test.publish(0, feed(&[(BUS, 100)]));
    test.refused("no SUBWAY on 20261208, 10 trips before");
    test.force = true;
    test.updated();
    assert!(!test.read("gtfs/tisseo/routes.txt").contains("R1,"));
}

#[test]
fn fewer_than_a_fifth_of_the_trips_is_refused() {
    let mut test = served("fewer");
    test.publish(0, feed(&[(METRO, 10), (BUS, 9)]));
    test.refused("19 trips on 20261208, 100 before");
    test.publish(0, feed(&[(METRO, 10), (BUS, 10)]));
    test.updated();
}

#[test]
fn a_timetable_too_short_is_refused() {
    let mut test = served("short");
    test.publish(0, zip(&files(&[(METRO, 10), (BUS, 90)], "20261220")));
    test.refused("it ends on 20261220, 20261221 needed");
    test.publish(0, zip(&files(&[(METRO, 10), (BUS, 90)], "20261221")));
    test.updated();
}

#[test]
fn another_feed_refused_is_kept_as_served_with_a_warning() {
    let mut test = served("kept");
    test.publish(0, feed(&[(METRO, 10), (BUS, 91)]));
    test.withdraw(1);
    let outcome = test.run().unwrap();
    assert!(outcome.version.is_some());
    assert_eq!(
        outcome.warnings,
        ["sncf: http status: 404; the one served is kept"]
    );
    assert!(test.read("gtfs/tisseo/trips.txt").contains("T3-90"));
    assert!(test.read("gtfs/sncf/trips.txt").contains("T2-4"));

    // Refused by the comparison rather than missing; the network unchanged
    test.publish(1, feed(&[(BUS, 5)]));
    let outcome = test.run().unwrap();
    assert_eq!(outcome.version, None);
    assert!(outcome.warnings[0].contains("no RAIL"), "{outcome:?}");

    // Back as it was: nothing to say
    test.publish(1, feed(&[(TRAIN, 5)]));
    let outcome = test.run().unwrap();
    assert_eq!((outcome.version, outcome.warnings.len()), (None, 0));
}

#[test]
fn another_feed_never_had_is_done_without() {
    let mut test = Test::new("without");
    test.publish(0, feed(&[(BUS, 90)]));
    let outcome = test.run().unwrap();
    assert!(outcome.version.is_some());
    assert!(outcome.warnings[0].contains("served without it"));
    assert!(!test.folder.join("current/gtfs/sncf").exists());

    test.publish(1, feed(&[(TRAIN, 5)]));
    test.updated();
    assert!(test.folder.join("current/gtfs/sncf").exists());
}

#[test]
fn a_version_the_engine_does_not_load_is_not_served() {
    let mut test = served("load");
    test.publish(0, feed(&[(METRO, 10), (BUS, 91)]));
    test.lay("places.json", "places 2");
    test.loads.set(false);
    test.refused("does not load");
    assert!(test.folder.join("incoming/places.json").exists(), "kept");
    test.loads.set(true);
    test.updated();
}

#[test]
fn one_update_at_a_time() {
    let test = served("lock");
    let lock = File::create(test.folder.join("update.lock")).unwrap();
    lock.lock().unwrap();
    let error = test.run().unwrap_err().to_string();
    assert!(error.contains("another update"), "{error}");
}

#[test]
fn an_update_is_due_by_the_age_of_the_last_success() {
    let test = Test::new("due");
    let hour = Duration::from_secs(3600);
    assert!(due(&test.folder, hour), "never done");
    let file = File::create(test.folder.join("last-success")).unwrap();
    assert!(!due(&test.folder, hour));
    let before = std::time::SystemTime::now() - 2 * hour;
    file.set_modified(before).unwrap();
    assert!(due(&test.folder, hour));
    assert!(!due(&test.folder, 3 * hour));
}

#[test]
fn periods_are_hours_or_days() {
    assert_eq!(parse_period("12h"), Some(Duration::from_secs(12 * 3600)));
    assert_eq!(parse_period("3d"), Some(Duration::from_secs(72 * 3600)));
    for wrong in ["", "3", "d", "0d", "-1d", "1.5d", "3 d", "99999d", "3m"] {
        assert_eq!(parse_period(wrong), None, "{wrong}");
    }
}
