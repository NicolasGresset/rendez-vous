//! Connection Scan (Dibbelt, Pajor, Strasser, Wagner, 2013), two ways:
//!
//! - `earliest_arrival`: the earliest arrival at every stop when leaving at a given time, by one
//!   pass over the connections sorted by departure;
//! - `profiles`: for every stop, every (departure from the origin, arrival at the stop) worth
//!   keeping over a window, by one pass over the connections sorted by arrival (the mirror of the
//!   article's profile scan, which goes from every stop toward one destination).
//!
//! A connection can be taken when its vehicle has already been boarded, or when one is ready at
//! its stop by its departure. Ready means: arrived on foot from the origin, arrived by another
//! vehicle at that stop at least `CHANGE` before, or arrived by a vehicle at a stop within a walk,
//! the walk counting at least `CHANGE` (at most one walk between two vehicles); `TRAIN_CHANGE`
//! instead of `CHANGE` toward a stop of trains. Taking a
//! connection improves the arrival at its next stop, then readiness there and at the stops
//! within a walk.

use std::collections::BTreeMap;

use crate::date::Date;
use crate::gtfs::{Connection, Feed, Run, Time, Transfer, TransferKind};

/// Time to change vehicles at the same stop: 2 min, as MOTIS's `default_transfer_time`
/// (decided by the user 2026-12-09).
pub const CHANGE: Time = 120;

/// The least time of a change toward a stop where trains stop, from any vehicle (decided by the
/// user 2026-12-14): the stop is the station's centre, not the platform, and a train leaves on
/// time. Two trains of a station are two stops at the same place (one per kind of train).
pub const TRAIN_CHANGE: Time = 5 * 60;

/// How long changing vehicles takes, between two stops or at the same one. Tisséo's
/// `transfers.txt` first, where it gives a time or forbids a change (the operator's data, which
/// knows how deep a metro station is; decided by the user 2026-12-09); otherwise `CHANGE` at the
/// same stop, and the walks between stops, counted at least `CHANGE` (a walk of 1 min between the
/// metro A and B at Jean Jaurès is not a change of 1 min); `TRAIN_CHANGE` toward a stop of trains.
pub struct Changes {
    /// At each stop, the time to change vehicles there, `None` when one may not.
    same_stop: Vec<Option<Time>>,
    /// From each stop, the stops one may change to on foot, with the time.
    outgoing: Vec<Vec<(u32, Time)>>,
    /// Toward each stop, the stops one may change from, with the time (`transfers.txt` has a
    /// direction: A to B need not be B to A).
    incoming: Vec<Vec<(u32, Time)>>,
}

impl Changes {
    /// From the stops where trains stop (`Feed::train_stops`, one per stop), the walks between
    /// stops (`walks[s]`: stops and seconds, from `walk::walks_between`) and the rows of
    /// `transfers.txt`.
    pub fn new(trains: &[bool], walks: &[Vec<(u32, u32)>], transfers: &[Transfer]) -> Changes {
        let stops = trains.len();
        let least = |to: usize| if trains[to] { TRAIN_CHANGE } else { CHANGE };
        let mut same_stop: Vec<Option<Time>> = (0..stops).map(|s| Some(least(s))).collect();
        let mut between: BTreeMap<(u32, u32), Option<Time>> = BTreeMap::new();
        for (from, list) in walks.iter().enumerate() {
            for &(to, seconds) in list {
                let time = (seconds as Time).max(least(to as usize));
                between.insert((from as u32, to), Some(time));
            }
        }
        for t in transfers {
            let time = match t.kind {
                TransferKind::Possible => continue,
                TransferKind::AtLeast(seconds) => Some(seconds),
                TransferKind::Forbidden => None,
            };
            if t.from == t.to {
                same_stop[t.from as usize] = time;
            } else {
                between.insert((t.from, t.to), time);
            }
        }
        let mut outgoing = vec![Vec::new(); stops];
        let mut incoming = vec![Vec::new(); stops];
        for (&(from, to), time) in &between {
            if let Some(time) = *time {
                outgoing[from as usize].push((to, time));
                incoming[to as usize].push((from, time));
            }
        }
        Changes {
            same_stop,
            outgoing,
            incoming,
        }
    }

    /// The changes on foot from a stop to another, with their time.
    pub fn from(&self, stop: u32) -> &[(u32, Time)] {
        &self.outgoing[stop as usize]
    }
}

const NEVER: Time = Time::MAX;
const NONE: u32 = u32::MAX;

/// How one became ready to board at a stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ready {
    Never,
    /// On foot from the origin.
    Access,
    /// Getting off a vehicle at that stop (the same stop: a change of `CHANGE`) or at another
    /// one, then walking.
    After(u32),
}

/// A step of a journey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// From the origin to a stop.
    Access {
        to: u32,
        departure: Time,
        arrival: Time,
    },
    /// In one vehicle, from the connection boarded to the one got off (indices into the scan's
    /// connections).
    Ride { enter: u32, exit: u32 },
    /// Between two vehicles: at the same stop (`from == to`) or walking to another.
    Change { from: u32, to: u32 },
}

/// The result of a scan: per stop, the earliest arrival by a vehicle, and how to get there.
pub struct EarliestArrival {
    /// Arrival by a vehicle (getting off at the stop), `Time::MAX` when never.
    pub arrival: Vec<Time>,
    /// The earliest time one can board at the stop.
    pub ready: Vec<Time>,
    ready_from: Vec<Ready>,
    /// The connections boarded and got off for `arrival`.
    ride: Vec<(u32, u32)>,
}

/// Scans `connections` (sorted by departure, from `Feed::connections`, whose runs number `runs`)
/// over `stops` stops, with how long changes take; `access` the stops reached on foot from the
/// origin, with the time one is there.
pub fn earliest_arrival(
    connections: &[Connection],
    runs: usize,
    stops: usize,
    changes: &Changes,
    access: &[(u32, Time)],
) -> EarliestArrival {
    let mut result = EarliestArrival {
        arrival: vec![NEVER; stops],
        ready: vec![NEVER; stops],
        ready_from: vec![Ready::Never; stops],
        ride: vec![(NONE, NONE); stops],
    };
    for &(stop, time) in access {
        if time < result.ready[stop as usize] {
            result.ready[stop as usize] = time;
            result.ready_from[stop as usize] = Ready::Access;
        }
    }
    // For each run, the connection where it was boarded.
    let mut boarded = vec![NONE; runs];
    for (i, c) in connections.iter().enumerate() {
        let run = c.run as usize;
        if boarded[run] == NONE {
            if !(c.boarding && result.ready[c.from as usize] <= c.departure) {
                continue;
            }
            boarded[run] = i as u32;
        }
        if !c.alighting || c.arrival >= result.arrival[c.to as usize] {
            continue;
        }
        result.arrival[c.to as usize] = c.arrival;
        result.ride[c.to as usize] = (boarded[run], i as u32);
        if let Some(time) = changes.same_stop[c.to as usize] {
            result.improve(c.to, c.to, c.arrival + time);
        }
        for &(next, time) in &changes.outgoing[c.to as usize] {
            result.improve(next, c.to, c.arrival + time);
        }
    }
    result
}

impl EarliestArrival {
    fn improve(&mut self, stop: u32, after: u32, time: Time) {
        if time < self.ready[stop as usize] {
            self.ready[stop as usize] = time;
            self.ready_from[stop as usize] = Ready::After(after);
        }
    }

    /// The journey to the arrival at `stop` by a vehicle, from the origin, or `None` when the
    /// stop is never reached by one. `departure` is the time one leaves the origin.
    pub fn journey(
        &self,
        connections: &[Connection],
        stop: u32,
        departure: Time,
    ) -> Option<Vec<Step>> {
        if self.arrival[stop as usize] == NEVER {
            return None;
        }
        let mut steps = Vec::new();
        let mut at = stop;
        loop {
            let (enter, exit) = self.ride[at as usize];
            steps.push(Step::Ride { enter, exit });
            let boarded_at = connections[enter as usize].from;
            match self.ready_from[boarded_at as usize] {
                Ready::Access => {
                    steps.push(Step::Access {
                        to: boarded_at,
                        departure,
                        arrival: self.ready[boarded_at as usize],
                    });
                    break;
                }
                Ready::After(previous) => {
                    steps.push(Step::Change {
                        from: previous,
                        to: boarded_at,
                    });
                    at = previous;
                }
                Ready::Never => unreachable!("a vehicle was boarded where one was never ready"),
            }
        }
        steps.reverse();
        Some(steps)
    }
}

/// The most rides `Rounds` looks at: more than any trip of the window needs.
const MOST_RIDES: usize = 12;

/// How one became ready to board at a stop, after some rides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadyAfter {
    Never,
    /// On foot from the origin.
    Access,
    /// Getting off at `stop` after `rides` rides, then changing.
    Ride {
        stop: u32,
        rides: u32,
    },
}

/// Ready, arrived, and how, with some number of rides at most.
struct Level {
    /// Arrival by the last of the rides, `NEVER` when never (and always at level 0).
    arrival: Vec<Time>,
    ride: Vec<(u32, u32)>,
    /// The earliest time one can board at each stop after these rides at most.
    ready: Vec<Time>,
    ready_from: Vec<ReadyAfter>,
}

/// Earliest arrivals by number of rides, from one departure (RAPTOR's rounds, each a pass of
/// Connection Scan): level k holds the earliest arrival at each stop with at most k rides. The
/// trip shown is the one with the fewest rides among those as good as the best, then the
/// earliest (decided by the user 2026-12-14: fewer changes are worth more than an earlier
/// arrival that changes nothing to the score). Levels are computed when first needed.
pub struct Rounds {
    levels: Vec<Level>,
}

impl Rounds {
    /// From the stops reached on foot from the origin, with the time one is there.
    pub fn new(stops: usize, access: &[(u32, Time)]) -> Rounds {
        let mut start = Level {
            arrival: vec![NEVER; stops],
            ride: vec![(NONE, NONE); stops],
            ready: vec![NEVER; stops],
            ready_from: vec![ReadyAfter::Never; stops],
        };
        for &(stop, time) in access {
            if time < start.ready[stop as usize] {
                start.ready[stop as usize] = time;
                start.ready_from[stop as usize] = ReadyAfter::Access;
            }
        }
        Rounds {
            levels: vec![start],
        }
    }

    /// Computes the next level: one more ride, boarded where the last level is ready. `false`
    /// when it improves no arrival (no later level would either).
    fn next(&mut self, connections: &[Connection], runs: usize, changes: &Changes) -> bool {
        let rides = self.levels.len() as u32;
        let last = self.levels.last().expect("level 0 is made by new");
        let stops = last.ready.len();
        let mut level = Level {
            arrival: vec![NEVER; stops],
            ride: vec![(NONE, NONE); stops],
            ready: last.ready.clone(),
            ready_from: last.ready_from.clone(),
        };
        let mut boarded = vec![NONE; runs];
        let mut improved = false;
        for (i, c) in connections.iter().enumerate() {
            let run = c.run as usize;
            if boarded[run] == NONE {
                if !(c.boarding && last.ready[c.from as usize] <= c.departure) {
                    continue;
                }
                boarded[run] = i as u32;
            }
            if !c.alighting || c.arrival >= level.arrival[c.to as usize] {
                continue;
            }
            level.arrival[c.to as usize] = c.arrival;
            level.ride[c.to as usize] = (boarded[run], i as u32);
        }
        // Readiness after this ride, from the arrivals: none of them can be boarded from in
        // this level (that would be one more ride)
        for stop in 0..stops {
            let arrival = level.arrival[stop];
            if arrival == NEVER {
                continue;
            }
            let from = ReadyAfter::Ride {
                stop: stop as u32,
                rides,
            };
            let mut improve = |to: u32, time: Time| {
                if time < level.ready[to as usize] {
                    level.ready[to as usize] = time;
                    level.ready_from[to as usize] = from;
                    improved = true;
                }
            };
            if let Some(time) = changes.same_stop[stop] {
                improve(stop as u32, arrival + time);
            }
            for &(next, time) in &changes.outgoing[stop] {
                improve(next, arrival + time);
            }
            if self.levels.iter().all(|l| arrival < l.arrival[stop]) {
                improved = true;
            }
        }
        self.levels.push(level);
        improved
    }

    /// The trip with the fewest rides arriving by `deadline` at a target, then the earliest:
    /// `egress` the stops the target is reached from on foot, with the seconds; `departure` the
    /// time one leaves the origin. `None` when none arrives by then.
    pub fn fewest_rides(
        &mut self,
        connections: &[Connection],
        runs: usize,
        changes: &Changes,
        egress: &[(u32, u32)],
        deadline: Time,
        departure: Time,
    ) -> Option<Vec<Step>> {
        for rides in 1..=MOST_RIDES {
            // A level improving no arrival nor readiness finds nothing the fewer rides did not
            if self.levels.len() <= rides && !self.next(connections, runs, changes) {
                return None;
            }
            let level = &self.levels[rides];
            let found = egress
                .iter()
                .filter(|&&(stop, _)| level.arrival[stop as usize] != NEVER)
                .map(|&(stop, walk)| (level.arrival[stop as usize] + walk as Time, stop))
                .filter(|&(arrival, _)| arrival <= deadline)
                .min();
            if let Some((_, stop)) = found {
                return Some(self.journey(connections, rides, stop, departure));
            }
        }
        None
    }

    /// The journey to the arrival at `stop` with `rides` rides.
    fn journey(
        &self,
        connections: &[Connection],
        rides: usize,
        stop: u32,
        departure: Time,
    ) -> Vec<Step> {
        let mut steps = Vec::new();
        let (mut rides, mut at) = (rides, stop);
        loop {
            let (enter, exit) = self.levels[rides].ride[at as usize];
            steps.push(Step::Ride { enter, exit });
            let boarded_at = connections[enter as usize].from;
            match self.levels[rides - 1].ready_from[boarded_at as usize] {
                ReadyAfter::Access => {
                    steps.push(Step::Access {
                        to: boarded_at,
                        departure,
                        arrival: self.levels[0].ready[boarded_at as usize],
                    });
                    break;
                }
                ReadyAfter::Ride { stop, rides: r } => {
                    steps.push(Step::Change {
                        from: stop,
                        to: boarded_at,
                    });
                    (rides, at) = (r as usize, stop);
                }
                ReadyAfter::Never => {
                    unreachable!("a vehicle was boarded where one was never ready")
                }
            }
        }
        steps.reverse();
        steps
    }
}

/// For every stop, the trips worth keeping: (departure from the origin, arrival at the stop by a
/// vehicle) pairs, by increasing arrival and increasing departure (a pair leaving earlier and
/// arriving later than another is dropped).
pub struct Profiles {
    pub pairs: Vec<Vec<(Time, Time)>>,
}

/// The connections sorted by arrival, for `profiles`. Stable, from `Feed::connections`' order:
/// hops of one trip within the same minute keep the trip's order.
pub fn by_arrival(connections: &[Connection]) -> Vec<Connection> {
    let mut sorted = connections.to_vec();
    sorted.sort_by_key(|c| (c.arrival, c.departure));
    sorted
}

/// Connections sorted by arrival back in `Feed::connections`' order (by departure), for a scan at
/// a fixed departure. Stable: hops with the same times keep their order, which is their trip's.
pub fn by_departure(connections: &[Connection]) -> Vec<Connection> {
    let mut sorted = connections.to_vec();
    sorted.sort_by_key(|c| (c.departure, c.arrival));
    sorted
}

/// The connections of a whole day, computed once for the windows of every request of that day:
/// those of `Feed::connections` over `[from, to]`, sorted by arrival (`by_arrival`), and their runs.
/// Going over the feed's trips, keeping those that run that day and sorting costs ~8 ms on Tisséo
/// a window, ~30 ms a whole day; a window cut from the day, well under a millisecond.
pub struct Day {
    from: Time,
    to: Time,
    by_arrival: Vec<Connection>,
    /// The runs of the day's connections (`Connection::run` indexes them).
    pub runs: Vec<Run>,
}

impl Day {
    pub fn new(feed: &Feed, date: Date, from: Time, to: Time) -> Day {
        let (connections, runs) = feed.connections(date, from, to);
        Day {
            from,
            to,
            by_arrival: by_arrival(&connections),
            runs,
        }
    }

    /// The connections leaving at `from` or later and arriving by `to`, sorted by arrival: those
    /// of `Feed::connections(date, from, to)`, the runs being the day's. The window lies within
    /// the day's. The arrivals are sorted, so the window's are found by binary search; of those,
    /// the connections that left before `from` are left out.
    pub fn window(&self, from: Time, to: Time) -> Vec<Connection> {
        assert!(
            self.from <= from && to <= self.to,
            "a window within the day's"
        );
        let start = self.by_arrival.partition_point(|c| c.arrival < from);
        let end = self.by_arrival.partition_point(|c| c.arrival <= to);
        self.by_arrival[start..end]
            .iter()
            .filter(|c| c.departure >= from)
            .copied()
            .collect()
    }
}

/// Scans `connections` sorted by arrival (`by_arrival`). For each connection, the latest
/// departure from the origin that catches it: walking straight to its stop (`access`: stops and
/// seconds on foot, leaving just in time), staying in its vehicle, or a trip already known to its
/// stop (or to a stop it may be changed from) that arrives early enough to change. Since the
/// scan goes by increasing arrival, a stop's pairs only grow at their end.
pub fn profiles(
    connections: &[Connection],
    runs: usize,
    stops: usize,
    changes: &Changes,
    access: &[(u32, u32)],
) -> Profiles {
    profiles_of_group(connections, runs, stops, changes, &[access.to_vec()]).remove(0)
}

/// `profiles` for several participants in one pass: each connection is read once and looked at
/// for every participant. A participant's labels sit beside the others' (index `stop * k + p`,
/// `run * k + p`), so the k values a connection needs are next to each other in memory.
pub fn profiles_of_group(
    connections: &[Connection],
    runs: usize,
    stops: usize,
    changes: &Changes,
    accesses: &[Vec<(u32, u32)>],
) -> Vec<Profiles> {
    const NO: Time = Time::MIN;
    let k = accesses.len();
    let mut on_foot: Vec<Option<Time>> = vec![None; stops * k];
    for (p, access) in accesses.iter().enumerate() {
        for &(stop, seconds) in access {
            on_foot[stop as usize * k + p] = Some(seconds as Time);
        }
    }
    let mut pairs: Vec<Vec<(Time, Time)>> = vec![Vec::new(); stops * k];
    // Whether any participant has a pair at a stop yet: most changes are skipped early on.
    let mut reached = vec![false; stops];
    // The latest departure from the origin at which each participant is in each run so far.
    let mut in_run = vec![NO; runs * k];
    let mut departure = vec![NO; k];
    let latest = |pairs: &[(Time, Time)], by: Time| -> Time {
        let i = pairs.partition_point(|&(_, arrival)| arrival <= by);
        if i == 0 {
            NO
        } else {
            pairs[i - 1].0
        }
    };
    for c in connections {
        let (from, to, run) = (c.from as usize, c.to as usize, c.run as usize);
        departure.copy_from_slice(&in_run[run * k..run * k + k]);
        if c.boarding {
            for p in 0..k {
                if let Some(seconds) = on_foot[from * k + p] {
                    departure[p] = departure[p].max(c.departure - seconds);
                }
            }
            if let (Some(time), true) = (changes.same_stop[from], reached[from]) {
                for p in 0..k {
                    let found = latest(&pairs[from * k + p], c.departure - time);
                    departure[p] = departure[p].max(found);
                }
            }
            for &(other, time) in &changes.incoming[from] {
                let other = other as usize;
                if !reached[other] {
                    continue;
                }
                for p in 0..k {
                    let found = latest(&pairs[other * k + p], c.departure - time);
                    departure[p] = departure[p].max(found);
                }
            }
        }
        for p in 0..k {
            let d = departure[p];
            if d == NO {
                continue;
            }
            in_run[run * k + p] = d;
            if !c.alighting {
                continue;
            }
            let list = &mut pairs[to * k + p];
            match list.last() {
                Some(&(last_departure, _)) if last_departure >= d => {} // no better
                Some(&(_, last_arrival)) if last_arrival == c.arrival => {
                    *list.last_mut().unwrap() = (d, c.arrival)
                }
                _ => list.push((d, c.arrival)),
            }
            reached[to] = true;
        }
    }
    // One `Profiles` per participant.
    let mut result: Vec<Profiles> = (0..k)
        .map(|_| Profiles {
            pairs: Vec::with_capacity(stops),
        })
        .collect();
    for (i, list) in pairs.into_iter().enumerate() {
        result[i % k].pairs.push(list);
    }
    result
}

impl Profiles {
    /// The best time to a target from the stops it is reached from on foot (`egress`: stops and
    /// seconds), for a meeting at `meeting`: the least `max(arrival, meeting) − departure` with
    /// an arrival by `meeting + tolerance` (arriving early counts the wait), with the departure
    /// and the stop got off at.
    pub fn best(&self, egress: &[(u32, u32)], meeting: Time, tolerance: Time) -> Option<Best> {
        let mut best: Option<Best> = None;
        for &(stop, seconds) in egress {
            let pairs = &self.pairs[stop as usize];
            let walk = seconds as Time;
            // The pairs arriving by the deadline; of those arriving by the meeting time, only the
            // last one (the latest departure) matters.
            let end = pairs.partition_point(|&(_, a)| a + walk <= meeting + tolerance);
            let on_time = pairs.partition_point(|&(_, a)| a + walk <= meeting);
            let candidates = on_time.saturating_sub(1)..end;
            for &(departure, arrival) in &pairs[candidates] {
                let time = (arrival + walk).max(meeting) - departure;
                if best.is_none_or(|b| time < b.time) {
                    best = Some(Best {
                        time,
                        departure,
                        stop,
                    });
                }
            }
        }
        best
    }
}

/// A participant's best trip to a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Best {
    /// `max(arrival, meeting) − departure`, in seconds.
    pub time: Time,
    /// Leaving the origin.
    pub departure: Time,
    /// The stop got off at, before the walk to the target.
    pub stop: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hm(h: i32, m: i32) -> Time {
        h * 3600 + m * 60
    }

    fn hop(from: u32, to: u32, departure: Time, arrival: Time, run: u32) -> Connection {
        Connection {
            from,
            to,
            departure,
            arrival,
            run,
            boarding: true,
            alighting: true,
        }
    }

    /// Stops 0 to 4; run 0: 0 → 1 → 2; run 1 leaves 1 at 08:05 toward 3; run 2 leaves 1 at
    /// 08:06 toward 3; run 3 leaves 4 at 08:06 toward 3 (stop 4 is 3 min on foot from stop 1).
    fn network() -> Vec<Connection> {
        vec![
            hop(0, 1, hm(8, 0), hm(8, 4), 0),
            hop(1, 3, hm(8, 5), hm(8, 15), 1),
            hop(1, 2, hm(8, 5), hm(8, 9), 0),
            hop(1, 3, hm(8, 6), hm(8, 16), 2),
            hop(4, 3, hm(8, 6), hm(8, 12), 3),
            hop(4, 3, hm(8, 8), hm(8, 11), 4),
        ]
    }

    fn changes(walks: &[Vec<(u32, u32)>]) -> Changes {
        Changes::new(&vec![false; walks.len()], walks, &[])
    }

    fn walks() -> Vec<Vec<(u32, u32)>> {
        vec![vec![], vec![(4, 180)], vec![], vec![], vec![(1, 180)]]
    }

    #[test]
    fn riding_and_changing() {
        let connections = network();
        let scan = earliest_arrival(&connections, 5, 5, &changes(&walks()), &[(0, hm(7, 58))]);
        assert_eq!(scan.arrival[1], hm(8, 4));
        assert_eq!(scan.arrival[2], hm(8, 9), "staying in run 0");
        // At stop 1 at 08:04: run 1 (08:05) leaves within the 2 min of a change, run 2 (08:06)
        // does not, nor run 3 at stop 4 (08:06, 3 min away); run 4 (08:08) arrives first.
        assert_eq!(scan.ready[1], hm(8, 6));
        assert_eq!(scan.ready[4], hm(8, 7));
        assert_eq!(scan.arrival[3], hm(8, 11));
        assert_eq!(
            scan.journey(&connections, 3, hm(7, 55)).unwrap(),
            [
                Step::Access {
                    to: 0,
                    departure: hm(7, 55),
                    arrival: hm(7, 58)
                },
                Step::Ride { enter: 0, exit: 0 },
                Step::Change { from: 1, to: 4 },
                Step::Ride { enter: 5, exit: 5 },
            ]
        );
    }

    #[test]
    fn transfers_over_walks() {
        // Walks: 0–1 1 min (counted 2), 1–2 5 min. transfers.txt: 3 min at stop 0, no change at
        // stop 2, 0 → 1 in 4 min (1 → 0 stays a walk), 1 → 2 forbidden, 2 → 3 in 1 min.
        let walks = vec![
            vec![(1, 60)],
            vec![(0, 60), (2, 300)],
            vec![(1, 300)],
            vec![],
        ];
        let at = |from, to, kind| Transfer { from, to, kind };
        let changes = Changes::new(
            &[false; 4],
            &walks,
            &[
                at(0, 0, TransferKind::AtLeast(180)),
                at(2, 2, TransferKind::Forbidden),
                at(0, 1, TransferKind::AtLeast(240)),
                at(1, 2, TransferKind::Forbidden),
                at(2, 3, TransferKind::AtLeast(60)),
                at(3, 2, TransferKind::Possible),
            ],
        );
        assert_eq!(
            changes.same_stop,
            [Some(180), Some(CHANGE), None, Some(CHANGE)]
        );
        assert_eq!(changes.from(0), [(1, 240)]);
        assert_eq!(changes.from(1), [(0, CHANGE)]);
        assert_eq!(changes.from(2), [(1, 300), (3, 60)]);
        assert!(
            changes.from(3).is_empty(),
            "possible, but no walk known: no change"
        );
        assert_eq!(changes.incoming[1], [(0, 240), (2, 300)]);
        assert!(changes.incoming[2].is_empty());
    }

    #[test]
    fn the_fewest_rides_then_the_earliest() {
        // From stop 0 at 07:58: run 0 to 1 then run 1 to 3, arriving 08:12 (two rides); run 2
        // straight to 3, arriving 08:20 (one ride); run 3 from 0 to 4, arriving 08:18 (one ride).
        // The target is reached on foot from 3 (1 min) and from 4 (5 min).
        let connections = vec![
            hop(0, 1, hm(8, 0), hm(8, 5), 0),
            hop(0, 3, hm(8, 1), hm(8, 20), 2),
            hop(0, 4, hm(8, 2), hm(8, 18), 3),
            hop(1, 3, hm(8, 8), hm(8, 12), 1),
        ];
        let walks = vec![vec![]; 5];
        let changes = changes(&walks);
        let egress = [(3, 60), (4, 300)];
        let rides = |deadline| {
            let mut rounds = Rounds::new(5, &[(0, hm(7, 58))]);
            let steps =
                rounds.fewest_rides(&connections, 4, &changes, &egress, deadline, hm(7, 55));
            steps.map(|steps| {
                steps
                    .iter()
                    .filter_map(|s| match s {
                        Step::Ride { exit, .. } => Some(connections[*exit as usize].run),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            rides(hm(8, 30)),
            Some(vec![2]),
            "one ride, the earliest of the two"
        );
        assert_eq!(
            rides(hm(8, 13)),
            Some(vec![0, 1]),
            "only two rides arrive by then"
        );
        assert_eq!(rides(hm(8, 10)), None);
    }

    #[test]
    fn five_minutes_toward_a_train() {
        // Stops 1 and 2 are a station's two stops of trains, at the same place; stop 0 a bus
        // stop 2 min away, 3 a bus stop 6 min away. transfers.txt: 1 min from 3 to 2.
        let walks = vec![
            vec![(1, 120), (2, 120)],
            vec![(0, 120), (2, 0)],
            vec![(0, 120), (1, 0), (3, 360)],
            vec![(2, 360)],
        ];
        let one_minute = Transfer {
            from: 3,
            to: 2,
            kind: TransferKind::AtLeast(60),
        };
        let changes = Changes::new(&[false, true, true, false], &walks, &[one_minute]);
        assert_eq!(
            changes.same_stop,
            [
                Some(CHANGE),
                Some(TRAIN_CHANGE),
                Some(TRAIN_CHANGE),
                Some(CHANGE)
            ]
        );
        assert_eq!(changes.from(0), [(1, TRAIN_CHANGE), (2, TRAIN_CHANGE)]);
        assert_eq!(changes.from(1), [(0, CHANGE), (2, TRAIN_CHANGE)]);
        assert_eq!(changes.from(2), [(0, CHANGE), (1, TRAIN_CHANGE), (3, 360)]);
        assert_eq!(changes.from(3), [(2, 60)], "the operator's time prevails");
    }

    #[test]
    fn the_time_to_change_at_a_stop_decides() {
        // Run 0 reaches stop 1 at 08:04; run 1 leaves it at 08:06, run 2 at 08:08, both to 2.
        let connections = vec![
            hop(0, 1, hm(8, 0), hm(8, 4), 0),
            hop(1, 2, hm(8, 6), hm(8, 10), 1),
            hop(1, 2, hm(8, 8), hm(8, 20), 2),
        ];
        let walks = vec![vec![]; 3];
        let at_stop_1 = |kind| {
            Changes::new(
                &[false; 3],
                &walks,
                &[Transfer {
                    from: 1,
                    to: 1,
                    kind,
                }],
            )
        };
        for (changes, arrival) in [
            (changes(&walks), Some(hm(8, 10))), // 2 min: run 1
            (at_stop_1(TransferKind::AtLeast(180)), Some(hm(8, 20))), // 3 min: run 2
            (at_stop_1(TransferKind::Forbidden), None),
        ] {
            let scan = earliest_arrival(&connections, 3, 3, &changes, &[(0, hm(8, 0))]);
            assert_eq!(Some(scan.arrival[2]).filter(|&a| a != NEVER), arrival);
            let result = profiles(&by_arrival(&connections), 3, 3, &changes, &[(0, 0)]);
            let best = result
                .best(&[(2, 0)], hm(8, 0), 3600)
                .map(|b| b.departure + b.time);
            assert_eq!(
                best, arrival,
                "profile: departure + time = arrival after 08:00"
            );
        }
    }

    #[test]
    fn a_short_walk_still_takes_a_change() {
        let connections = network();
        let mut walks = walks();
        walks[1] = vec![(4, 60)];
        let scan = earliest_arrival(&connections, 5, 5, &changes(&walks), &[(0, hm(7, 58))]);
        assert_eq!(scan.ready[4], hm(8, 6), "08:04 + 2 min, not + 1 min");
        assert_eq!(scan.arrival[3], hm(8, 11));
    }

    #[test]
    fn too_late_for_the_first_vehicle() {
        let connections = network();
        let scan = earliest_arrival(&connections, 5, 5, &changes(&walks()), &[(0, hm(8, 1))]);
        assert_eq!(scan.arrival[1], NEVER);
        assert_eq!(scan.journey(&connections, 3, hm(8, 0)), None);
    }

    #[test]
    fn boarding_and_getting_off_forbidden() {
        let mut connections = network();
        connections[0].alighting = false; // run 0 does not let anyone off at stop 1
        let scan = earliest_arrival(&connections, 5, 5, &changes(&walks()), &[(0, hm(7, 58))]);
        assert_eq!(scan.arrival[1], NEVER);
        assert_eq!(scan.arrival[2], hm(8, 9), "still riding through stop 1");
        assert_eq!(scan.arrival[3], NEVER);

        let mut connections = network();
        connections[5].boarding = false; // run 4 does not take anyone at stop 4
        let scan = earliest_arrival(&connections, 5, 5, &changes(&walks()), &[(4, hm(8, 0))]);
        assert_eq!(scan.arrival[3], hm(8, 12), "run 3 instead");
    }

    #[test]
    fn several_ways_from_the_origin() {
        let connections = network();
        // Stop 4 reached on foot too: run 3 (08:06) is caught, but run 4 still arrives first.
        let scan = earliest_arrival(
            &connections,
            5,
            5,
            &changes(&walks()),
            &[(0, hm(7, 58)), (4, hm(8, 5))],
        );
        assert_eq!(scan.arrival[3], hm(8, 11));
        let steps = scan.journey(&connections, 3, hm(8, 0)).unwrap();
        assert_eq!(steps.len(), 2, "on foot to stop 4, then run 4: {steps:?}");
    }

    #[test]
    fn profile_pairs() {
        // Run 0: 0 → 1 (08:00–08:04); stop 1 is 1 min on foot from stop 2, counted 2 min. Run 1
        // leaves 2 at 08:05 (missed), run 2 at 08:06, both to 3; run 3 reaches 3 at the same time
        // as run 2, from stop 4, 1 min on foot from the origin, leaving later.
        let connections = vec![
            hop(0, 1, hm(8, 0), hm(8, 4), 0),
            hop(2, 3, hm(8, 5), hm(8, 10), 1),
            hop(2, 3, hm(8, 6), hm(8, 12), 2),
            hop(4, 3, hm(8, 8), hm(8, 12), 3),
        ];
        let walks = vec![vec![], vec![(2, 60)], vec![(1, 60)], vec![], vec![]];
        let result = profiles(
            &by_arrival(&connections),
            4,
            5,
            &changes(&walks),
            &[(0, 120), (4, 60)],
        );
        assert_eq!(result.pairs[1], [(hm(7, 58), hm(8, 4))]);
        // Run 2 gives (07:58, 08:12), replaced by run 3's (08:07, 08:12).
        assert_eq!(result.pairs[3], [(hm(8, 7), hm(8, 12))]);
        // Meeting at 08:15, 3 min on foot from stop 3: arriving 08:15, 8 min.
        let best = result.best(&[(3, 180)], hm(8, 15), 600).unwrap();
        assert_eq!((best.time, best.departure, best.stop), (480, hm(8, 7), 3));
        // Meeting at 08:20: 5 min of waiting count, 13 min; too late for a meeting at 08:00.
        assert_eq!(result.best(&[(3, 180)], hm(8, 20), 600).unwrap().time, 780);
        assert_eq!(result.best(&[(3, 180)], hm(8, 0), 600), None);
    }

    /// A small pseudo-random generator (no dependency): the same sequence on every run.
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) % n as u64) as u32
        }
    }

    /// Random networks: the best time to each target from the profiles equals the best over
    /// every departure second of the window, each by a scan at a fixed departure.
    #[test]
    fn profiles_agree_with_scans_at_every_departure() {
        let mut rng = Lcg(42);
        let mut reached = 0;
        for _ in 0..30 {
            let stops = 12;
            let mut connections = Vec::new();
            let runs = 25;
            for run in 0..runs {
                let mut stop = rng.below(stops);
                let mut time = hm(17, 0) + rng.below(100 * 60) as Time;
                for _ in 0..2 + rng.below(5) {
                    let next = (stop + 1 + rng.below(stops - 1)) % stops;
                    let departure = time;
                    let arrival = departure + 60 * rng.below(8) as Time;
                    let mut c = hop(stop, next, departure, arrival, run);
                    c.boarding = rng.below(10) > 0;
                    c.alighting = rng.below(10) > 0;
                    connections.push(c);
                    stop = next;
                    time = arrival + 60 * rng.below(2) as Time;
                }
            }
            connections.sort_by_key(|c| (c.departure, c.arrival));
            let mut walks = vec![Vec::new(); stops as usize];
            for _ in 0..8 {
                let (a, b) = (rng.below(stops), rng.below(stops));
                let seconds = 30 + rng.below(400);
                if a != b && !walks[a as usize].iter().any(|w: &(u32, u32)| w.0 == b) {
                    walks[a as usize].push((b, seconds));
                    walks[b as usize].push((a, seconds));
                }
            }
            // Some rows of a `transfers.txt`: times at a stop or between two (one way), and
            // forbidden changes, over the walks.
            let mut transfers = Vec::new();
            for _ in 0..6 {
                let (from, to) = (rng.below(stops), rng.below(stops));
                let kind = match rng.below(3) {
                    0 => TransferKind::Forbidden,
                    _ => TransferKind::AtLeast(60 * rng.below(6) as Time),
                };
                transfers.push(Transfer { from, to, kind });
            }
            for _ in 0..4 {
                let stop = rng.below(stops);
                let kind = match rng.below(4) {
                    0 => TransferKind::Forbidden,
                    _ => TransferKind::AtLeast(60 * rng.below(6) as Time),
                };
                transfers.push(Transfer {
                    from: stop,
                    to: stop,
                    kind,
                });
            }
            let changes = Changes::new(&vec![false; stops as usize], &walks, &transfers);
            let access: Vec<(u32, u32)> = (0..3)
                .map(|_| (rng.below(stops), 60 * rng.below(10)))
                .collect();
            let mut access_dedup: Vec<(u32, u32)> = Vec::new();
            for &(s, t) in &access {
                if !access_dedup.iter().any(|&(x, _)| x == s) {
                    access_dedup.push((s, t));
                }
            }
            let targets: Vec<Vec<(u32, u32)>> = (0..4)
                .map(|_| {
                    vec![
                        (rng.below(stops), 60 * rng.below(5)),
                        (rng.below(stops), 60 * rng.below(5)),
                    ]
                })
                .collect();
            let (meeting, tolerance) = (hm(18, 30), 600);

            let profiles = profiles(
                &by_arrival(&connections),
                runs as usize,
                stops as usize,
                &changes,
                &access_dedup,
            );
            let mut brute: Vec<Option<Time>> = vec![None; targets.len()];
            for departure in hm(16, 0)..=meeting + tolerance {
                let ready: Vec<(u32, Time)> = access_dedup
                    .iter()
                    .map(|&(s, t)| (s, departure + t as Time))
                    .collect();
                let scan = earliest_arrival(
                    &connections,
                    runs as usize,
                    stops as usize,
                    &changes,
                    &ready,
                );
                for (t, egress) in targets.iter().enumerate() {
                    for &(stop, walk) in egress {
                        let arrival = scan.arrival[stop as usize];
                        if arrival == NEVER || arrival + walk as Time > meeting + tolerance {
                            continue;
                        }
                        let time = (arrival + walk as Time).max(meeting) - departure;
                        if brute[t].is_none_or(|b| time < b) {
                            brute[t] = Some(time);
                        }
                    }
                }
            }
            // The same pass for a group: the first participant as above, two others.
            let others: Vec<Vec<(u32, u32)>> = (0..2)
                .map(|_| vec![(rng.below(stops), 60 * rng.below(10))])
                .collect();
            let mut accesses = vec![access_dedup.clone()];
            accesses.extend(others.iter().cloned());
            let group = profiles_of_group(
                &by_arrival(&connections),
                runs as usize,
                stops as usize,
                &changes,
                &accesses,
            );
            for (p, access) in accesses.iter().enumerate() {
                let alone = super::profiles(
                    &by_arrival(&connections),
                    runs as usize,
                    stops as usize,
                    &changes,
                    access,
                );
                assert_eq!(group[p].pairs, alone.pairs, "participant {p}");
            }
            for (t, egress) in targets.iter().enumerate() {
                let fast = profiles.best(egress, meeting, tolerance).map(|b| b.time);
                assert_eq!(fast, brute[t], "target {t}");
                reached += fast.is_some() as u32;
            }
        }
        assert!(
            reached > 40,
            "only {reached} of 120 targets reached: the test says little"
        );
    }
}
