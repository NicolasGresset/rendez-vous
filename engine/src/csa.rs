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
//! the walk counting at least `CHANGE` (at most one walk between two vehicles). Taking a
//! connection improves the arrival at its next stop, then readiness there and at the stops
//! within a walk.

use crate::gtfs::{Connection, Time};

/// Time to change vehicles at the same stop: 2 min, as MOTIS's `default_transfer_time`
/// (decided by the user 2026-12-09).
pub const CHANGE: Time = 120;

/// The time a change on foot takes: the walk, but at least `CHANGE` (decided by the user
/// 2026-12-09: a walk of 1 min between the metro A and B at Jean Jaurès is not a change of 1 min).
fn change_on_foot(seconds: u32) -> Time {
    (seconds as Time).max(CHANGE)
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
/// over `stops` stops. `walks[s]` lists the stops within a walk of stop `s` and its time in
/// seconds; `access` the stops reached on foot from the origin, with the time one is there.
pub fn earliest_arrival(
    connections: &[Connection],
    runs: usize,
    stops: usize,
    walks: &[Vec<(u32, u32)>],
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
        result.improve(c.to, c.to, c.arrival + CHANGE);
        for &(next, seconds) in &walks[c.to as usize] {
            result.improve(next, c.to, c.arrival + change_on_foot(seconds));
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

/// Scans `connections` sorted by arrival (`by_arrival`). For each connection, the latest
/// departure from the origin that catches it: walking straight to its stop (`access`: stops and
/// seconds on foot, leaving just in time), staying in its vehicle, or a trip already known to its
/// stop (or to a stop within a walk) that arrives early enough to change. Since the scan goes by
/// increasing arrival, a stop's pairs only grow at their end.
pub fn profiles(
    connections: &[Connection],
    runs: usize,
    stops: usize,
    walks: &[Vec<(u32, u32)>],
    access: &[(u32, u32)],
) -> Profiles {
    const NO: Time = Time::MIN;
    let mut on_foot = vec![None; stops];
    for &(stop, seconds) in access {
        on_foot[stop as usize] = Some(seconds as Time);
    }
    let mut pairs: Vec<Vec<(Time, Time)>> = vec![Vec::new(); stops];
    // The latest departure from the origin at which one is in each run so far.
    let mut in_run = vec![NO; runs];
    let latest = |pairs: &[(Time, Time)], by: Time| -> Time {
        let i = pairs.partition_point(|&(_, arrival)| arrival <= by);
        if i == 0 {
            NO
        } else {
            pairs[i - 1].0
        }
    };
    for c in connections {
        let mut departure = in_run[c.run as usize];
        if c.boarding {
            if let Some(seconds) = on_foot[c.from as usize] {
                departure = departure.max(c.departure - seconds);
            }
            departure = departure.max(latest(&pairs[c.from as usize], c.departure - CHANGE));
            for &(other, seconds) in &walks[c.from as usize] {
                let by = c.departure - change_on_foot(seconds);
                departure = departure.max(latest(&pairs[other as usize], by));
            }
        }
        if departure == NO {
            continue;
        }
        in_run[c.run as usize] = departure;
        if !c.alighting {
            continue;
        }
        let list = &mut pairs[c.to as usize];
        match list.last() {
            Some(&(last_departure, _)) if last_departure >= departure => {} // no better
            Some(&(_, last_arrival)) if last_arrival == c.arrival => {
                *list.last_mut().unwrap() = (departure, c.arrival)
            }
            _ => list.push((departure, c.arrival)),
        }
    }
    Profiles { pairs }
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

    fn walks() -> Vec<Vec<(u32, u32)>> {
        vec![vec![], vec![(4, 180)], vec![], vec![], vec![(1, 180)]]
    }

    #[test]
    fn riding_and_changing() {
        let connections = network();
        let scan = earliest_arrival(&connections, 5, 5, &walks(), &[(0, hm(7, 58))]);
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
    fn a_short_walk_still_takes_a_change() {
        let connections = network();
        let mut walks = walks();
        walks[1] = vec![(4, 60)];
        let scan = earliest_arrival(&connections, 5, 5, &walks, &[(0, hm(7, 58))]);
        assert_eq!(scan.ready[4], hm(8, 6), "08:04 + 2 min, not + 1 min");
        assert_eq!(scan.arrival[3], hm(8, 11));
    }

    #[test]
    fn too_late_for_the_first_vehicle() {
        let connections = network();
        let scan = earliest_arrival(&connections, 5, 5, &walks(), &[(0, hm(8, 1))]);
        assert_eq!(scan.arrival[1], NEVER);
        assert_eq!(scan.journey(&connections, 3, hm(8, 0)), None);
    }

    #[test]
    fn boarding_and_getting_off_forbidden() {
        let mut connections = network();
        connections[0].alighting = false; // run 0 does not let anyone off at stop 1
        let scan = earliest_arrival(&connections, 5, 5, &walks(), &[(0, hm(7, 58))]);
        assert_eq!(scan.arrival[1], NEVER);
        assert_eq!(scan.arrival[2], hm(8, 9), "still riding through stop 1");
        assert_eq!(scan.arrival[3], NEVER);

        let mut connections = network();
        connections[5].boarding = false; // run 4 does not take anyone at stop 4
        let scan = earliest_arrival(&connections, 5, 5, &walks(), &[(4, hm(8, 0))]);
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
            &walks(),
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
            &walks,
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
                &walks,
                &access_dedup,
            );
            let mut brute: Vec<Option<Time>> = vec![None; targets.len()];
            for departure in hm(16, 0)..=meeting + tolerance {
                let ready: Vec<(u32, Time)> = access_dedup
                    .iter()
                    .map(|&(s, t)| (s, departure + t as Time))
                    .collect();
                let scan =
                    earliest_arrival(&connections, runs as usize, stops as usize, &walks, &ready);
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
