//! Preparing a new version of a city's data (`data.rs` has the folder's layout): its timetables each
//! time, its streets and places (`build`) when those served are a month old.
//!
//! ```text
//! <folder>/
//!   next/           the version being prepared, removed if it fails
//!   versions/       the version served and the one before
//!   update.lock     one update at a time
//!   last-success    its date is the last update's that went well (`--every`)
//! ```
//!
//! Whatever is new is compared with what is served before taking its place (`refusals`, `lost`).
//! The first timetable, the network's, is needed: refused, nothing changes. Another one, or the
//! streets and places, refused or failing: what is served is kept and the update goes on, with a
//! warning. Last, the engine is really loaded on the new version; only then does `current` change.

use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::result::ZipError;
use zip::ZipArchive;

use crate::city::{Area, City, Station};
use crate::data::{OSM, PLACES};
use crate::date::Date;
use crate::engine::{mode, PlaceType};
use crate::gtfs::Feed;
use crate::places;
use crate::{Error, Result};

/// A timetable must go at least this many days ahead.
const MIN_DAYS: i32 = 14;
/// The days compared with the timetable served: this many from tomorrow.
const DAYS_COMPARED: i32 = 10;
/// A new timetable has at least this share of the trips there were on the same date, in percent.
const MIN_TRIPS_PERCENT: usize = 20;

/// The streets and places are made again when they are older than this many days.
const MAX_AGE_DAYS: i32 = 30;
/// New ones have at least this share of the places of each type, and of the streets, there were, in
/// percent: OpenStreetMap changes little in a month, and has no public holidays.
const MIN_PLACES_PERCENT: usize = 80;

/// The files of a feed the engine reads (`gtfs.rs`), and whether it needs them.
const FEED_FILES: [(&str, bool); 8] = [
    ("stops.txt", true),
    ("routes.txt", true),
    ("trips.txt", true),
    ("stop_times.txt", true),
    ("calendar.txt", false),
    ("calendar_dates.txt", false),
    ("shapes.txt", false),
    ("transfers.txt", false),
];
/// What a feed may weigh once unzipped, in bytes (the Paris region's is about 1 GB).
const MAX_FEED_BYTES: u64 = 8 * 1024 * 1024 * 1024;

const MANIFEST: &str = "manifest.json";

/// What an update did.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    /// The version now served, `None` when nothing had changed.
    pub version: Option<String>,
    /// What went wrong without preventing it.
    pub warnings: Vec<String>,
}

/// What a version is made of, to know whether a download brings anything new.
#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    /// The SHA-256 of each feed's zip, by the feed's id.
    feeds: BTreeMap<String, String>,
    /// Unknown for a version prepared by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    ground: Option<Ground>,
}

/// What the streets and places of a version were made from, and when.
#[derive(Clone, Serialize, Deserialize)]
struct Ground {
    /// `YYYYMMDD`.
    made: String,
    /// The city's fields they depend on: another value, and they are made again.
    osm: String,
    area: Area,
    stations: Vec<Station>,
    /// How many streets and paths there are.
    streets: usize,
}

impl Ground {
    fn is_of(&self, city: &City) -> bool {
        self.osm == city.osm && self.area == city.area && self.stations == city.stations
    }
}

/// An update to run. The download, the making of the streets and places and the engine's loading are
/// given, so that the tests need neither the Internet nor a whole city.
pub struct Update<'a> {
    pub city: &'a City,
    /// The city's data folder.
    pub folder: &'a Path,
    /// Takes what the comparison refuses: a real change of the network or of the places.
    pub force: bool,
    /// Makes the streets and places again, whatever their age.
    pub places: bool,
    pub today: Date,
    /// Writes what an address gives into a file.
    pub download: &'a dyn Fn(&str, &Path) -> Result<()>,
    /// Makes the streets and places of a version (its folder, second, has the timetables already)
    /// from the region's OpenStreetMap extract, first; gives the number of streets.
    pub build: &'a dyn Fn(&Path, &Path) -> Result<usize>,
    /// Loads the engine on a version, to check it.
    pub load: &'a dyn Fn(&Path) -> Result<()>,
}

impl Update<'_> {
    pub fn run(&self) -> Result<Outcome> {
        let versions = self.folder.join("versions");
        fs::create_dir_all(&versions).map_err(|e| failed(&versions, e))?;
        // Freed when `_lock` goes out of scope, or by the system if the process dies
        let _lock = self.lock()?;
        let next = self.folder.join("next");
        remove_dir(&next)?; // left by an update cut short
        let outcome = self.prepare(&next);
        if outcome.is_err() {
            let _ = fs::remove_dir_all(&next);
            return outcome;
        }
        remove_dir(&next)?;
        let success = last_success(self.folder);
        fs::write(&success, "").map_err(|e| failed(&success, e))?;
        outcome
    }

    fn lock(&self) -> Result<File> {
        let path = self.folder.join("update.lock");
        let file = File::create(&path).map_err(|e| failed(&path, e))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(Error::new("another update is running")),
            Err(TryLockError::Error(e)) => Err(failed(&path, e)),
        }
    }

    fn prepare(&self, next: &Path) -> Result<Outcome> {
        // The version's own folder, not the link
        let served = fs::canonicalize(self.folder.join("current")).ok();
        let served = served.as_deref();
        fs::create_dir_all(next.join("gtfs")).map_err(|e| failed(next, e))?;
        let before = served.map(manifest).unwrap_or_default();
        let mut after = Manifest::default();
        let mut warnings = Vec::new();
        for n in 0..self.city.gtfs.len() {
            let id = &self.city.gtfs[n].id;
            match self.feed(n, next, served, &before) {
                Ok(sum) => {
                    after.feeds.insert(id.clone(), sum);
                }
                Err(e) if n == 0 => return Err(Error(format!("{id}: {e}"))),
                Err(e) => {
                    let to = next.join("gtfs").join(id);
                    remove_dir(&to)?;
                    let old = served.map(|v| v.join("gtfs").join(id));
                    let kept = match old.filter(|old| old.is_dir()) {
                        Some(old) => {
                            link_dir(&old, &to)?;
                            let sum = before.feeds.get(id).cloned().unwrap_or_default();
                            after.feeds.insert(id.clone(), sum);
                            "the one served is kept"
                        }
                        None => "none before, served without it",
                    };
                    let warning = format!("{id}: {e}; {kept}");
                    println!("WARNING {warning}");
                    warnings.push(warning);
                }
            }
        }
        let renewed = self.ground(next, served, &before, &mut after, &mut warnings)?;
        if served.is_some() && !renewed && before.feeds == after.feeds {
            println!("nothing new");
            return Ok(Outcome {
                version: None,
                warnings,
            });
        }

        let path = next.join(MANIFEST);
        let text = serde_json::to_string_pretty(&after).map_err(|e| Error(e.to_string()))?;
        fs::write(&path, text).map_err(|e| failed(&path, e))?;

        println!("loading the engine on it");
        (self.load)(next)?;

        let name = self.switch(next, served)?;
        Ok(Outcome {
            version: Some(name),
            warnings,
        })
    }

    /// Puts the streets and places in `next`: new ones if they are due, else those served. Gives
    /// whether they are new.
    fn ground(
        &self,
        next: &Path,
        served: Option<&Path>,
        before: &Manifest,
        after: &mut Manifest,
        warnings: &mut Vec<String>,
    ) -> Result<bool> {
        let has = |version: &&Path| [OSM, PLACES].iter().all(|n| version.join(n).is_file());
        let served = served.filter(has);
        let old = before.ground.as_ref().filter(|_| served.is_some());
        let reason = match old {
            _ if self.places => Some("asked for"),
            None => Some("none made by an update yet"),
            Some(old) if !old.is_of(self.city) => Some("the city's file has changed"),
            Some(old) => {
                let made = Date::parse(&old.made);
                let fresh = made.is_some_and(|made| self.today < made.plus(MAX_AGE_DAYS));
                (!fresh).then_some("those served are a month old")
            }
        };
        if let Some(reason) = reason {
            println!("streets and places: {reason}");
            match (self.new_ground(next, served, old), served) {
                (Ok(ground), _) => {
                    after.ground = Some(ground);
                    return Ok(true);
                }
                (Err(e), None) => return Err(Error(format!("streets and places: {e}"))),
                (Err(e), Some(_)) => {
                    let warning = format!("streets and places: {e}; those served are kept");
                    println!("WARNING {warning}");
                    warnings.push(warning);
                }
            }
        }
        // Their date stays too: if they were due, the next update tries again
        after.ground = before.ground.clone();
        if let Some(served) = served {
            for name in [OSM, PLACES] {
                let to = next.join(name);
                remove_file(&to)?; // begun, then refused
                link(&served.join(name), &to)?;
            }
        }
        Ok(false)
    }

    fn new_ground(
        &self,
        next: &Path,
        served: Option<&Path>,
        old: Option<&Ground>,
    ) -> Result<Ground> {
        let region = next.join("region.osm.pbf");
        println!("streets and places: downloading the region");
        let streets =
            (self.download)(&self.city.osm, &region).and_then(|()| (self.build)(&region, next));
        remove_file(&region)?;
        let streets = streets?;
        // Only what was made for the same area can be compared
        let comparable = served.zip(old).filter(|(_, old)| old.is_of(self.city));
        if let Some((served, old)) = comparable {
            let lost = lost(
                &served.join(PLACES),
                &next.join(PLACES),
                old.streets,
                streets,
            )?;
            if !lost.is_empty() {
                let lost = lost.join("; ");
                if !self.force {
                    return Err(Error(format!("refused: {lost}")));
                }
                println!("streets and places: taken all the same (--force): {lost}");
            }
        }
        Ok(Ground {
            made: self.today.to_string(),
            osm: self.city.osm.clone(),
            area: self.city.area,
            stations: self.city.stations.clone(),
            streets,
        })
    }

    /// Downloads the city's feed `n` into `next` and checks it; gives its zip's SHA-256.
    fn feed(
        &self,
        n: usize,
        next: &Path,
        served: Option<&Path>,
        before: &Manifest,
    ) -> Result<String> {
        let feed = &self.city.gtfs[n];
        println!("{}: downloading", feed.id);
        let zip = next.join(format!("{}.zip", feed.id));
        (self.download)(&feed.url, &zip)?;
        let sum = sha256(&zip)?;
        let new = next.join("gtfs").join(&feed.id);
        let old = served.map(|version| version.join("gtfs").join(&feed.id));
        let old = old.as_deref().filter(|old| old.is_dir());
        match old {
            Some(old) if before.feeds.get(&feed.id) == Some(&sum) => {
                println!("{}: unchanged", feed.id);
                link_dir(old, &new)?;
            }
            _ => unzip(&zip, &new)?,
        }
        fs::remove_file(&zip).map_err(|e| failed(&zip, e))?;

        // Another feed than the network's is cut to the network's area: loaded with it, and the
        // old one with the same, for the same area
        let network = next.join("gtfs").join(&self.city.gtfs[0].id);
        let load = |dir: &Path| match n {
            0 => Feed::load(dir),
            _ => Feed::load_all(&[&network, dir]),
        };
        let source = n.min(1);
        let new = load(&new)?;
        let old = old.and_then(|old| {
            load(old)
                .map_err(|e| println!("{}: not compared, the one served: {e}", feed.id))
                .ok()
        });
        let Some((first, last)) = new.sources[source].1 else {
            return Err(Error::new("no trip"));
        };
        let tomorrow = trips_by_mode(&new, source, self.today.next());
        println!(
            "{}: from {first} to {last}, trips tomorrow: {tomorrow:?}",
            feed.id
        );
        let refusals = refusals(&new, old.as_ref(), source, self.today);
        if refusals.is_empty() {
            return Ok(sum);
        }
        let refusals = refusals.join("; ");
        if self.force {
            println!("{}: taken all the same (--force): {refusals}", feed.id);
            return Ok(sum);
        }
        Err(Error(format!("timetable refused: {refusals}")))
    }

    /// Makes `next` the version served, and removes those before the one it replaces.
    fn switch(&self, next: &Path, served: Option<&Path>) -> Result<String> {
        let name = stamp(SystemTime::now());
        let versions = self.folder.join("versions");
        let version = versions.join(&name);
        fs::rename(next, &version).map_err(|e| failed(&version, e))?;
        // A link cannot be changed: a new one is renamed over it, in one go. Relative, so that the
        // folder may be mounted elsewhere
        let link = self.folder.join("current.new");
        let _ = fs::remove_file(&link);
        symlink(Path::new("versions").join(&name), &link)
            .and_then(|()| fs::rename(&link, self.folder.join("current")))
            .map_err(|e| failed(&link, e))?;

        // Only the folders this command names: one made by hand is left alone
        let entries = fs::read_dir(&versions).map_err(|e| failed(&versions, e))?;
        for path in entries.flatten().map(|entry| entry.path()) {
            let kept = path == version || served.is_some_and(|v| v.file_name() == path.file_name());
            if !kept && is_stamp(&crate::data::name(&path)) {
                remove_dir(&path)?;
            }
        }
        Ok(name)
    }
}

/// Why a new timetable should not replace the one served: too few days ahead, or, on one of the
/// next days, a mode gone or far fewer trips than the one served has on the same date (so that a
/// public holiday is not an alarm). A date the old one does not cover asks for nothing. Each
/// reason is given for its first date.
fn refusals(new: &Feed, old: Option<&Feed>, source: usize, today: Date) -> Vec<String> {
    let mut reasons = Vec::new();
    let needed = today.plus(MIN_DAYS);
    if let Some((_, last)) = new.sources[source].1 {
        if last < needed {
            reasons.push(format!("it ends on {last}, {needed} needed at least"));
        }
    }
    let Some(old) = old else { return reasons };
    let mut gone = Vec::new();
    let mut fewer = false;
    for n in 1..=DAYS_COMPARED {
        let day = today.plus(n);
        let (old, new) = (
            trips_by_mode(old, source, day),
            trips_by_mode(new, source, day),
        );
        for (&mode, count) in &old {
            if !new.contains_key(mode) && !gone.contains(&mode) {
                gone.push(mode);
                reasons.push(format!("no {mode} on {day}, {count} trips before"));
            }
        }
        let (old, new): (usize, usize) = (old.values().sum(), new.values().sum());
        if new * 100 < old * MIN_TRIPS_PERCENT && !fewer {
            fewer = true;
            reasons.push(format!("{new} trips on {day}, {old} before"));
        }
    }
    reasons
}

/// Of which type there are far fewer places than in the file served, or fewer streets.
fn lost(old: &Path, new: &Path, old_streets: usize, new_streets: usize) -> Result<Vec<String>> {
    let (old, new) = (places::load_targets(old)?, places::load_targets(new)?);
    let count = |targets: &[places::Target], kind| {
        let kinds = targets.iter().map(|t| PlaceType::of_category(&t.category));
        kinds.filter(|k| *k == Some(kind)).count()
    };
    let types = PlaceType::ALL.map(|kind| (kind.name(), count(&old, kind), count(&new, kind)));
    Ok(types
        .into_iter()
        .chain([("street", old_streets, new_streets)])
        .filter(|(_, old, new)| new * 100 < old * MIN_PLACES_PERCENT)
        .map(|(kind, old, new)| format!("{new} of type {kind}, {old} before"))
        .collect())
}

/// How many trips of one of the feeds run on a service day, by mode.
fn trips_by_mode(feed: &Feed, source: usize, day: Date) -> BTreeMap<&'static str, usize> {
    let mut trips = BTreeMap::new();
    for trip in &feed.trips {
        if trip.source == source && feed.runs(trip, day) {
            let kind = feed
                .routes
                .get(&trip.route_id)
                .map_or("BUS", |r| mode(r.kind));
            *trips.entry(kind).or_insert(0) += 1;
        }
    }
    trips
}

/// Extracts the files the engine reads into a new folder. Reading to the end checks each one's CRC.
fn unzip(zip: &Path, to: &Path) -> Result<()> {
    let broken = |e: ZipError| Error(format!("not a sound zip: {e}"));
    let file = File::open(zip).map_err(|e| failed(zip, e))?;
    let mut archive = ZipArchive::new(file).map_err(broken)?;
    fs::create_dir_all(to).map_err(|e| failed(to, e))?;
    let mut left = MAX_FEED_BYTES;
    for (name, needed) in FEED_FILES {
        let entry = match archive.by_name(name) {
            Ok(entry) => entry,
            Err(ZipError::FileNotFound) if !needed => continue,
            Err(ZipError::FileNotFound) => return Err(Error(format!("no {name} in the zip"))),
            Err(e) => return Err(broken(e)),
        };
        let path = to.join(name);
        let mut out = File::create(&path).map_err(|e| failed(&path, e))?;
        // The size written in the zip may lie: what comes out is counted
        let size = io::copy(&mut entry.take(left + 1), &mut out)
            .map_err(|e| Error(format!("{name} in the zip: {e}")))?;
        left = left
            .checked_sub(size)
            .ok_or_else(|| Error::new("too big once unzipped"))?;
        // On the disk before `current` points to it, should the power go
        out.sync_all().map_err(|e| failed(&path, e))?;
    }
    Ok(())
}

fn sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|e| failed(path, e))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer).map_err(|e| failed(path, e))?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// What a version says it is made of; nothing known for one prepared by hand.
fn manifest(version: &Path) -> Manifest {
    fs::read_to_string(version.join(MANIFEST))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The same file under another name, taking no room on the disk (files are never changed in
/// place); a copy where the system refuses that (another disk, another owner).
fn link(from: &Path, to: &Path) -> Result<()> {
    fs::hard_link(from, to)
        .or_else(|_| fs::copy(from, to).map(drop))
        .map_err(|e| failed(from, e))
}

fn link_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(|e| failed(to, e))?;
    for entry in fs::read_dir(from).map_err(|e| failed(from, e))? {
        let entry = entry.map_err(|e| failed(from, e))?;
        link(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(failed(path, e)),
        _ => Ok(()),
    }
}

fn remove_dir(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(failed(path, e)),
        _ => Ok(()),
    }
}

fn failed(path: &Path, e: io::Error) -> Error {
    Error(format!("{}: {e}", path.display()))
}

/// A version's name: when it was made, in UTC, `20261215-050012`.
fn stamp(now: SystemTime) -> String {
    let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let time = seconds % 86_400;
    format!(
        "{}-{:02}{:02}{:02}",
        Date::of_timestamp(seconds as i64),
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

fn is_stamp(name: &str) -> bool {
    name.len() == 15
        && name.bytes().enumerate().all(|(i, b)| match i {
            8 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// The file whose date is the last successful update's.
fn last_success(folder: &Path) -> PathBuf {
    folder.join("last-success")
}

/// Whether the last successful update is at least `every` old, or there is none. Looked at rather
/// than slept through: a machine off at night catches up when it starts.
pub fn due(folder: &Path, every: Duration) -> bool {
    let modified = fs::metadata(last_success(folder)).and_then(|m| m.modified());
    match modified.map(|at| SystemTime::now().duration_since(at)) {
        Ok(Ok(age)) => age >= every,
        // Never done, or done in the future: a clock put right since
        _ => true,
    }
}

/// Reads `12h` or `3d`.
pub fn parse_period(text: &str) -> Option<Duration> {
    let (number, hours) = match (text.strip_suffix('h'), text.strip_suffix('d')) {
        (Some(number), _) => (number, 1),
        (_, Some(number)) => (number, 24),
        _ => return None,
    };
    // At most a year or so: no overflow
    let number: u64 = number.parse().ok().filter(|n| (1..=9999).contains(n))?;
    Some(Duration::from_secs(number * hours * 3600))
}
