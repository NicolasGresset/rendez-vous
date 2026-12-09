# The home-made engine: the problem it solves

Working notes for the engine decided on 2026-12-09 (`docs/architecture.md` § A home-made engine, in Rust). The algorithm
is not chosen yet: this file states the problem, its sizes and the bounds, so that each method read about can be judged
on the same grid. First scope: walking and transit; bike, car and street paths stay with MOTIS.

## What is computed

A request gives a meeting time T (quarter hours), the late tolerance τ = 10 min, k ≤ 10 origins o₁…oₖ (any points, each
with modes ⊆ {walk, transit}) and a target set C indexed beforehand (bars, cafés, restaurants or stations). The engine
answers, for each participant i and each target c:

> d(i, c) = min over the trips J from oᵢ to c with arr(J) ≤ T + τ of max(arr(J), T) − dep(J)

A trip is a walk to a stop, transit legs with walks between stops, a walk to the target; or a direct walk (unbounded with
the walk mode, at most 15 min with transit alone, as today). Arriving before T: the latest departure; between T and T + τ:
the shortest trip. The departure is free (the participant leaves home when needed).

The middleware keeps the rest (équitable score, 3 proposals 500 m apart, zones); the engine then rebuilds the legs of the
~15 pairs shown.

## Sizes (Tisséo, Tuesday 2026-12-15, feed of 2026-12-08, measured 2026-12-09)

| | |
|---|---|
| Stops | 3,890 (3,820 served that day); 9,855 rows in `transfers.txt` |
| Trips | 12,644 |
| Connections (a stop to the next of a trip) | 270,439 a day; 47,180 departing from 17:00 and arriving by 19:10 |
| Targets | bars 316, cafés 257, restaurants 1,456, stations 1,779 (3,808) |
| Walking graph | ~199,000 nodes, ~268,000 edges (every OSM highway of the Tisséo box, measured 2026-10-28) |

## Bounds (stated by the user 2026-12-09; starting values, to measure)

| | Engine | MOTIS today |
|---|---|---|
| Longest trip | 90 min (window [T − 90 min, T + τ]) | the estimate leaves 60 min before T; `/plan` unbounded |
| Walk from the origin to the first stop, from the last stop to the target | 15 min each | MOTIS's default (believed 15 min, to check) |
| Walk between two stops | 10 min, any pair of stops (not only `transfers.txt`) | `max_footpath_length: 15`, from OSM |
| Precomputation (nightly) | 30 min, 8 GB of RAM | |
| Memory held while serving | ~1 GB to start with, more if a precomputation earns it | MOTIS ~350 MB |
| One request, server side | 100 ms | 1.2 s (bars) to 4.5 s (stations), median |

The user walks fast: 15 min reach almost anywhere from the network. The walks between stops are shorter than MOTIS's
(10 min against 15): to measure on the evaluation groups before keeping them. Memory: what is precomputed is shared by every
request, only each request's working memory (a few MB) grows with the requests at once.

## Agreement with MOTIS

Transit answers depend on the algorithm and its parameters (walking speed, minimum change time, which walks between stops
exist), so a different trip is not a worse one: it is partly a matter of quality of experience (the user's example: Empalot
to Saint-Cyprien, metro B to Carmes, a walk to Esquirol, metro A, rather than changing at Jean Jaurès). Criterion: the same
proposals as the service on the 10 evaluation groups × 3 configurations and the 30 groups of `kesako`, and times within
1 min of the oracle for most pairs; each larger gap explained (a feasible trip found faster under our walking speed is
acceptable, a slower one is investigated). The Empalot example becomes a test case.

## Precomputation against work per request

Every choice is weighed on this axis: what is computed once (time, disk, memory held while serving) against what each
request redoes.

| | Once | Each request |
|---|---|---|
| Static walks (target → nearby stops, stop → stop within 10 min) | small: a bounded Dijkstra per target and per stop | read |
| (a) Profile search forward from each participant over the window | nothing more | k scans of ~47,000 connections, then a lookup per target |
| (b) A table stop × target for each T | one backward search per target and per quarter hour (3,808 × 96 for a day) | per participant, its ~20 stops near the origin × the targets: a few hundred thousand additions |
| (c) Profiles stop × target over the whole day (Czioska et al.) | one backward profile search per target | a binary search per pair |

(b) rests on a property of this problem: the departure being free and T fixed, the value from a stop s to a target c,
v(s, c, T) = min over trips from s of max(arr, T) − dep(s), is a single number, so d(i, c) = min over the stops s near oᵢ of
walk(oᵢ, s) + v(s, c, T). In whole minutes (≤ 100) it fits a byte: 3,820 × 3,808 ≈ 14.5 MB per T, ~1.4 GB for the 96
quarter hours of one day (estimates, not measured). Dates sharing the same active trips share their tables; only the days to
come need them. (c) is the same idea without fixing T, at the cost of a list of pairs per entry (GB, `algorithm.md`).

Proposed order: (a) first, simplest, and the reference that validates the others; (b) only if (a) misses 100 ms.

## Open

- Walking speed (and minimum change time), a quality-of-experience choice to state.
## The code (`engine/`)

- `src/gtfs.rs`: loads an unzipped feed (stops where vehicles stop, trips, stop times, calendars with their exceptions);
  `Feed::connections(date, from, to)` lists the connections of a window sorted by departure, times counted from the
  date's midnight, trips of the day before included (they run past midnight: 107 runs on a Tuesday), each with its run
  (a trip on one service day) and whether boarding and getting off are allowed. `src/date.rs`: dates without a dependency.
- Measured 2026-12-09 on the PC (feed of 2026-12-08, Tuesday 2026-12-15): loaded in 0.5 s; the day's 270,422 connections
  listed in 27 ms, the 47,180 of 17:00–19:10 in 7 ms (the counts checked against a separate Python count).
- One dependency, `csv` (GTFS fields may be quoted). The feed is read unzipped: unzipping is the import's job.

## Decided

- No ULTRA (Baum et al.: shortcuts that make walks of any length between stops usable by RAPTOR or CSA): with walks capped
  at 10 min the walks between stops are few (a bounded Dijkstra per stop). It would matter if walks, or bike, between stops
  were unbounded (2026-12-09).
- The code lives in `engine/` in this repository, to move if it grows (2026-12-09).
