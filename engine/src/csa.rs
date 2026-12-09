//! Connection Scan (Dibbelt, Pajor, Strasser, Wagner, 2013): the earliest arrival at every stop
//! when leaving at a given time, by one pass over the connections sorted by departure.
//!
//! A connection can be taken when its vehicle has already been boarded, or when one is ready at
//! its stop by its departure. Ready means: arrived on foot from the origin, arrived by another
//! vehicle at that stop at least `CHANGE` before, or arrived by a vehicle at a stop within a walk
//! (at most one walk between two vehicles; its time is the change). Taking a connection improves
//! the arrival at its next stop, then readiness there and at the stops within a walk.

use crate::gtfs::{Connection, Time};

/// Time to change vehicles at the same stop: 2 min, as MOTIS's `default_transfer_time`
/// (decided by the user 2026-12-09).
pub const CHANGE: Time = 120;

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
            result.improve(next, c.to, c.arrival + seconds as Time);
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
}
