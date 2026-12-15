//! Loading GTFS feeds (unzipped directories): stops, trips, their stop times, their shapes and
//! the days each trip runs; then the connections of a time window, the input of a timetable scan.
//!
//! Several feeds make one timetable (Tisséo's, then the SNCF's for the regional trains): the first
//! one is the network served, the others are cut to the box of its stops, their ids prefixed with
//! their directory's name (`sncf:`) so that they cannot collide with the first one's.
//!
//! A connection is a vehicle going from one stop to the next one of its trip: the timetable as
//! a list of such hops, sorted by departure, is what Connection Scan (CSA) reads, and RAPTOR's
//! routes are built from the same trips.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::ops::Range;
use std::path::Path;

use crate::date::Date;
use crate::{Error, Result};

/// Seconds since midnight. In a feed, counted from the trip's service day and possibly past
/// 24:00:00 (a trip leaving at 23:50 arrives at 24:10:00); in a window, counted from the
/// midnight of the day asked, so a trip of the day before may give negative times.
///
/// GTFS counts from "noon minus 12 h", which differs from midnight by an hour only on the two
/// days the clocks change, before the change: ignored.
pub type Time = i32;

const DAY: Time = 24 * 3600;

/// A `route_type` of trains: 2, or an extended railway type (100 to 199).
pub fn is_train(kind: u32) -> bool {
    matches!(kind, 2 | 100..=199)
}

/// A place where vehicles stop (`location_type` 0 or empty; stations, entrances… are left out).
#[derive(Debug)]
pub struct Stop {
    pub id: String,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    /// `parent_station`, possibly empty.
    pub station: String,
}

/// A line (`routes.txt`).
#[derive(Debug)]
pub struct Route {
    /// `route_short_name`, such as `A` or `L4`.
    pub name: String,
    /// `route_type`: 0 tram, 1 metro, 3 bus, 6 aerial lift… (or an extended type, such as 700).
    pub kind: u32,
    /// `route_color`, six hexadecimal digits, when the feed gives a valid one.
    pub color: Option<String>,
}

#[derive(Debug)]
pub struct Trip {
    pub id: String,
    pub route_id: String,
    /// The feed it comes from: an index into `Feed::sources`.
    pub source: usize,
    /// `trip_headsign`, possibly empty.
    pub headsign: String,
    /// Index into `Feed::services`.
    service: usize,
    /// Index into `Feed::shapes`, if the trip has a known shape.
    shape: Option<u32>,
    /// Its stop times, in order, as a range of `Feed::stop_times`.
    stop_times: Range<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct StopTime {
    /// Index into `Feed::stops`.
    pub stop: u32,
    pub arrival: Time,
    pub departure: Time,
    /// Passengers may board here (`pickup_type` other than 1).
    pub pickup: bool,
    /// Passengers may get off here (`drop_off_type` other than 1).
    pub drop_off: bool,
    /// How far along the trip's shape (`shape_dist_traveled`), NaN when not given.
    pub distance: f32,
}

/// The line a vehicle follows (`shapes.txt`): its points in order and, when the feed gives
/// them all, the distance travelled at each (empty otherwise).
#[derive(Debug, Default)]
pub struct Shape {
    pub points: Vec<(f64, f64)>,
    distances: Vec<f32>,
}

/// One run of a trip: the trip on one service day (a trip of the day before, running after
/// midnight, is a different run from the same trip of the day asked).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub trip: u32,
    pub service_day: Date,
}

/// A vehicle going from a stop to the next one of its trip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connection {
    pub from: u32,
    pub to: u32,
    pub departure: Time,
    pub arrival: Time,
    /// Index into the runs returned with the connections.
    pub run: u32,
    /// Passengers may board at `from`.
    pub boarding: bool,
    /// Passengers may get off at `to`.
    pub alighting: bool,
}

/// A row of `transfers.txt`: how one may change from a stop to another (or at the same stop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    pub from: u32,
    pub to: u32,
    pub kind: TransferKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    /// `transfer_type` 0 or 1: possible, no time given (recommended, or timed by the operator).
    Possible,
    /// `transfer_type` 2: possible in at least this many seconds (`min_transfer_time`).
    AtLeast(Time),
    /// `transfer_type` 3: not possible.
    Forbidden,
}

#[derive(Debug)]
pub struct Feed {
    pub stops: Vec<Stop>,
    pub trips: Vec<Trip>,
    /// The routes by `route_id`.
    pub routes: HashMap<String, Route>,
    /// The rows of the feeds' `transfers.txt` between stops of `stops` (rows about stations, or
    /// of types other than 0 to 3, are left out).
    pub transfers: Vec<Transfer>,
    pub stop_times: Vec<StopTime>,
    pub shapes: Vec<Shape>,
    /// For each service, the days it runs (none for a service no trip kept uses).
    services: Vec<HashSet<Date>>,
    /// Each feed in the order loaded: its directory's name and the first and last days its trips
    /// run, `None` without any.
    pub sources: Vec<(String, Option<(Date, Date)>)>,
}

/// The box of a feed's stops: south, west, north, east.
type Bounds = (f64, f64, f64, f64);

impl Feed {
    /// Loads one unzipped feed (`load_all` with it alone).
    pub fn load(dir: &Path) -> Result<Feed> {
        Feed::load_all(&[dir])
    }

    /// Reads `stops.txt`, `trips.txt`, `stop_times.txt`, the calendars (`calendar.txt`,
    /// `calendar_dates.txt`, either may be missing), `shapes.txt` and `transfers.txt` (may be
    /// missing) of unzipped feeds. The stops of the later feeds outside the box of the first
    /// one's are left out, and so are trips left with fewer than two stops; a later feed whose
    /// directory is missing is left out (without days in `sources`).
    pub fn load_all(dirs: &[&Path]) -> Result<Feed> {
        let mut services = Services::default();
        let mut stops = Vec::new();
        let mut stop_index = HashMap::new();
        let mut routes = HashMap::new();
        let mut shapes = Vec::new();
        let mut shape_index = HashMap::new();
        let mut trips = Vec::new();
        let mut trip_index = HashMap::new();
        let mut rows: Vec<(u32, u32, StopTime)> = Vec::new();
        let mut transfers = Vec::new();
        // For each feed, its name and the first of its services (theirs are numbered in order)
        let mut feeds = Vec::new();
        let mut bounds: Option<Bounds> = None;

        for (n, dir) in dirs.iter().enumerate() {
            let name = dir
                .file_name()
                .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
            // The first feed keeps its ids (the places file names its stops)
            let prefix = if n == 0 {
                String::new()
            } else {
                format!("{name}:")
            };
            let id = |row: &Row, column: &str| -> Result<String> {
                Ok(format!("{prefix}{}", row.get(column)?))
            };
            feeds.push((name, services.days.len()));
            // A later feed missing serves without it (its trains), told on the error output
            if n > 0 && !dir.is_dir() {
                eprintln!("{}: no such feed, left out", dir.display());
                continue;
            }
            services.load(dir, &prefix)?;

            // Stops outside the box are left out, their stop times then ignored
            let mut outside = HashSet::new();
            let first_stop = stops.len();
            read_table(dir, "stops.txt", true, |row| {
                if !matches!(row.optional("location_type"), "" | "0") {
                    return Ok(());
                }
                let id = id(row, "stop_id")?;
                let (lat, lon) = (row.number("stop_lat")?, row.number("stop_lon")?);
                if let Some((south, west, north, east)) = bounds {
                    if !(south <= lat && lat <= north && west <= lon && lon <= east) {
                        outside.insert(id);
                        return Ok(());
                    }
                }
                let parent = row.optional("parent_station");
                stop_index.insert(id.clone(), stops.len() as u32);
                stops.push(Stop {
                    id,
                    name: row.get("stop_name")?.to_string(),
                    lat,
                    lon,
                    station: if parent.is_empty() {
                        String::new()
                    } else {
                        format!("{prefix}{parent}")
                    },
                });
                Ok(())
            })?;
            if n == 0 {
                bounds = stops[first_stop..].iter().fold(None, |b, s| {
                    let (south, west, north, east) = b.unwrap_or((s.lat, s.lon, s.lat, s.lon));
                    Some((
                        south.min(s.lat),
                        west.min(s.lon),
                        north.max(s.lat),
                        east.max(s.lon),
                    ))
                });
            }

            read_table(dir, "routes.txt", true, |row| {
                let color = row.optional("route_color");
                let valid = color.len() == 6 && color.bytes().all(|b| b.is_ascii_hexdigit());
                routes.insert(
                    id(row, "route_id")?,
                    Route {
                        name: row.optional("route_short_name").to_string(),
                        kind: row.number("route_type")?,
                        color: valid.then(|| color.to_ascii_uppercase()),
                    },
                );
                Ok(())
            })?;

            // The rows of a shape need not be together nor in order either: gather, then sort.
            let mut shape_rows: HashMap<String, Vec<(u32, f64, f64, f32)>> = HashMap::new();
            read_table(dir, "shapes.txt", false, |row| {
                let distance = row
                    .optional("shape_dist_traveled")
                    .parse()
                    .unwrap_or(f32::NAN);
                shape_rows.entry(id(row, "shape_id")?).or_default().push((
                    row.number("shape_pt_sequence")?,
                    row.number("shape_pt_lat")?,
                    row.number("shape_pt_lon")?,
                    distance,
                ));
                Ok(())
            })?;
            for (id, mut rows) in shape_rows {
                rows.sort_unstable_by_key(|r| r.0);
                let mut distances: Vec<f32> = rows.iter().map(|r| r.3).collect();
                if distances.iter().any(|d| d.is_nan()) {
                    distances.clear();
                }
                shape_index.insert(id, shapes.len() as u32);
                shapes.push(Shape {
                    points: rows.iter().map(|r| (r.1, r.2)).collect(),
                    distances,
                });
            }

            read_table(dir, "trips.txt", true, |row| {
                let id = id(row, "trip_id")?;
                trip_index.insert(id.clone(), trips.len() as u32);
                let shape = row.optional("shape_id");
                trips.push(Trip {
                    id,
                    route_id: format!("{prefix}{}", row.get("route_id")?),
                    source: n,
                    headsign: row.optional("trip_headsign").to_string(),
                    // A service without any day (absent from the calendars) never runs.
                    service: services.index(&format!("{prefix}{}", row.get("service_id")?)),
                    stop_times: 0..0,
                    shape: shape_index.get(&format!("{prefix}{shape}")).copied(),
                });
                Ok(())
            })?;

            // The rows of a trip need not be together nor in order: gather, then sort.
            read_table(dir, "stop_times.txt", true, |row| {
                let trip = *trip_index
                    .get(&id(row, "trip_id")?)
                    .ok_or_else(|| row.error("unknown trip_id"))?;
                let stop_id = id(row, "stop_id")?;
                let Some(&stop) = stop_index.get(&stop_id) else {
                    if outside.contains(&stop_id) {
                        return Ok(());
                    }
                    return Err(row.error("unknown stop_id, or not a stop point"));
                };
                let sequence = row.number("stop_sequence")?;
                rows.push((
                    trip,
                    sequence,
                    StopTime {
                        stop,
                        arrival: row.time("arrival_time")?,
                        departure: row.time("departure_time")?,
                        pickup: row.optional("pickup_type") != "1",
                        drop_off: row.optional("drop_off_type") != "1",
                        distance: row
                            .optional("shape_dist_traveled")
                            .parse()
                            .unwrap_or(f32::NAN),
                    },
                ));
                Ok(())
            })?;

            read_table(dir, "transfers.txt", false, |row| {
                let (Some(&from), Some(&to)) = (
                    stop_index.get(&id(row, "from_stop_id")?),
                    stop_index.get(&id(row, "to_stop_id")?),
                ) else {
                    return Ok(());
                };
                let kind = match row.optional("transfer_type") {
                    "" | "0" | "1" => TransferKind::Possible,
                    "2" => TransferKind::AtLeast(row.number("min_transfer_time")?),
                    "3" => TransferKind::Forbidden,
                    _ => return Ok(()),
                };
                transfers.push(Transfer { from, to, kind });
                Ok(())
            })?;
        }

        // Each trip's stop times together, in order; a trip of fewer than two stops (all the
        // others outside the box) has no connection, and is left out.
        rows.sort_unstable_by_key(|&(trip, sequence, _)| (trip, sequence));
        let mut stop_times = Vec::with_capacity(rows.len());
        for group in rows.chunk_by(|a, b| a.0 == b.0) {
            if group.len() >= 2 {
                let start = stop_times.len();
                stop_times.extend(group.iter().map(|r| r.2));
                trips[group[0].0 as usize].stop_times = start..stop_times.len();
            }
        }
        drop(rows);
        trips.retain(|t| !t.stop_times.is_empty());

        // The services of the trips kept only: a national feed has many more
        let mut used = vec![false; services.days.len()];
        for trip in &trips {
            used[trip.service] = true;
        }
        for (days, used) in services.days.iter_mut().zip(used) {
            if !used {
                *days = HashSet::new();
            }
        }
        let sources = feeds
            .iter()
            .enumerate()
            .map(|(n, (name, start))| {
                let end = feeds.get(n + 1).map_or(services.days.len(), |f| f.1);
                (
                    name.clone(),
                    span(services.days[*start..end].iter().flatten()),
                )
            })
            .collect();

        Ok(Feed {
            routes,
            transfers,
            stops,
            trips,
            stop_times,
            shapes,
            services: services.days,
            sources,
        })
    }

    /// The first and last days the first feed's trips run (the network served; the others may
    /// end sooner, without their trips then), `None` without any.
    pub fn service_days(&self) -> Option<(Date, Date)> {
        self.sources.first()?.1
    }

    /// For each stop, whether trains stop there (`is_train`).
    pub fn train_stops(&self) -> Vec<bool> {
        let mut trains = vec![false; self.stops.len()];
        for trip in &self.trips {
            if self
                .routes
                .get(&trip.route_id)
                .is_some_and(|r| is_train(r.kind))
            {
                for stop_time in self.stop_times_of(trip) {
                    trains[stop_time.stop as usize] = true;
                }
            }
        }
        trains
    }

    /// Whether a trip runs on a service day.
    pub fn runs(&self, trip: &Trip, day: Date) -> bool {
        self.services[trip.service].contains(&day)
    }

    /// The line a trip follows from its stop time `first` to `last` (indices in its stop times):
    /// the first stop, the points of its shape between the two, the last stop. `None` when the
    /// trip has no shape or the feed does not give the distances along it.
    pub fn shape_between(&self, trip: &Trip, first: usize, last: usize) -> Option<Vec<(f64, f64)>> {
        let shape = &self.shapes[trip.shape? as usize];
        let times = self.stop_times_of(trip);
        let (from, to) = (times[first].distance, times[last].distance);
        if shape.distances.is_empty() || from.is_nan() || to.is_nan() || from > to {
            return None;
        }
        let position = |i: usize| {
            let stop = &self.stops[times[i].stop as usize];
            (stop.lat, stop.lon)
        };
        let mut path = vec![position(first)];
        path.extend(
            shape
                .points
                .iter()
                .zip(&shape.distances)
                .filter(|&(_, &d)| from < d && d < to)
                .map(|(&p, _)| p),
        );
        path.push(position(last));
        Some(path)
    }

    /// The stop times of a trip, in order.
    pub fn stop_times_of(&self, trip: &Trip) -> &[StopTime] {
        &self.stop_times[trip.stop_times.clone()]
    }

    /// The connections leaving at `from` or later and arriving by `to`, times counted from the
    /// midnight of `date` (`from` may be negative, `to` past 24 h), sorted by departure then
    /// arrival; with the runs they belong to. Trips of `date` and of the day before are looked
    /// at, so a window may start the evening before; it must end by the next day's midnight.
    pub fn connections(&self, date: Date, from: Time, to: Time) -> (Vec<Connection>, Vec<Run>) {
        assert!(to <= 2 * DAY, "a window ends by the next day's midnight");
        let mut connections = Vec::new();
        let mut runs = Vec::new();
        for (service_day, offset) in [(date.previous(), -DAY), (date, 0)] {
            for (trip_index, trip) in self.trips.iter().enumerate() {
                if !self.runs(trip, service_day) {
                    continue;
                }
                let run = runs.len() as u32;
                let before = connections.len();
                for pair in self.stop_times_of(trip).windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let departure = a.departure + offset;
                    let arrival = b.arrival + offset;
                    if departure >= from && arrival <= to {
                        connections.push(Connection {
                            from: a.stop,
                            to: b.stop,
                            departure,
                            arrival,
                            run,
                            boarding: a.pickup,
                            alighting: b.drop_off,
                        });
                    }
                }
                if connections.len() > before {
                    runs.push(Run {
                        trip: trip_index as u32,
                        service_day,
                    });
                }
            }
        }
        // Stable: two hops of one trip within the same minute have the same key (76,490 such hops
        // in Tisséo's feed), and must stay in the trip's order for a scan to follow the trip.
        connections.sort_by_key(|c| (c.departure, c.arrival));
        (connections, runs)
    }
}

/// The stations of an unzipped feed (`location_type` 1), in the file's order: what groups the
/// stops, which `Feed` alone does not need.
pub fn stations(dir: &Path) -> Result<Vec<Stop>> {
    let mut stations = Vec::new();
    read_table(dir, "stops.txt", true, |row| {
        if row.optional("location_type") == "1" {
            stations.push(Stop {
                id: row.get("stop_id")?.to_string(),
                name: row.get("stop_name")?.to_string(),
                lat: row.number("stop_lat")?,
                lon: row.number("stop_lon")?,
                station: String::new(),
            });
        }
        Ok(())
    })?;
    Ok(stations)
}

/// The first and last of some days.
fn span<'a>(days: impl Iterator<Item = &'a Date> + Clone) -> Option<(Date, Date)> {
    Some((*days.clone().min()?, *days.max()?))
}

/// The days of each service, from `calendar.txt` (weekdays over a date range), then the
/// exceptions of `calendar_dates.txt` (1 adds a day, 2 removes one).
#[derive(Default)]
struct Services {
    index: HashMap<String, usize>,
    days: Vec<HashSet<Date>>,
}

impl Services {
    /// Reads a feed's calendars, its service ids prefixed with `prefix`.
    fn load(&mut self, dir: &Path, prefix: &str) -> Result<()> {
        let services = self; // borrowed by both closures below
        const WEEKDAYS: [&str; 7] = [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ];
        read_table(dir, "calendar.txt", false, |row| {
            let service = services.index(&format!("{prefix}{}", row.get("service_id")?));
            let mut runs_on = [false; 7];
            for (weekday, name) in WEEKDAYS.iter().enumerate() {
                runs_on[weekday] = row.get(name)? == "1";
            }
            let mut day = row.date("start_date")?;
            let end = row.date("end_date")?;
            while day <= end {
                if runs_on[day.weekday()] {
                    services.days[service].insert(day);
                }
                day = day.next();
            }
            Ok(())
        })?;
        read_table(dir, "calendar_dates.txt", false, |row| {
            let service = services.index(&format!("{prefix}{}", row.get("service_id")?));
            let day = row.date("date")?;
            match row.get("exception_type")? {
                "1" => services.days[service].insert(day),
                "2" => services.days[service].remove(&day),
                _ => return Err(row.error("exception_type is neither 1 nor 2")),
            };
            Ok(())
        })?;
        Ok(())
    }

    /// The index of a service, created empty when first seen.
    fn index(&mut self, id: &str) -> usize {
        if let Some(&i) = self.index.get(id) {
            return i;
        }
        self.days.push(HashSet::new());
        self.index.insert(id.to_string(), self.days.len() - 1);
        self.days.len() - 1
    }
}

/// One row of a table, its fields found by column name.
struct Row<'a> {
    file: &'a str,
    line: u64,
    columns: &'a HashMap<String, usize>,
    record: &'a csv::StringRecord,
}

impl Row<'_> {
    fn error(&self, message: &str) -> Error {
        Error(format!("{} line {}: {}", self.file, self.line, message))
    }

    /// A field the row must have, trimmed.
    fn get(&self, column: &str) -> Result<&str> {
        let i = *self
            .columns
            .get(column)
            .ok_or_else(|| Error(format!("{}: no column {}", self.file, column)))?;
        self.record
            .get(i)
            .map(str::trim)
            .ok_or_else(|| self.error(&format!("no field {column}")))
    }

    /// A field that may be missing (column absent or row too short): empty then.
    fn optional(&self, column: &str) -> &str {
        self.columns
            .get(column)
            .and_then(|&i| self.record.get(i))
            .map_or("", str::trim)
    }

    fn number<T: std::str::FromStr>(&self, column: &str) -> Result<T> {
        self.get(column)?
            .parse()
            .map_err(|_| self.error(&format!("{column} is not a number")))
    }

    fn date(&self, column: &str) -> Result<Date> {
        Date::parse(self.get(column)?).ok_or_else(|| self.error(&format!("{column} is not a date")))
    }

    /// `H:MM:SS` or `HH:MM:SS`, hours possibly past 24.
    fn time(&self, column: &str) -> Result<Time> {
        parse_time(self.get(column)?).ok_or_else(|| {
            self.error(&format!(
                "{column} is not a time (empty times are not supported)"
            ))
        })
    }
}

fn parse_time(text: &str) -> Option<Time> {
    let mut parts = text.split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || m.len() != 2 || s.len() != 2 || h.is_empty() || h.len() > 3 {
        return None;
    }
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    if !(digits(h) && digits(m) && digits(s)) {
        return None;
    }
    let (h, m, s): (Time, Time, Time) = (h.parse().ok()?, m.parse().ok()?, s.parse().ok()?);
    (m < 60 && s < 60).then_some(h * 3600 + m * 60 + s)
}

/// Calls `each` on every row of `dir/name`. A missing file is an error when `required`,
/// otherwise nothing is read.
fn read_table(
    dir: &Path,
    name: &str,
    required: bool,
    mut each: impl FnMut(&Row) -> Result<()>,
) -> Result<()> {
    let path = dir.join(name);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if !required && e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error(format!("{}: {}", path.display(), e))),
    };
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(file);
    let csv_error = |e: csv::Error| Error(format!("{name}: {e}"));
    let columns: HashMap<String, usize> = reader
        .headers()
        .map_err(csv_error)?
        .iter()
        .enumerate()
        // A byte order mark may start the file.
        .map(|(i, h)| (h.trim_start_matches('\u{feff}').trim().to_string(), i))
        .collect();
    let mut record = csv::StringRecord::new();
    let mut line = 1;
    while reader.read_record(&mut record).map_err(csv_error)? {
        line += 1;
        each(&Row {
            file: name,
            line,
            columns: &columns,
            record: &record,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_time;

    #[test]
    fn times() {
        assert_eq!(parse_time("07:00:00"), Some(7 * 3600));
        assert_eq!(parse_time("7:01:02"), Some(7 * 3600 + 62));
        assert_eq!(parse_time("24:10:00"), Some(24 * 3600 + 600));
        assert_eq!(parse_time(""), None);
        assert_eq!(parse_time("07:60:00"), None);
        assert_eq!(parse_time("07:00"), None);
        assert_eq!(parse_time("07:00:00:00"), None);
        assert_eq!(parse_time("-1:00:00"), None);
    }
}
