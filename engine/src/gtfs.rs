//! Loading a GTFS feed (an unzipped directory): stops, trips, their stop times, their shapes and
//! the days each trip runs; then the connections of a time window, the input of a timetable scan.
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

/// A place where vehicles stop (`location_type` 0 or empty; stations, entrances… are left out).
#[derive(Debug)]
pub struct Stop {
    pub id: String,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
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
    /// The rows of `transfers.txt` between stops of `stops` (rows about stations, or of types
    /// other than 0 to 3, are left out).
    pub transfers: Vec<Transfer>,
    pub stop_times: Vec<StopTime>,
    pub shapes: Vec<Shape>,
    /// For each service, the days it runs.
    services: Vec<HashSet<Date>>,
}

impl Feed {
    /// Reads `stops.txt`, `trips.txt`, `stop_times.txt`, the calendars (`calendar.txt`,
    /// `calendar_dates.txt`, either may be missing) and `shapes.txt` (may be missing) of an
    /// unzipped feed.
    pub fn load(dir: &Path) -> Result<Feed> {
        let mut services = Services::load(dir)?;

        let mut stops = Vec::new();
        let mut stop_index = HashMap::new();
        read_table(dir, "stops.txt", true, |row| {
            if !matches!(row.optional("location_type"), "" | "0") {
                return Ok(());
            }
            let id = row.get("stop_id")?.to_string();
            stop_index.insert(id.clone(), stops.len() as u32);
            stops.push(Stop {
                id,
                name: row.get("stop_name")?.to_string(),
                lat: row.number("stop_lat")?,
                lon: row.number("stop_lon")?,
            });
            Ok(())
        })?;

        let mut routes = HashMap::new();
        read_table(dir, "routes.txt", true, |row| {
            let color = row.optional("route_color");
            let valid = color.len() == 6 && color.bytes().all(|b| b.is_ascii_hexdigit());
            routes.insert(
                row.get("route_id")?.to_string(),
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
            shape_rows
                .entry(row.get("shape_id")?.to_string())
                .or_default()
                .push((
                    row.number("shape_pt_sequence")?,
                    row.number("shape_pt_lat")?,
                    row.number("shape_pt_lon")?,
                    distance,
                ));
            Ok(())
        })?;
        let mut shapes = Vec::with_capacity(shape_rows.len());
        let mut shape_index = HashMap::new();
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

        let mut trips = Vec::new();
        let mut trip_index = HashMap::new();
        read_table(dir, "trips.txt", true, |row| {
            let id = row.get("trip_id")?.to_string();
            trip_index.insert(id.clone(), trips.len() as u32);
            trips.push(Trip {
                id,
                route_id: row.get("route_id")?.to_string(),
                headsign: row.optional("trip_headsign").to_string(),
                // A service without any day (absent from the calendars) never runs.
                service: services.index(row.get("service_id")?),
                stop_times: 0..0,
                shape: shape_index.get(row.optional("shape_id")).copied(),
            });
            Ok(())
        })?;

        // The rows of a trip need not be together nor in order: gather, then sort.
        let mut rows: Vec<(u32, u32, StopTime)> = Vec::new();
        read_table(dir, "stop_times.txt", true, |row| {
            let trip = *trip_index
                .get(row.get("trip_id")?)
                .ok_or_else(|| row.error("unknown trip_id"))?;
            let stop = *stop_index
                .get(row.get("stop_id")?)
                .ok_or_else(|| row.error("unknown stop_id, or not a stop point"))?;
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
        rows.sort_unstable_by_key(|&(trip, sequence, _)| (trip, sequence));

        let mut stop_times = Vec::with_capacity(rows.len());
        let mut start = 0;
        for (i, &(trip, _, stop_time)) in rows.iter().enumerate() {
            stop_times.push(stop_time);
            if i + 1 == rows.len() || rows[i + 1].0 != trip {
                trips[trip as usize].stop_times = start..i + 1;
                start = i + 1;
            }
        }

        let mut transfers = Vec::new();
        read_table(dir, "transfers.txt", false, |row| {
            let (Some(&from), Some(&to)) = (
                stop_index.get(row.get("from_stop_id")?),
                stop_index.get(row.get("to_stop_id")?),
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

        Ok(Feed {
            routes,
            transfers,
            stops,
            trips,
            stop_times,
            shapes,
            services: services.days,
        })
    }

    /// The first and last days any trip runs, `None` for a feed without any.
    pub fn service_days(&self) -> Option<(Date, Date)> {
        let days = self.services.iter().flatten();
        Some((*days.clone().min()?, *days.max()?))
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

/// The days of each service, from `calendar.txt` (weekdays over a date range), then the
/// exceptions of `calendar_dates.txt` (1 adds a day, 2 removes one).
struct Services {
    index: HashMap<String, usize>,
    days: Vec<HashSet<Date>>,
}

impl Services {
    fn load(dir: &Path) -> Result<Services> {
        let mut services = Services {
            index: HashMap::new(),
            days: Vec::new(),
        };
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
            let service = services.index(row.get("service_id")?);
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
            let service = services.index(row.get("service_id")?);
            let day = row.date("date")?;
            match row.get("exception_type")? {
                "1" => services.days[service].insert(day),
                "2" => services.days[service].remove(&day),
                _ => return Err(row.error("exception_type is neither 1 nor 2")),
            };
            Ok(())
        })?;
        Ok(services)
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
