//! The method (moved from the middleware on 2026-12-14, `docs/architecture.md` § The method moves
//! into the engine): every candidate of the type scored with exact times, then the best places in
//! distinct zones far enough apart proposed, each with its zone's best places and their trips.
//!
//! The zones no longer serve to estimate (until 2026-12-13 only their representatives were
//! scored first): they keep the proposals diverse and present each one with its neighbours.
//! Stations have no zones: each station is a zone of its own (decided by the user 2026-11-08).
//!
//! The score (`docs/evaluation.md` § Scores), one only (decided by the user 2026-11-08): the
//! mean time per person plus half of what the longest trip has more. Lower is better.

use std::collections::HashSet;

use crate::date::Date;
use crate::engine::{Engine, Leg, Participant, PlaceType, StreetMode, Times, Trip};
use crate::gtfs::Time;

/// The method's constants, measured on Toulouse's bars, to measure again on other data.
/// Between the places proposed, in metres.
pub const ZONE_SPACING: f64 = 500.0;
/// Places of a proposed zone shown with their trips, the proposal included.
pub const ZONE_SHOWN_PLACES: usize = 5;
/// Zones proposed.
pub const PROPOSALS: usize = 3;
/// Added to every car trip (the engine drives door to door).
pub const CAR_PARKING: f64 = 5.0 * 60.0;
/// A participant with transit but without walking may still walk this long: a short walk is a
/// valid way to go (decided by the user 2026-11-08); longer, the place is out of reach for their
/// modes.
pub const SHORT_WALK: f64 = 15.0 * 60.0;

/// A way of travelling of a participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Walk,
    Bike,
    Car,
    Transit,
}

impl Mode {
    /// Decides between two modes of equal time: the same time either way, only the mode shown
    /// can differ.
    pub const ORDER: [Mode; 4] = [Mode::Walk, Mode::Bike, Mode::Car, Mode::Transit];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Walk => "walk",
            Mode::Bike => "bike",
            Mode::Car => "car",
            Mode::Transit => "transit",
        }
    }

    fn street(self) -> Option<StreetMode> {
        match self {
            Mode::Walk => Some(StreetMode::Walk),
            Mode::Bike => Some(StreetMode::Bike),
            Mode::Car => Some(StreetMode::Car),
            Mode::Transit => None,
        }
    }

    /// The name of a street leg, as MOTIS named them (the page reads them).
    fn leg(street: StreetMode) -> &'static str {
        match street {
            StreetMode::Walk => "WALK",
            StreetMode::Bike => "BIKE",
            StreetMode::Car => "CAR",
        }
    }
}

/// A participant's time by each mode (in `Mode::ORDER`), `None` where not available.
type ByMode = [Option<f64>; 4];

/// A participant's fastest mode to a place. `seconds` is what is scored (with transit, the wait
/// until the meeting time when arriving early); `travel` is the door-to-door time shown, without
/// that wait.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub mode: Mode,
    pub seconds: f64,
    pub travel: f64,
}

/// The fastest mode among the times known; `None` when there is none.
pub fn fastest(times: &ByMode, transit_wait: f64) -> Option<Choice> {
    let mut best: Option<Choice> = None;
    for mode in Mode::ORDER {
        let Some(seconds) = times[mode as usize] else {
            continue;
        };
        if best.is_none_or(|b| seconds < b.seconds) {
            let travel = if mode == Mode::Transit {
                seconds - transit_wait
            } else {
                seconds
            };
            best = Some(Choice {
                mode,
                seconds,
                travel,
            });
        }
    }
    best
}

/// The mean time per person plus half of what the longest trip has more: (1 − β)·mean + β·max
/// with β = ½ (Ogryczak), so that the one coming from far is not penalized much, and a longer
/// trip for someone never improves it. Every person counts in the mean (a participant of 3
/// people counts 3 times), not in the longest trip.
pub fn score_of(seconds: &[f64], people: &[u32]) -> f64 {
    let (mut total, mut persons, mut longest) = (0.0, 0, 0.0f64);
    for (&s, &n) in seconds.iter().zip(people) {
        total += f64::from(n) * s;
        persons += n;
        longest = longest.max(s);
    }
    (total / f64::from(persons) + longest) / 2.0
}

/// The great-circle distance in metres (the same formula as the zones' scripts).
pub fn haversine(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const EARTH_RADIUS: f64 = 6_371_000.0;
    let rad = std::f64::consts::PI / 180.0;
    let d_lat = (lat2 - lat1) * rad;
    let d_lon = (lon2 - lon1) * rad;
    let a = (d_lat / 2.0).sin() * (d_lat / 2.0).sin()
        + (lat1 * rad).cos() * (lat2 * rad).cos() * (d_lon / 2.0).sin() * (d_lon / 2.0).sin();
    2.0 * EARTH_RADIUS * a.sqrt().asin()
}

/// A place being scored: each participant's times by mode, the transit wait and trip kept.
#[derive(Debug, Clone)]
struct Candidate {
    target: u32,
    times: Vec<ByMode>,
    waits: Vec<f64>,
    trips: Vec<Option<Trip>>,
    /// Set by `rate`: each participant's fastest mode, the score, and whether everyone can
    /// reach the place.
    choices: Vec<Choice>,
    score: f64,
    reachable: bool,
}

impl Candidate {
    fn new(target: u32, participants: usize) -> Candidate {
        Candidate {
            target,
            times: vec![[None; 4]; participants],
            waits: vec![0.0; participants],
            trips: vec![None; participants],
            choices: Vec::new(),
            score: 0.0,
            reachable: false,
        }
    }

    fn rate(&mut self, people: &[u32]) {
        let choices: Option<Vec<Choice>> = (0..self.times.len())
            .map(|i| fastest(&self.times[i], self.waits[i]))
            .collect();
        (self.choices, self.score, self.reachable) = match choices {
            Some(choices) => {
                let seconds: Vec<f64> = choices.iter().map(|c| c.seconds).collect();
                let score = score_of(&seconds, people);
                (choices, score, true)
            }
            None => (Vec::new(), 0.0, false),
        };
    }

    /// The times on the streets of column `column` of the engine's times: walk (for a
    /// participant with transit but without walking, only up to `SHORT_WALK`), bike and car (with
    /// the parking time), rounded to the second.
    fn street_times(&mut self, column: usize, times: &[Times], participants: &[Participant]) {
        for (i, (p, t)) in participants.iter().zip(times).enumerate() {
            let at = |mode: &Option<Vec<Option<u32>>>| {
                mode.as_ref().and_then(|m| m[column]).map(f64::from)
            };
            let short_only = !p.walk;
            let walks = !short_only || p.transit;
            if let Some(d) = at(&t.walk) {
                if walks && !(short_only && d > SHORT_WALK) {
                    self.times[i][Mode::Walk as usize] = Some(d.round());
                }
            }
            if let Some(d) = at(&t.bike).filter(|_| p.bike) {
                self.times[i][Mode::Bike as usize] = Some(d.round());
            }
            if let Some(d) = at(&t.car).filter(|_| p.car) {
                self.times[i][Mode::Car as usize] = Some((d + CAR_PARKING).round());
            }
        }
    }
}

/// A participant's fastest way to a place, as shown: times in seconds from the meeting time.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub mode: Mode,
    pub seconds: f64,
    pub travel: f64,
    /// With transit, the trip's departure and arrival; `None` on the streets.
    pub departure: Option<Time>,
    pub arrival: Option<Time>,
    /// With transit, the trip's legs; on the streets, one leg arriving at the meeting time; none
    /// when the engine has no path.
    pub legs: Vec<Leg>,
}

/// A place with its trips: one per participant, `None` for someone who cannot reach it (then
/// no score).
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    pub target: u32,
    pub score: Option<f64>,
    pub trips: Vec<Option<Shown>>,
}

/// A proposed zone: its places shown, best first (the proposal first), and its other places
/// (indices of `Engine::target`), listed without trips. `zone` is `None` for a station.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub zone: Option<u32>,
    pub places: Vec<Scored>,
    pub others: Vec<u32>,
}

/// The method for a question: the proposals, best first.
pub fn propose(
    engine: &Engine,
    date: Date,
    meeting: Time,
    kind: PlaceType,
    participants: &[Participant],
    people: &[u32],
) -> Vec<Proposal> {
    let targets = engine.of_type(kind);
    if targets.is_empty() {
        return Vec::new();
    }
    // Every place scored
    let times = engine.times(date, meeting, kind, participants);
    let mut all: Vec<Candidate> = targets
        .iter()
        .enumerate()
        .map(|(column, &target)| {
            let mut candidate = Candidate::new(target, participants.len());
            candidate.street_times(column, &times, participants);
            for (i, t) in times.iter().enumerate() {
                if let Some(d) = t.transit.as_ref().and_then(|m| m[column]) {
                    candidate.times[i][Mode::Transit as usize] = Some(f64::from(d));
                }
            }
            candidate
        })
        .collect();
    let order = rank(&mut all, people);

    // Each candidate's zone and position, apart: a closure reading `all` would borrow it, and
    // `all` changes below
    let zone_of: Vec<Option<u32>> = all.iter().map(|c| engine.target(c.target).zone).collect();
    let at: Vec<(f64, f64)> = all
        .iter()
        .map(|c| (engine.target(c.target).lat, engine.target(c.target).lon))
        .collect();
    let proposals = choose(&order, &zone_of, &at);
    let zones = zone_places(&order, &zone_of, &proposals);
    let shown: Vec<usize> = zones.iter().flatten().copied().collect();
    exact_transit(engine, date, meeting, participants, &mut all, &shown);

    // The order stays the times' (the engine's trips have the same times); the trips give the
    // scores shown and the legs. A place whose trip was not found leaves its zone.
    for &j in &shown {
        all[j].rate(people);
    }
    let mut result: Vec<Proposal> = Vec::new();
    for (k, &j) in proposals.iter().enumerate() {
        let zone = zone_of[j];
        let places: Vec<&Candidate> = zones[k]
            .iter()
            .map(|&m| &all[m])
            .filter(|c| c.reachable)
            .collect();
        if places.is_empty() {
            continue; // no one could still reach any of its places
        }
        let others = match zone {
            Some(zone) => engine.zones()[zone as usize]
                .members
                .iter()
                .copied()
                .filter(|&m| places.iter().all(|c| c.target != m))
                .collect(),
            None => Vec::new(),
        };
        let places = places
            .into_iter()
            .map(|c| Scored {
                target: c.target,
                score: Some(c.score),
                trips: c.choices.iter().zip(&c.trips).map(shown_trip).collect(),
            })
            .collect();
        result.push(Proposal {
            zone,
            places,
            others,
        });
    }
    // Stable: equal scores keep the order of the times
    result.sort_by(|a, b| place_score(a).total_cmp(&place_score(b)));
    let mut places: Vec<&mut Scored> = result.iter_mut().flat_map(|p| &mut p.places).collect();
    street_paths(engine, participants, &mut places);
    result
}

fn place_score(proposal: &Proposal) -> f64 {
    proposal.places[0].score.unwrap_or(f64::INFINITY)
}

/// One place's trips, for a place of a proposed zone chosen in the page: the times on the streets,
/// the exact transit trips, each participant's fastest mode, the score when everyone reaches it,
/// the street paths. `target` must be a candidate of `kind`.
pub fn place(
    engine: &Engine,
    date: Date,
    meeting: Time,
    kind: PlaceType,
    participants: &[Participant],
    people: &[u32],
    target: u32,
) -> Scored {
    let column = engine
        .of_type(kind)
        .binary_search(&target)
        .expect("a candidate of the type");
    let times = engine.times(date, meeting, kind, participants);
    let mut candidates = vec![Candidate::new(target, participants.len())];
    candidates[0].street_times(column, &times, participants);
    exact_transit(engine, date, meeting, participants, &mut candidates, &[0]);
    let candidate = &candidates[0];
    let choices: Vec<Option<Choice>> = (0..participants.len())
        .map(|i| fastest(&candidate.times[i], candidate.waits[i]))
        .collect();
    let score = choices
        .iter()
        .map(|c| c.map(|c| c.seconds))
        .collect::<Option<Vec<f64>>>()
        .map(|seconds| score_of(&seconds, people));
    let mut scored = Scored {
        target,
        score,
        trips: choices
            .iter()
            .zip(&candidate.trips)
            .map(|(choice, trip)| choice.as_ref().and_then(|c| shown_trip((c, trip))))
            .collect(),
    };
    street_paths(engine, participants, &mut [&mut scored]);
    scored
}

/// Sets every candidate's choices and score, and returns the indices of those everyone can
/// reach, best first. Equal scores keep the candidates' order (`sort_by` is stable).
fn rank(candidates: &mut [Candidate], people: &[u32]) -> Vec<usize> {
    for c in candidates.iter_mut() {
        c.rate(people);
    }
    let mut reachable: Vec<usize> = (0..candidates.len())
        .filter(|&j| candidates[j].reachable)
        .collect();
    reachable.sort_by(|&a, &b| candidates[a].score.total_cmp(&candidates[b].score));
    reachable
}

/// The proposals among the candidates ranked (`order`, best first; `zone` and `at`, each
/// candidate's zone and position): the best places, each in another zone and at least
/// `ZONE_SPACING` from those before, `PROPOSALS` at most. A zone is judged by its best place:
/// left out, its other places are too (a proposal is its zone's best place).
fn choose(order: &[usize], zone: &[Option<u32>], at: &[(f64, f64)]) -> Vec<usize> {
    let mut proposals: Vec<usize> = Vec::new();
    let mut judged = HashSet::new();
    for &j in order {
        if proposals.len() == PROPOSALS {
            break;
        }
        if let Some(z) = zone[j] {
            if !judged.insert(z) {
                continue;
            }
        }
        let distinct = proposals.iter().all(|&k| {
            let same_zone = zone[j].is_some() && zone[k] == zone[j];
            let (a, b) = (at[j], at[k]);
            !same_zone && haversine(a.0, a.1, b.0, b.1) >= ZONE_SPACING
        });
        if distinct {
            proposals.push(j);
        }
    }
    proposals
}

/// Each proposal's places shown: itself and the best others of its zone (none for a station),
/// `ZONE_SHOWN_PLACES` at most, best first.
fn zone_places(order: &[usize], zone: &[Option<u32>], proposals: &[usize]) -> Vec<Vec<usize>> {
    proposals
        .iter()
        .map(|&j| {
            order
                .iter()
                .copied()
                .filter(|&m| m == j || zone[j].is_some() && zone[m] == zone[j])
                .take(ZONE_SHOWN_PLACES)
                .collect()
        })
        .collect()
}

/// The transit trip of every transit participant to every candidate of `which`; no trip removes
/// the transit time.
fn exact_transit(
    engine: &Engine,
    date: Date,
    meeting: Time,
    participants: &[Participant],
    candidates: &mut [Candidate],
    which: &[usize],
) {
    let pairs: Vec<(usize, usize)> = (0..participants.len())
        .filter(|&i| participants[i].transit)
        .flat_map(|i| which.iter().map(move |&j| (i, j)))
        .collect();
    if pairs.is_empty() {
        return;
    }
    let requests: Vec<((f64, f64), &str)> = pairs
        .iter()
        .map(|&(i, j)| {
            let p = participants[i];
            (
                (p.lat, p.lon),
                engine.target(candidates[j].target).id.as_str(),
            )
        })
        .collect();
    let trips = engine.trips(date, meeting, &requests);
    for (&(i, j), trip) in pairs.iter().zip(trips) {
        let candidate = &mut candidates[j];
        match trip {
            Some(trip) => {
                candidate.times[i][Mode::Transit as usize] = Some(f64::from(trip.seconds));
                candidate.waits[i] = f64::from(trip.wait);
                candidate.trips[i] = Some(trip);
            }
            None => {
                candidate.times[i][Mode::Transit as usize] = None;
                candidate.waits[i] = 0.0;
                candidate.trips[i] = None;
            }
        }
    }
}

/// A participant's trip for their fastest mode; the street legs are added by `street_paths`.
fn shown_trip((choice, transit): (&Choice, &Option<Trip>)) -> Option<Shown> {
    let mut shown = Shown {
        mode: choice.mode,
        seconds: choice.seconds,
        travel: choice.travel,
        departure: None,
        arrival: None,
        legs: Vec::new(),
    };
    if let (Mode::Transit, Some(trip)) = (choice.mode, transit) {
        shown.departure = Some(trip.departure);
        shown.arrival = Some(trip.arrival);
        shown.legs = trip.legs.clone();
    }
    Some(shown)
}

/// The street paths of the places' trips on foot, by bike or by car: one leg each, arriving at
/// the meeting time. Asked in one call for all the places, so that the engine searches once per
/// participant and mode (`Engine::paths`), not once per place. A path the engine cannot give
/// leaves the trip without legs.
fn street_paths(engine: &Engine, participants: &[Participant], places: &mut [&mut Scored]) {
    // (place, participant, mode) of each path asked
    let asked: Vec<(usize, usize, StreetMode)> = places
        .iter()
        .enumerate()
        .flat_map(|(k, place)| {
            place
                .trips
                .iter()
                .enumerate()
                .filter_map(move |(i, t)| Some((k, i, t.as_ref()?.mode.street()?)))
        })
        .collect();
    if asked.is_empty() {
        return;
    }
    let requests: Vec<((f64, f64), &str, StreetMode)> = asked
        .iter()
        .map(|&(k, i, mode)| {
            let id = engine.target(places[k].target).id.as_str();
            ((participants[i].lat, participants[i].lon), id, mode)
        })
        .collect();
    let paths = engine.paths(&requests);
    for (&(k, i, mode), path) in asked.iter().zip(paths) {
        let (Some(path), Some(trip)) = (path, places[k].trips[i].as_mut()) else {
            continue;
        };
        trip.legs = vec![Leg {
            mode: Mode::leg(mode),
            from: String::new(),
            to: String::new(),
            departure: -(path.seconds as Time),
            arrival: 0,
            path: path.path,
            line: String::new(),
            headsign: String::new(),
            color: String::new(),
            stops: 0,
        }];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fastest_mode_and_the_order_between_equals() {
        let times = [Some(600.0), Some(600.0), None, Some(500.0)];
        let choice = fastest(&times, 120.0).unwrap();
        assert_eq!(
            (choice.mode, choice.seconds, choice.travel),
            (Mode::Transit, 500.0, 380.0)
        );
        // Equal times: the first of Mode::ORDER
        let times = [None, Some(600.0), Some(600.0), Some(600.0)];
        assert_eq!(fastest(&times, 0.0).unwrap().mode, Mode::Bike);
        assert_eq!(fastest(&[None; 4], 0.0), None);
    }

    #[test]
    fn the_score_weighs_people_in_the_mean_only() {
        // (10 + 30) / 2 = 20 min mean, 30 min longest: 25 min
        assert_eq!(score_of(&[600.0, 1800.0], &[1, 1]), 1500.0);
        // 3 people at 10 min, 1 at 30: mean 15 min, longest 30: 22.5 min
        assert_eq!(score_of(&[600.0, 1800.0], &[3, 1]), 1350.0);
    }

    /// A candidate with these scores' seconds for two participants, `None` out of reach.
    fn candidate(a: Option<f64>, b: Option<f64>) -> Candidate {
        let mut c = Candidate::new(0, 2);
        c.times[0][Mode::Walk as usize] = a;
        c.times[1][Mode::Walk as usize] = b;
        c
    }

    #[test]
    fn rank_best_first_without_those_out_of_reach() {
        let mut places = [
            candidate(Some(10.0), Some(30.0)),
            candidate(Some(19.0), Some(20.0)),
        ];
        assert_eq!(rank(&mut places, &[1, 1]), [1, 0]);
        let mut places = [
            candidate(Some(10.0), None),
            candidate(Some(40.0), Some(40.0)),
        ];
        assert_eq!(rank(&mut places, &[1, 1]), [1]);
        assert!(!places[0].reachable && places[0].choices.is_empty());
        assert!(places[1].reachable && places[1].score == 40.0);
    }

    #[test]
    fn rank_keeps_the_order_of_equal_scores() {
        // Many places: a sort may be stable by chance on a few
        let mut places: Vec<Candidate> = (0..60)
            .map(|j| candidate(Some(f64::from(10 * (j % 3))), Some(20.0)))
            .collect();
        for (j, c) in places.iter_mut().enumerate() {
            c.target = j as u32;
        }
        let order = rank(&mut places, &[1, 1]);
        for pair in order.windows(2) {
            let (a, b) = (&places[pair[0]], &places[pair[1]]);
            assert!(a.score < b.score || a.target < b.target, "{pair:?}");
        }
    }

    /// On a line east from 43.6° N, 1.44° E: a position `metres` along it.
    fn along(metres: f64) -> (f64, f64) {
        (43.6, 1.44 + metres / 80_600.0)
    }

    #[test]
    fn proposals_in_distinct_zones_far_enough_apart() {
        // 0 and 100 m in zone 0, 600 m in zone 1, 900 m in zone 2, 1,200 m a station, 2,000 m
        // in zone 3; ranked in this order
        let zone = [Some(0), Some(0), Some(1), Some(2), None, Some(3)];
        let at = [0.0, 100.0, 600.0, 900.0, 1200.0, 2000.0].map(along);
        // 1: the same zone as 0; 3: 300 m from 2; then the station, 600 m from 2
        assert_eq!(choose(&[0, 1, 2, 3, 4, 5], &zone, &at), [0, 2, 4]);
        // A zone is judged by its best place: in zone 0, 0 is 300 m from the first proposal (zone
        // 1) and 1 700 m from it; 0 left out, its zone is, and 1 with it
        let zone2 = [Some(1), Some(0), Some(0)];
        let at2 = [300.0, 0.0, 1000.0].map(along);
        assert_eq!(choose(&[0, 1, 2], &zone2, &at2), [0]);
        // A station 300 m from a proposal is left out
        assert_eq!(choose(&[3, 4, 5], &zone, &at), [3, 5]);
    }

    #[test]
    fn a_zone_shows_its_best_places() {
        // Zone 0: candidates 0 to 6; a station, 7
        let zone = [Some(0); 7].into_iter().chain([None]).collect::<Vec<_>>();
        let order = [6, 7, 2, 0, 5, 1, 4, 3];
        assert_eq!(
            zone_places(&order, &zone, &[6, 7]),
            [vec![6, 2, 0, 5, 1], vec![7]]
        );
    }

    #[test]
    fn haversine_in_metres() {
        // One degree of latitude: 111.2 km
        let d = haversine(43.0, 1.44, 44.0, 1.44);
        assert!((d - 111_195.0).abs() < 1.0, "{d}");
        assert_eq!(haversine(43.6, 1.44, 43.6, 1.44), 0.0);
    }
}
