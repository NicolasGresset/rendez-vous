//! The engine's answers, apart from HTTP and JSON (`api.rs`): the data loaded once, then for a
//! meeting the time of every participant to every candidate place of a type, and the transit
//! trips themselves.
//!
//! Loaded once: the walking graph, the feed, the stops and the places placed on the graph, the
//! walks between stops and how long changes take, the walks from each place to its stops. Per
//! request: one walk (Dijkstra) from each participant, the connections of the window, the
//! profiles of the participants in one pass.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use flate2::{write::GzEncoder, Compression};

use crate::city::City;
use crate::csa::{self, Changes, Day, Step};
use crate::date::Date;
use crate::gtfs::{Connection, Feed, Run, Time};
use crate::places::{self, Places, Target, Zone};
use crate::stages;
use crate::walk::{self, Graph, Search, Snap};
use crate::{bike, car, osm, Error, Result};

/// Walks between stops, and between a place or a participant and a stop (stated by the user
/// 2026-12-09).
pub const MAX_TRANSFER: u32 = 10 * 60;
pub const MAX_ACCESS: u32 = 15 * 60;
/// The meeting's late tolerance, and the longest trip looked at (stated by the user 2026-12-09):
/// the window of connections is [meeting − 90 min, meeting + 10 min], and a walk all the way is
/// 90 min at most.
pub const TOLERANCE: Time = 10 * 60;
pub const LONGEST: Time = 90 * 60;
/// The longest drive (decided by the user 2026-12-13: nobody drives longer to have a drink).
pub const LONGEST_DRIVE: Time = 60 * 60;

/// The days of the timetable kept (the last asked): today and tomorrow are most of the requests.
/// A day's connections take ~6 MB on Tisséo.
const DAYS_KEPT: usize = 3;

/// A day's connections cover every window of a meeting that day: from 90 min before its midnight
/// (a meeting at 00:00) to 10 min after the next one (a meeting at 23:45, late).
const DAY_FROM: Time = -LONGEST;
const DAY_TO: Time = 24 * 3600 + TOLERANCE;

/// A day's connections, computed once by whichever request first needs them (`Engine::day`).
type DayCell = Arc<OnceLock<Arc<Day>>>;

/// A point and where it sits on the walking graph (`None`: too far from any street).
type Placed = (f64, f64, Option<Snap>);

/// The kinds of place the page offers, and the categories of the places file each one takes
/// (`PlaceType::categories`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceType {
    Station,
    Bar,
    Cafe,
    Restaurant,
}

impl PlaceType {
    pub const ALL: [PlaceType; 4] = [
        PlaceType::Station,
        PlaceType::Bar,
        PlaceType::Cafe,
        PlaceType::Restaurant,
    ];

    pub fn parse(text: &str) -> Option<PlaceType> {
        PlaceType::ALL.into_iter().find(|t| t.name() == text)
    }

    /// The type of a candidate's category; `None` for a place of the address search only.
    pub fn of_category(category: &str) -> Option<PlaceType> {
        PlaceType::ALL
            .into_iter()
            .find(|t| t.categories().contains(&category))
    }

    pub fn name(self) -> &'static str {
        match self {
            PlaceType::Station => "station",
            PlaceType::Bar => "bar",
            PlaceType::Cafe => "cafe",
            PlaceType::Restaurant => "restaurant",
        }
    }

    fn categories(self) -> &'static [&'static str] {
        match self {
            PlaceType::Station => &["metro", "bus"],
            PlaceType::Bar => &["amenity=bar", "amenity=pub", "amenity=biergarten"],
            PlaceType::Cafe => &["amenity=cafe"],
            PlaceType::Restaurant => &["amenity=restaurant"],
        }
    }
}

/// A participant of `Engine::times`, with the modes asked.
#[derive(Debug, Clone, Copy)]
pub struct Participant {
    pub lat: f64,
    pub lon: f64,
    pub walk: bool,
    pub transit: bool,
    pub bike: bool,
    pub car: bool,
}

/// A participant's times to the candidates, in seconds, `None` where out of reach; a mode not
/// asked gives `None` as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Times {
    /// On foot all the way: 90 min at most with the walk mode; 15 min at most for someone with
    /// transit only (a place next door is reached on foot, decided by the user 2026-11-08).
    pub walk: Option<Vec<Option<u32>>>,
    /// By transit, at least one vehicle: from leaving to the meeting time or the arrival,
    /// whichever is later (the wait counts), arriving 10 min late at most.
    pub transit: Option<Vec<Option<u32>>>,
    /// By bike all the way, 90 min at most (`bike.rs`).
    pub bike: Option<Vec<Option<u32>>>,
    /// By car, door to door, 60 min at most, without the time to park (`car.rs`).
    pub car: Option<Vec<Option<u32>>>,
}

/// A transit trip, in the middleware's shape (`Trip` of `middleware/trip.go`). Times are
/// seconds from the meeting time (negative before it): the middleware knows the time zone.
#[derive(Debug, Clone, PartialEq)]
pub struct Trip {
    pub seconds: Time,
    pub wait: Time,
    pub departure: Time,
    pub arrival: Time,
    pub legs: Vec<Leg>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    /// MOTIS's names: WALK, BUS, TRAM, SUBWAY… (`mode`).
    pub mode: &'static str,
    /// Stop names; empty for the origin and the place.
    pub from: String,
    pub to: String,
    pub departure: Time,
    pub arrival: Time,
    /// The points drawn: walks along the streets (straight where the graph cannot), rides along
    /// their shape (through the stops passed when the feed gives none).
    pub path: Vec<(f64, f64)>,
    pub line: String,
    pub headsign: String,
    /// `#RRGGBB`, or empty.
    pub color: String,
    /// Stops travelled, the one got off at included; 0 for walks.
    pub stops: usize,
}

/// A mode all the way on the streets, for `Engine::paths`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreetMode {
    Walk,
    Bike,
    Car,
}

/// A trip all the way on the streets: its time as `times` counts it, and the points drawn, from
/// the origin to the place.
#[derive(Debug, Clone, PartialEq)]
pub struct StreetPath {
    pub seconds: u32,
    pub path: Vec<(f64, f64)>,
}

pub struct Engine {
    pub city: City,
    graph: Graph,
    /// The cycling and driving graphs, and each target's place on them.
    bike: Graph,
    bike_placed: Vec<Option<Snap>>,
    car: Graph,
    car_placed: Vec<Option<Snap>>,
    feed: Feed,
    stops: Vec<Placed>,
    changes: Changes,
    targets: Vec<Target>,
    zones: Vec<Zone>,
    /// The places file's sources (`Places::sources`).
    pub sources: serde_json::Map<String, serde_json::Value>,
    placed: Vec<Placed>,
    /// For each target, the stops within `MAX_ACCESS` on foot, with the seconds.
    egress: Vec<Vec<(u32, u32)>>,
    /// The targets of each place type (in `PlaceType::ALL`'s order), in the file's order.
    by_type: [Vec<u32>; 4],
    index: HashMap<String, u32>,
    /// The days asked lately, the last first (`Engine::day`).
    days: Mutex<Vec<(Date, DayCell)>>,
    pub places_version: String,
    /// The places file as it was read, compressed (gzip) once for all: `GET /v1/places`.
    pub places_file: Vec<u8>,
    pub gtfs_version: String,
}

impl Engine {
    /// Reads the OSM extract, the unzipped feeds (`Feed::load_all`) and the places file, then
    /// builds the engine.
    pub fn load(city: City, osm_path: &Path, gtfs: &[&Path], places_path: &Path) -> Result<Engine> {
        let network = osm::read(osm_path)?;
        let graph = Graph::new(&network.points, &network.segments);
        let bike = bike::graph(&network);
        let car = car::graph(&network);
        drop(network);
        let feed = Feed::load_all(gtfs)?;
        let bytes = std::fs::read(places_path)
            .map_err(|e| Error(format!("{}: {e}", places_path.display())))?;
        let text = String::from_utf8(bytes)
            .map_err(|e| Error(format!("{}: {e}", places_path.display())))?;
        let places =
            places::parse(&text).map_err(|e| Error(format!("{}: {e}", places_path.display())))?;
        Ok(Engine::new(
            city,
            graph,
            bike,
            car,
            feed,
            places,
            text.as_bytes(),
        ))
    }

    /// Places the stops and the targets on the graph and computes the walks that do not depend
    /// on the time (1 to 2 s on Toulouse). `places_file`: the text `places` was read from.
    pub fn new(
        city: City,
        graph: Graph,
        bike: Graph,
        car: Graph,
        feed: Feed,
        places: Places,
        places_file: &[u8],
    ) -> Engine {
        let Places {
            targets,
            zones,
            sources,
        } = places;
        let place = |lat: f64, lon: f64| (lat, lon, graph.snap(lat, lon));
        let stops: Vec<Placed> = feed.stops.iter().map(|s| place(s.lat, s.lon)).collect();
        let walks = walk::walks_between(&graph, &stops, &stops, MAX_TRANSFER, true);
        let changes = Changes::new(&feed.train_stops(), &walks, &feed.transfers);
        let placed: Vec<Placed> = targets.iter().map(|t| place(t.lat, t.lon)).collect();
        let egress = walk::walks_between(&graph, &placed, &stops, MAX_ACCESS, false);
        let bike_placed = targets.iter().map(|t| bike.snap(t.lat, t.lon)).collect();
        let car_placed = targets.iter().map(|t| car.snap(t.lat, t.lon)).collect();
        let by_type = PlaceType::ALL.map(|kind| {
            (0..targets.len() as u32)
                .filter(|&i| {
                    kind.categories()
                        .contains(&targets[i as usize].category.as_str())
                })
                .collect()
        });
        let index = targets
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.clone(), i as u32))
            .collect();
        // Each feed's days, "20261208-20270115" alone, "20261208-20270115 sncf 20261213-20270531"
        let gtfs_version = feed
            .sources
            .iter()
            .enumerate()
            .map(|(n, (name, days))| {
                let days = match days {
                    Some((first, last)) => format!("{first}-{last}"),
                    None => "empty".to_string(),
                };
                if n == 0 {
                    days
                } else {
                    format!("{name} {days}")
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        Engine {
            city,
            graph,
            bike,
            bike_placed,
            car,
            car_placed,
            feed,
            stops,
            changes,
            targets,
            zones,
            sources,
            placed,
            egress,
            by_type,
            index,
            days: Mutex::new(Vec::new()),
            places_version: places::version(places_file),
            places_file: compressed(places_file),
            gtfs_version,
        }
    }

    /// A day's connections (`csa::Day`), computed by the first request of that day and kept for
    /// the next ones, among the last `DAYS_KEPT` days asked.
    ///
    /// The lock only guards the list: the computation (~30 ms) happens outside it, so that the
    /// requests of other days do not wait. Each day has a `OnceLock`, a cell filled once: if
    /// several requests of a new day come at the same time, one computes it and the others wait
    /// for it, instead of computing it again. The `Arc`s let a request keep its day while it may
    /// leave the list.
    fn day(&self, date: Date) -> Arc<Day> {
        let cell = {
            let mut days = self
                .days
                .lock()
                .expect("no panic while the days are locked");
            match days.iter().position(|(d, _)| *d == date) {
                Some(i) => {
                    let entry = days.remove(i);
                    days.insert(0, entry);
                }
                None => {
                    days.insert(0, (date, Arc::new(OnceLock::new())));
                    days.truncate(DAYS_KEPT);
                }
            }
            Arc::clone(&days[0].1)
        };
        let day = cell.get_or_init(|| Arc::new(Day::new(&self.feed, date, DAY_FROM, DAY_TO)));
        Arc::clone(day)
    }

    /// The days kept, the last asked first (for the tests).
    pub fn days_kept(&self) -> Vec<Date> {
        let days = self
            .days
            .lock()
            .expect("no panic while the days are locked");
        days.iter().map(|(date, _)| *date).collect()
    }

    /// The middle of the candidates, latitude and longitude, where a map may open: their median
    /// on each axis, in the dense part of the city whatever lies far around it (the middle of the
    /// area is wherever the box was drawn). `None` without any.
    pub fn center(&self) -> Option<(f64, f64)> {
        let median = |mut values: Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values.get(values.len() / 2).copied()
        };
        Some((
            median(self.targets.iter().map(|t| t.lat).collect())?,
            median(self.targets.iter().map(|t| t.lon).collect())?,
        ))
    }

    /// The first and last days of the timetable.
    pub fn days(&self) -> Option<(Date, Date)> {
        self.feed.service_days()
    }

    /// The ids of the candidates of a type, in the places file's order: the columns of `times`.
    pub fn candidates(&self, kind: PlaceType) -> impl Iterator<Item = &str> {
        self.of_type(kind)
            .iter()
            .map(|&i| self.targets[i as usize].id.as_str())
    }

    /// The candidates of a type, indices of `target`, in the places file's order (ascending).
    pub fn of_type(&self, kind: PlaceType) -> &[u32] {
        let position = PlaceType::ALL.iter().position(|&t| t == kind).unwrap();
        &self.by_type[position]
    }

    /// Whether a place id is a candidate.
    pub fn knows(&self, id: &str) -> bool {
        self.index.contains_key(id)
    }

    /// A candidate's index, from its id.
    pub fn find(&self, id: &str) -> Option<u32> {
        self.index.get(id).copied()
    }

    /// A candidate, by its index.
    pub fn target(&self, i: u32) -> &Target {
        &self.targets[i as usize]
    }

    /// The zones of the places file.
    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// Each participant's times to every candidate of `kind`, for a meeting on `date` at
    /// `meeting` (seconds since midnight).
    ///
    /// Two chains run side by side: the bike and car searches, one task per participant and
    /// mode; and the walks (one per participant), then the transit scan, which needs only the
    /// stops the walks reach. A request thus lasts about the longer of the two chains, rather
    /// than their sum. Each stage is timed: `streets` from the start to the last street search,
    /// `walk`, `bike` and `car` the work summed over participants, then the transit's stages.
    pub fn times(
        &self,
        date: Date,
        meeting: Time,
        kind: PlaceType,
        participants: &[Participant],
    ) -> Vec<Times> {
        let candidates = self.of_type(kind);
        let start = Instant::now();
        // The bike searches first: the longest, so that none is left alone at the end
        let rides: Vec<(usize, StreetMode)> = [StreetMode::Bike, StreetMode::Car]
            .into_iter()
            .flat_map(|mode| {
                participants
                    .iter()
                    .enumerate()
                    .filter(move |(_, p)| match mode {
                        StreetMode::Bike => p.bike,
                        _ => p.car,
                    })
                    .map(move |(i, _)| (i, mode))
            })
            .collect();
        let walkers: Vec<usize> = (0..participants.len())
            .filter(|&i| participants[i].walk || participants[i].transit)
            .collect();

        // `scope` lets the thread of the rides borrow `participants` and `self`, as `in_parallel`
        // does: it is sure to end before the scope does.
        let (ridden, rides_done, walked, walks_done, transit) = std::thread::scope(|scope| {
            let ridden = scope.spawn(|| {
                let found = walk::in_parallel(&rides, |search, &(i, mode)| {
                    let start = Instant::now();
                    let (graph, placed, max) = match mode {
                        StreetMode::Car => (
                            &self.car,
                            &self.car_placed,
                            walk::milliseconds(LONGEST_DRIVE as u32),
                        ),
                        _ => (
                            &self.bike,
                            &self.bike_placed,
                            walk::milliseconds(LONGEST as u32),
                        ),
                    };
                    let p = &participants[i];
                    let times = self.street_times(graph, placed, search, p, candidates, max);
                    (times, start.elapsed())
                });
                (found, start.elapsed())
            });
            let walked = walk::in_parallel(&walkers, |search, &i| {
                let start = Instant::now();
                let (access, direct) = self.walk_times(search, &participants[i], candidates);
                (access, direct, start.elapsed())
            });
            let walks_done = start.elapsed();
            let accesses: Vec<Vec<(u32, u32)>> = walkers
                .iter()
                .zip(&walked)
                .filter(|(&i, _)| participants[i].transit)
                .map(|(_, (access, _, _))| access.clone())
                .collect();
            let transit = (!accesses.is_empty())
                .then(|| self.transit_times(date, meeting, candidates, &accesses));
            let (ridden, rides_done) = ridden.join().expect("a street search panicked");
            (ridden, rides_done, walked, walks_done, transit)
        });

        // The stages, in a fixed order
        stages::record("streets", walks_done.max(rides_done));
        if !walkers.is_empty() {
            stages::record("walk", walked.iter().map(|w| w.2).sum());
        }
        for (name, mode) in [("bike", StreetMode::Bike), ("car", StreetMode::Car)] {
            let spent = rides.iter().zip(&ridden).filter(|((_, m), _)| *m == mode);
            if rides.iter().any(|&(_, m)| m == mode) {
                stages::record(name, spent.map(|(_, (_, d))| *d).sum());
            }
        }
        // Each result back to its participant
        let n = participants.len();
        let mut times: Vec<Times> = (0..n)
            .map(|_| Times {
                walk: None,
                transit: None,
                bike: None,
                car: None,
            })
            .collect();
        for (&i, (_, direct, _)) in walkers.iter().zip(walked) {
            times[i].walk = Some(direct);
        }
        for (&(i, mode), (found, _)) in rides.iter().zip(ridden) {
            match mode {
                StreetMode::Car => times[i].car = Some(found),
                _ => times[i].bike = Some(found),
            }
        }
        if let Some((columns, spent)) = transit {
            for (name, spent) in ["connections", "profiles", "egress"].into_iter().zip(spent) {
                stages::record(name, spent);
            }
            let riders = (0..n).filter(|&i| participants[i].transit);
            for (i, column) in riders.zip(columns) {
                times[i].transit = Some(column);
            }
        }
        times
    }

    /// A participant's walk: the stops within `MAX_ACCESS` with transit, and the walk all the way
    /// to each candidate (90 min at most with the walk mode, 15 min otherwise); none too far from
    /// any street.
    fn walk_times(
        &self,
        search: &mut Search,
        p: &Participant,
        candidates: &[u32],
    ) -> (Vec<(u32, u32)>, Vec<Option<u32>>) {
        let Some(snap) = self.graph.snap(p.lat, p.lon) else {
            return (Vec::new(), vec![None; candidates.len()]);
        };
        let longest = if p.walk { LONGEST as u32 } else { MAX_ACCESS };
        let max = walk::reach(longest);
        self.graph.walk(search, &snap, max);
        let access = if p.transit {
            self.stops_near(search, &snap)
        } else {
            Vec::new()
        };
        let direct = candidates
            .iter()
            .map(|&c| self.walk_to(search, &snap, &self.placed[c as usize], max))
            .collect();
        (access, direct)
    }

    /// The transit participants' times to the candidates, from the stops each reaches on foot:
    /// the window of connections cut from the day's, the profiles of the group in one pass, then
    /// the best time to each candidate; with the time of these three stages.
    fn transit_times(
        &self,
        date: Date,
        meeting: Time,
        candidates: &[u32],
        accesses: &[Vec<(u32, u32)>],
    ) -> (Vec<Vec<Option<u32>>>, [Duration; 3]) {
        let start = Instant::now();
        let day = self.day(date);
        let sorted = day.window(meeting - LONGEST, meeting + TOLERANCE);
        let windowed = start.elapsed();
        let start = Instant::now();
        let profiles = csa::profiles_of_group(
            &sorted,
            day.runs.len(),
            self.feed.stops.len(),
            &self.changes,
            accesses,
        );
        let scanned = start.elapsed();
        let start = Instant::now();
        let columns = profiles
            .iter()
            .map(|profile| {
                candidates
                    .iter()
                    .map(|&c| {
                        profile
                            .best(&self.egress[c as usize], meeting, TOLERANCE)
                            .map(|best| best.time as u32)
                    })
                    .collect()
            })
            .collect();
        (columns, [windowed, scanned, start.elapsed()])
    }

    /// The walk from the search's origin to a placed point, in seconds, within `max` millimetres.
    fn walk_to(&self, search: &Search, from: &Snap, to: &Placed, max: u32) -> Option<u32> {
        let to = to.2?;
        self.graph
            .distance(search, from, &to, max)
            .map(walk::seconds)
    }

    /// A participant's times to the candidates on a graph in milliseconds (cycling, driving), in
    /// seconds, within `max` milliseconds; `placed`: the targets on that graph.
    fn street_times(
        &self,
        graph: &Graph,
        placed: &[Option<Snap>],
        search: &mut Search,
        p: &Participant,
        candidates: &[u32],
        max: u32,
    ) -> Vec<Option<u32>> {
        let Some(from) = graph.snap(p.lat, p.lon) else {
            return vec![None; candidates.len()];
        };
        graph.walk(search, &from, max);
        candidates
            .iter()
            .map(|&c| {
                let to = placed[c as usize]?;
                graph
                    .distance(search, &from, &to, max)
                    .map(walk::seconds_of)
            })
            .collect()
    }

    /// The stops within `MAX_ACCESS` on foot of the search's origin, with the seconds.
    fn stops_near(&self, search: &Search, from: &Snap) -> Vec<(u32, u32)> {
        let max = walk::reach(MAX_ACCESS);
        (0..self.stops.len() as u32)
            .filter_map(|i| {
                self.walk_to(search, from, &self.stops[i as usize], max)
                    .map(|s| (i, s))
            })
            .collect()
    }

    /// For each request (an origin, a candidate's id and a mode), the trip on the streets as
    /// `times` counts it, with its path; `None` out of reach (90 min on foot or by bike, 60 by
    /// car) or too far from any street. One search per distinct origin and mode, in parallel,
    /// each stopped once its places are reached.
    ///
    /// # Panics
    /// On an id that is not a candidate (check with `knows`).
    pub fn paths(&self, requests: &[((f64, f64), &str, StreetMode)]) -> Vec<Option<StreetPath>> {
        let mut groups: Vec<((f64, f64), StreetMode, Vec<usize>)> = Vec::new();
        for (k, &(from, _, mode)) in requests.iter().enumerate() {
            match groups.iter_mut().find(|g| g.0 == from && g.1 == mode) {
                Some(group) => group.2.push(k),
                None => groups.push((from, mode, vec![k])),
            }
        }
        let found = stages::timed("searches", || {
            walk::in_parallel(&groups, |search, (from, mode, members)| {
                let start = Instant::now();
                let (graph, max, seconds): (&Graph, u32, fn(u32) -> u32) = match mode {
                    StreetMode::Walk => (&self.graph, walk::reach(LONGEST as u32), walk::seconds),
                    StreetMode::Bike => (
                        &self.bike,
                        walk::milliseconds(LONGEST as u32),
                        walk::seconds_of,
                    ),
                    StreetMode::Car => (
                        &self.car,
                        walk::milliseconds(LONGEST_DRIVE as u32),
                        walk::seconds_of,
                    ),
                };
                let target = |k: usize| self.index[requests[k].1] as usize;
                let placed = |k: usize| match mode {
                    StreetMode::Walk => self.placed[target(k)].2,
                    StreetMode::Bike => self.bike_placed[target(k)],
                    StreetMode::Car => self.car_placed[target(k)],
                };
                let Some(snapped) = graph.snap(from.0, from.1) else {
                    return (
                        *mode,
                        start.elapsed(),
                        members.iter().map(|&k| (k, None)).collect::<Vec<_>>(),
                    );
                };
                // Only these places matter: the search stops once their best ways are known.
                let targets: Vec<Snap> = members.iter().filter_map(|&k| placed(k)).collect();
                graph.walk_toward(search, &snapped, max, &targets);
                let found = members
                    .iter()
                    .map(|&k| {
                        let found = placed(k).and_then(|to| {
                            let cost = graph.distance(search, &snapped, &to, max)?;
                            let mut path = vec![*from];
                            path.extend(graph.path(search, &snapped, &to, max)?);
                            let place = &self.targets[target(k)];
                            path.push((place.lat, place.lon));
                            path.dedup();
                            Some(StreetPath {
                                seconds: seconds(cost),
                                path,
                            })
                        });
                        (k, found)
                    })
                    .collect();
                (*mode, start.elapsed(), found)
            })
        });
        let mut paths = vec![None; requests.len()];
        for (mode, spent, found) in found {
            let name = match mode {
                StreetMode::Walk => "walk",
                StreetMode::Bike => "bike",
                StreetMode::Car => "car",
            };
            stages::record(name, spent);
            for (k, path) in found {
                paths[k] = path;
            }
        }
        paths
    }

    /// For each request (an origin and a candidate's id), the best transit trip for a meeting on
    /// `date` at `meeting`, as `times` counts it, with at least one ride (of those as good, the
    /// one with the fewest rides, then the earliest: `csa::Rounds`); `None` when there is
    /// none or the origin is too far from any street. Origins met several times are scanned once.
    ///
    /// # Panics
    /// On an id that is not a candidate (check with `knows`).
    pub fn trips(
        &self,
        date: Date,
        meeting: Time,
        requests: &[((f64, f64), &str)],
    ) -> Vec<Option<Trip>> {
        // The distinct origins on the graph, and their stops on foot.
        let mut origins: Vec<(f64, f64)> = Vec::new();
        let mut origin_of = Vec::with_capacity(requests.len());
        for &(from, _) in requests {
            let at = origins.iter().position(|&o| o == from).unwrap_or_else(|| {
                origins.push(from);
                origins.len() - 1
            });
            origin_of.push(at);
        }
        let mut search = Search::default();
        let start = Instant::now();
        let accesses: Vec<Vec<(u32, u32)>> = origins
            .iter()
            .map(|&(lat, lon)| match self.graph.snap(lat, lon) {
                Some(snap) => {
                    self.graph.walk(&mut search, &snap, walk::reach(MAX_ACCESS));
                    self.stops_near(&search, &snap)
                }
                None => Vec::new(),
            })
            .collect();
        stages::record("access", start.elapsed());

        // The window cut from the day's (by arrival, for the profiles), and by departure (for
        // the scans at a fixed departure)
        let (day, sorted, connections) = stages::timed("connections", || {
            let day = self.day(date);
            let sorted = day.window(meeting - LONGEST, meeting + TOLERANCE);
            let connections = csa::by_departure(&sorted);
            (day, sorted, connections)
        });
        let runs = &day.runs;
        let profiles = stages::timed("profiles", || {
            csa::profiles_of_group(
                &sorted,
                runs.len(),
                self.feed.stops.len(),
                &self.changes,
                &accesses,
            )
        });
        let start = Instant::now();
        // The rounds from an origin at a departure serve every request that leaves then.
        let mut scans: HashMap<(usize, Time), csa::Rounds> = HashMap::new();
        let mut trips = requests
            .iter()
            .zip(&origin_of)
            .map(|(&(from, id), &o)| {
                let target = self.index[id] as usize;
                let best = profiles[o].best(&self.egress[target], meeting, TOLERANCE)?;
                let rounds = scans.entry((o, best.departure)).or_insert_with(|| {
                    let ready: Vec<(u32, Time)> = accesses[o]
                        .iter()
                        .map(|&(stop, seconds)| (stop, best.departure + seconds as Time))
                        .collect();
                    csa::Rounds::new(self.feed.stops.len(), &ready)
                });
                // Every trip leaving then and arriving by this deadline has the best time: the
                // one with the fewest rides, then the earliest
                let steps = rounds.fewest_rides(
                    &connections,
                    runs.len(),
                    &self.changes,
                    &self.egress[target],
                    best.departure + best.time,
                    best.departure,
                )?;
                Some(self.trip(date, meeting, from, target, &connections, runs, &steps))
            })
            .collect::<Vec<_>>();
        stages::record("journeys", start.elapsed());
        stages::timed("street_walks", || self.walks_on_streets(&mut trips));
        trips
    }

    /// Draws the trips' walks along the streets instead of straight lines: one search per
    /// distinct starting point, in parallel. A walk the graph cannot draw stays straight (a
    /// change Tisséo gives between two stops the walks do not join, a point too far from any
    /// street).
    fn walks_on_streets(&self, trips: &mut [Option<Trip>]) {
        // The walks by starting point: (trip, leg, end).
        type Ends = Vec<(usize, usize, (f64, f64))>;
        let mut groups: Vec<((f64, f64), Ends)> = Vec::new();
        for (i, trip) in trips.iter().enumerate() {
            let Some(trip) = trip else { continue };
            for (j, leg) in trip.legs.iter().enumerate() {
                if leg.mode != "WALK" {
                    continue;
                }
                let (start, end) = (leg.path[0], leg.path[leg.path.len() - 1]);
                match groups.iter_mut().find(|g| g.0 == start) {
                    Some(group) => group.1.push((i, j, end)),
                    None => groups.push((start, vec![(i, j, end)])),
                }
            }
        }
        let max = walk::reach(MAX_ACCESS);
        let drawn = walk::in_parallel(&groups, |search, (start, ends)| {
            let Some(from) = self.graph.snap(start.0, start.1) else {
                return Vec::new();
            };
            self.graph.walk(search, &from, max);
            ends.iter()
                .filter_map(|&(i, j, end)| {
                    let to = self.graph.snap(end.0, end.1)?;
                    let mut path = vec![*start];
                    path.extend(self.graph.path(search, &from, &to, max)?);
                    path.push(end);
                    path.dedup();
                    Some((i, j, path))
                })
                .collect::<Vec<_>>()
        });
        for (i, j, path) in drawn.into_iter().flatten() {
            if let Some(trip) = trips[i].as_mut() {
                trip.legs[j].path = path;
            }
        }
    }

    /// A journey's legs and times, from its steps (`EarliestArrival::journey`).
    #[allow(clippy::too_many_arguments)]
    fn trip(
        &self,
        date: Date,
        meeting: Time,
        from: (f64, f64),
        target: usize,
        connections: &[Connection],
        runs: &[Run],
        steps: &[Step],
    ) -> Trip {
        let stop = |s: u32| &self.feed.stops[s as usize];
        let position = |s: u32| (stop(s).lat, stop(s).lon);
        let walk = |from: String, to: String, departure: Time, arrival: Time, path| Leg {
            mode: "WALK",
            from,
            to,
            departure: departure - meeting,
            arrival: arrival - meeting,
            path,
            line: String::new(),
            headsign: String::new(),
            color: String::new(),
            stops: 0,
        };
        let mut legs = Vec::with_capacity(steps.len() + 1);
        let mut departure = 0;
        let mut at = (0, 0); // the last stop got off at, and when
        for &step in steps {
            match step {
                Step::Access {
                    to,
                    departure: d,
                    arrival,
                } => {
                    departure = d;
                    legs.push(walk(
                        String::new(),
                        stop(to).name.clone(),
                        d,
                        arrival,
                        vec![from, position(to)],
                    ));
                }
                Step::Ride { enter, exit } => {
                    let (a, b) = (connections[enter as usize], connections[exit as usize]);
                    legs.push(self.ride(date, meeting, a, b, runs));
                    at = (b.to, b.arrival);
                }
                Step::Change { from: f, to } if f != to => {
                    let seconds = self.changes.from(f).iter().find(|c| c.0 == to).unwrap().1;
                    legs.push(walk(
                        stop(f).name.clone(),
                        stop(to).name.clone(),
                        at.1,
                        at.1 + seconds,
                        vec![position(f), position(to)],
                    ));
                }
                Step::Change { .. } => {}
            }
        }
        let (last, got_off) = at;
        let egress = self.egress[target]
            .iter()
            .find(|e| e.0 == last)
            .expect("the stop got off at is within reach of the place")
            .1 as Time;
        let arrival = got_off + egress;
        let place = (self.targets[target].lat, self.targets[target].lon);
        legs.push(walk(
            stop(last).name.clone(),
            String::new(),
            got_off,
            arrival,
            vec![position(last), place],
        ));
        Trip {
            seconds: arrival.max(meeting) - departure,
            wait: (meeting - arrival).max(0),
            departure: departure - meeting,
            arrival: arrival - meeting,
            legs,
        }
    }

    /// A ride from connection `a` (boarded) to `b` (got off) of the same run.
    fn ride(&self, date: Date, meeting: Time, a: Connection, b: Connection, runs: &[Run]) -> Leg {
        let run = runs[a.run as usize];
        let trip = &self.feed.trips[run.trip as usize];
        let offset = if run.service_day == date {
            0
        } else {
            -24 * 3600
        };
        let stop_times = self.feed.stop_times_of(trip);
        let first = stop_times
            .iter()
            .position(|s| s.stop == a.from && s.departure + offset == a.departure)
            .expect("the boarding is a stop time of its trip");
        let last = first
            + stop_times[first..]
                .iter()
                .position(|s| s.stop == b.to && s.arrival + offset == b.arrival)
                .expect("the stop got off at comes after the boarding");
        let route = self.feed.routes.get(&trip.route_id);
        let name = |s: u32| self.feed.stops[s as usize].name.clone();
        Leg {
            mode: route.map_or("BUS", |r| mode(r.kind)),
            from: name(a.from),
            to: name(b.to),
            departure: a.departure - meeting,
            arrival: b.arrival - meeting,
            // The vehicle's line; through the stops passed when the feed gives none.
            path: self
                .feed
                .shape_between(trip, first, last)
                .unwrap_or_else(|| {
                    stop_times[first..=last]
                        .iter()
                        .map(|s| {
                            let stop = &self.feed.stops[s.stop as usize];
                            (stop.lat, stop.lon)
                        })
                        .collect()
                }),
            line: route.map_or(String::new(), |r| r.name.clone()),
            headsign: trip.headsign.clone(),
            color: route
                .and_then(|r| r.color.as_ref())
                .map_or(String::new(), |c| format!("#{c}")),
            stops: last - first,
        }
    }
}

/// MOTIS's name of a GTFS `route_type`, basic or extended (the page names them, `js/answer.js`).
pub fn mode(kind: u32) -> &'static str {
    match kind {
        0 | 5 | 900..=999 => "TRAM",
        1 | 400..=499 => "SUBWAY",
        2 | 12 | 100..=199 => "RAIL",
        4 | 1000..=1099 => "FERRY",
        6 | 1300..=1399 => "AERIAL_LIFT",
        7 | 1400..=1499 => "FUNICULAR",
        200..=299 => "COACH",
        _ => "BUS",
    }
}

/// Points in Google's encoded polyline format, at 5 decimal places
/// (developers.google.com/maps/documentation/utilities/polylinealgorithm).
pub fn polyline(points: &[(f64, f64)]) -> String {
    let mut text = String::new();
    let mut previous = (0i64, 0i64);
    for &(lat, lon) in points {
        let (lat, lon) = ((lat * 1e5).round() as i64, (lon * 1e5).round() as i64);
        for delta in [lat - previous.0, lon - previous.1] {
            // The sign in the lowest bit, then 5 bits at a time, lowest first, each chunk but the
            // last flagged by 0x20, shifted into printable characters from '?' (63).
            let mut value = if delta < 0 { !(delta << 1) } else { delta << 1 } as u64;
            while value >= 0x20 {
                text.push(char::from((0x20 | (value & 0x1f)) as u8 + 63));
                value >>= 5;
            }
            text.push(char::from(value as u8 + 63));
        }
        previous = (lat, lon);
    }
    text
}

/// The bytes in the gzip format.
fn compressed(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    // `Write` may fail because it also serves files and sockets; a `Vec` never does
    encoder.write_all(bytes).expect("written in memory");
    encoder.finish().expect("written in memory")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polyline_of_googles_example() {
        let points = [(38.5, -120.2), (40.7, -120.95), (43.252, -126.453)];
        assert_eq!(polyline(&points), "_p~iF~ps|U_ulLnnqC_mqNvxq`@");
        assert_eq!(polyline(&[]), "");
    }

    #[test]
    fn modes() {
        assert_eq!(mode(0), "TRAM");
        assert_eq!(mode(1), "SUBWAY");
        assert_eq!(mode(3), "BUS");
        assert_eq!(mode(6), "AERIAL_LIFT");
        assert_eq!(mode(700), "BUS");
        assert_eq!(mode(109), "RAIL");
    }

    #[test]
    fn place_types() {
        for kind in PlaceType::ALL {
            assert_eq!(PlaceType::parse(kind.name()), Some(kind));
        }
        assert_eq!(PlaceType::parse("Bar"), None);
    }
}
