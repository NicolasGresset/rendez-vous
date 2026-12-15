# The home-made engine: the problem it solves

Working notes for the engine decided on 2026-12-09 (`docs/architecture.md` § A home-made engine, in Rust). The algorithm
is not chosen yet: this file states the problem, its sizes and the bounds, so that each method read about can be judged
on the same grid. First scope: walking and transit; then the bike and the car (2026-12-13, § Cycling, § Driving) and the street paths
(§ Street paths): since 2026-12-13 the service no longer calls MOTIS, kept as an oracle for the measures.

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
- Realism of driving (stated by the user 2026-12-14, a subject of its own, to take up according to the feedback): speed limits
  without traffic lights, turns nor traffic make car times optimistic, which moves the proposals away from drivers (the score
  weighs the longest trip); with a model of real-time traffic. Seen while measuring the snapping: a `primary` without
  `maxspeed` counts 80 km/h, even in town.
## The code (`engine/`)

- Two programs on one library (split 2026-12-15): `engine` (`src/main.rs`: `serve`, `update`, `health`), the
  only one in the image, with its HTTP server in `src/server.rs` and what asks a running service in `src/client.rs`; and
  `measure` (`src/bin/measure/`: `stats`, `walks`, `route`, `profile`, `oracle`, `bench`, `zone-walks`), the measures on real data, for
  development (`cargo run --release --bin measure -- …`; `cargo run` alone runs `engine`).
- `src/gtfs.rs`: loads unzipped feeds (stops where vehicles stop, trips, stop times, calendars with their exceptions;
  several feeds since 2026-12-14, § Regional trains);
  `Feed::connections(date, from, to)` lists the connections of a window sorted by departure, times counted from the
  date's midnight, trips of the day before included (they run past midnight: 107 runs on a Tuesday), each with its run
  (a trip on one service day) and whether boarding and getting off are allowed. `src/date.rs`: dates without a dependency.
- Measured 2026-12-09 on the PC (feed of 2026-12-08, Tuesday 2026-12-15): loaded in 0.5 s; the day's 270,422 connections
  listed in 27 ms, the 47,180 of 17:00–19:10 in 7 ms (the counts checked against a separate Python count).
- `src/osm.rs`, `src/walk.rs` (decided by the user 2026-12-09): the walking graph read from the OSM extract with the crate
  `osmpbf` (two passes: the walkable ways, then the coordinates of their nodes). Walkable: any `highway` but motorways,
  trunk roads (and their links), roads under construction or proposed, abandoned, raceways, bus-only ways and escape
  lanes, unless `foot=yes` / `designated` / `permissive`; never with `foot=no` / `private` / `use_sidepath`, nor
  `access=no` / `private` without such a `foot`. One-way streets are walked both ways. Only the largest connected part is
  kept. Speed **5 km/h**. A point (stop, place, later a participant) is placed on the **closest point of the closest
  segment** (within 500 m), the straight line to it walked too. A bounded Dijkstra from such a point (distances in whole
  millimetres) gives the walks within reach; only the points within reach as the crow flies are looked at.
  `src/places.rs`: the candidate places of `data/pois-toulouse.json` (those with an `id`), read with `serde_json`;
  `measure zone-walks <osm> <places.json> <seconds>` gives the walks of at most that long between them, as JSON, for the
  article's figures (`scripts/zones-steps.js`; 2026-12-14: 3.1 s for the 3,808 places at 300 s, OSM read included).
- Measured 2026-12-09 on the PC (`measure walks ~/motis/toulouse.osm.pbf <gtfs> data/pois-toulouse.json`, 5.6 s in all,
  150 MB at most): OSM read in 3.0 s, 920,313 points and 1,001,887 segments, 907,139 nodes and 989,670 segments kept in the
  largest part (every OSM node of a way was then a node of the graph; reduced to its intersections on 2026-12-14,
  § The graph reduced to intersections); all 3,890 stops placed (to the street: median 3 m, max 34 m) and all 3,808 places (median 4 m, max 120 m);
  **walks between stops within 10 min: 59,834 pairs** (median 14 per stop, 8 stops with none) in 0.5 s; **places to stops
  within 15 min: 163,512 pairs** (median 37 per place) in 1.4 s; places without any stop within 15 min: 3 bars of 241, 2
  beer gardens of 11, 3 cafés of 257, 38 restaurants of 1,456. Metro B at Carmes to metro A at Esquirol (the user's
  example): 388 to 414 m, 4 min 40 s to 5 min, between the stops' positions in the GTFS (at street level: going down to
  the platforms is not counted).
- `src/csa.rs` (CSA chosen by the user 2026-12-09, step 1 of 3: fixed departure, then the profile for one participant,
  then one scan shared by the k participants; rRAPTOR kept in reserve, should the number of changes become a criterion or
  MOTIS's choices need matching): earliest arrival at every stop leaving at a given time, one pass over the connections
  sorted by departure, the steps rebuilt from pointers. **2 min to change at the same stop** (as MOTIS's
  `default_transfer_time`, decided by the user 2026-12-09); one walk between two vehicles, **counted at least 2 min**
  (decided by the user 2026-12-09: metro B to A at Jean Jaurès is 1 min 11 s on foot between the stops' surface positions). The sort of the
  connections is stable: 76,490 hops of Tisséo's feed (two stops within the same minute) share their trip's key and must
  keep its order. `measure route <osm> <gtfs> <date> <HH:MM> <lat,lon> <lat,lon>` prints the trip.
- Measured 2026-12-09, Empalot to Saint-Cyprien – République, Tuesday 2026-12-15: a scan of ~55,000 connections (4 h)
  takes **0.35 ms** (listing them 7 ms, the walks from and to the two points 2.5 ms). Leaving 18:00: B to Palais de Justice,
  bus 66, 18:13; 18:03: **B to Carmes, a walk to Esquirol, A** (the user's route), 18:17; 18:07: B, change at Jean
  Jaurès, A, 18:21. Not compared with MOTIS yet.
- Step 2 (2026-12-09), `csa::profiles`: for one participant, every (departure from the origin, arrival at a stop) worth
  keeping, by one pass over the window's connections sorted by arrival (the mirror of the article's profile scan, which goes
  from every stop toward one destination): for each connection, the latest departure that catches it (on foot from the
  origin, leaving just in time; staying in its vehicle; or a trip known at its stop or a stop within a walk, early enough to
  change); a stop's pairs only grow at their end. Then `Profiles::best` per target: the least `max(arrival, T) − departure`
  arriving by T + 10 min, over the stops within 15 min on foot of the target; a direct walk of at most 15 min also counts.
  A trip is shown by a scan at a fixed departure, the one found (no pointers kept in the profile). Window: the connections
  leaving from T − 90 min and arriving by T + 10 min. Checked against brute force: on 30 random networks, the same best
  time for each target as scans at every departure second of the window. `measure profile <osm> <gtfs> <places.json>
  <date> <HH:MM> <lat,lon> [category]`.
- Measured 2026-12-09 (PC, Tuesday 2026-12-15), one participant, per request: from Empalot, meeting 19:00: walks 2.3 ms,
  36,271 connections listed 5.9 ms and sorted by arrival 0.9 ms (both the same for every participant of a request, and
  cacheable per date and meeting time), **profile scan 4.4 ms** (22,184 pairs kept), best time to all 3,808 places
  2.5 ms; 3,736 places reached. Meeting 21:30, from Blagnac or Saint-Orens: scan 1.4–1.6 ms. So ~9 ms per participant
  plus ~7 ms per request before any sharing between participants (step 3).
- **Compared with MOTIS** (2026-12-09), `measure oracle <osm> <gtfs> <places.json> <groups.json> ~/motis/kesako/eval
  20261215 19:00`: the 30 groups of 3 of `scripts/eval/kesako.js` (`drawGroups` written as JSON), each person to the 316
  bars, beside the oracle's MOTIS times (same feed of 2026-12-08, same OSM extract; transit = `/plan` arriving by 19:10,
  best of 5 itineraries, at least one vehicle; walk = MOTIS's street times); 28,440 pairs in 12.6 s.
  - Walking: ours / MOTIS 0.85 in median (0.82–0.87 from the 10th to the 90th percentile) at 5 km/h, **0.99 at 1.2 m/s**:
    MOTIS walks at ~1.2 m/s (4.3 km/h), and the distances agree within a few per cent.
  - Transit at 5 km/h, before `transfers.txt`: both reach 26,910 pairs (only ours 604, only MOTIS 462); ours − MOTIS:
    median −2.7 min, 32 % within 2 min, 84 % within 5 min, 97 % within 10 min; ours slower by more than 2 min in 0.8 %.
    At 1.2 m/s: median −1.3 min, 67 % within 2 min, 93 % within 5 min. MOTIS's times are whole minutes, and the best of
    its 5 itineraries is not always the best trip.
  - Largest gaps (±20 to 33 min), looked at by hand with a local MOTIS: ours faster: a trip MOTIS does not find at all,
    even asked forward from our departure (bus 83, then 382 m on foot from Jardins de la Marcaissonne to Malepère, bus 80;
    that walk is not in `transfers.txt`). Ours slower: metro A arriving at Arènes 18:42, tram T1 leaving 18:46; our walk
    between the two stops is 3 min 20 s, Tisséo's `transfers.txt` says 3 min, which MOTIS uses.
  - Tisséo's `transfers.txt` (9,855 rows): a minimum time for a change (median 3 min, up to 25 min), 3,839 of them at the
    same stop (often 3 min, not our 2), 75 changes forbidden. **Used since** (decided by the user 2026-12-09: the
    operator's data, supposed more precise, first; our walks, at least 2 min, where it says nothing): `csa::Changes`
    (a time per stop, or none when forbidden; changes on foot with a direction, since a row goes one way).
  - With `transfers.txt` (5 km/h): within 2 min of MOTIS 41 % (32 % before), within 5 min 90 % (84 %), within 10 min
    98.4 % (97 %); median −2.2 min; ours slower by more than 2 min 1.6 % (0.8 %: 3 min to change at many stops, not 2).
    The Arènes pair: 56.6 min, MOTIS 58.
- Step 3 (2026-12-09), `csa::profiles_of_group`: the profiles of k participants in one pass, each connection read once
  and looked at for every participant, their labels side by side (`stop * k + p`), a stop skipped while no one has reached
  it. The same pairs as k passes alone (checked on the random networks). `measure bench <osm> <gtfs> <places.json>
  <groups.json> <date> <HH:MM> <category> <k>` (the 90 people of the kesako groups, k at a time), PC, Tuesday 2026-12-15,
  medians per request of 10 people:

  | | walks to stops | k passes alone | one pass | best times | request | window (once) |
  |---|---|---|---|---|---|---|
  | bars (241), 19:00 | 11.7 ms | 43.2 ms | **29.1 ms** | 2.3 ms | **43 ms** | 8.1 ms, 36,271 connections |
  | bus stops (1,742), 19:00 | 11.5 | 44.1 | 30.1 | 7.7 | 49 | 8.0 |
  | restaurants (1,456), 08:30 | 11.3 | 46.0 | 30.2 | 10.1 | 52 | 7.4, 35,775 |
  | bars, 22:00 | 11.7 | 12.8 | 7.4 | 1.6 | 21 | 6.1, 11,651 |

  So the 100 ms of a request are met for 10 people on foot and transit, the window (connections listed and sorted by
  arrival) aside, which is the same for every request at the same date and meeting time. With 3 people, bars at 19:00:
  15.5 ms (one pass 10.6 ms, alone 13.4). Left to gain if needed: the walks to stops (a Dijkstra on every OSM node;
  done 2026-12-14, the graph reduced to its intersections), keeping the window from one request to the next (done
  2026-12-14, § The day's connections kept).
- Dependencies: `csv` (GTFS fields may be quoted), `osmpbf`, `serde_json`, `tiny_http` (the HTTP server), `sha2` (the places
  file's version, as the middleware computes it); 47 crates in all with what they need (protobuf, rayon, flate2…). The
  feed is read unzipped: unzipping is the import's job (`engine update` since 2026-12-15, § The update of the timetables).
- Added 2026-12-15: `toml` (the city's file); for `engine update`, `ureq` (HTTPS), `zip`, `flate2` (already there for
  `osmpbf`) and `unicode-normalization` (accents).

## The update of the data (2026-12-15)

`engine update <city.toml> <data-folder> [--places] [--force]`, or `--every <12h|3d>` (`src/update.rs`, its downloads and notifications in
`src/fetch.rs`; what was decided and why: `docs/architecture.md` § Other cities and self-hosting). In order:

1. Each feed is downloaded (3 tries, 2 GB at most), and the 8 files the engine reads are extracted, their CRC checked. A
   zip with the SHA-256 of the one served (`manifest.json` of the version) is not extracted again.
2. It is loaded and compared with the one served (`refusals`): at least 14 days ahead; on each of the next 10 days, every
   mode there was and at least 20 % of the trips. A feed after the first is compared once cut to the network's area.
3. The first feed missing or refused: the update fails, nothing changes. Another: the one served is kept, with a warning.
4. The streets and places are made again (below) if those served are 30 days old, if the city's area, extract or stations
   changed, or if asked (`--places`); else the served ones join. Failing, or with less than 80 % of the places of a type or
   of the streets: those served are kept, with a warning, and the next update tries again. Nothing new at all: done, a
   success all the same. Otherwise the whole engine is loaded on the result.
5. The folder becomes `versions/<UTC date and time>`, `current` points to it, and the versions before the one replaced go.

Files that do not change are hard links from one version to the next: they take room once. `--every` runs each update in
a process of its own, when the last success (`last-success`) is old enough; a failure is tried again after 6 h. The
exit code is 1 on a failure, 0 with warnings (told to `NOTIFY_URL` as a failure would be).

Measured on the PC (Tisséo and SNCF): 8.7 s with a new version, 435 MB at most; 5.0 s when nothing is new; the download of
the region's extract aside (10 min, Geofabrik giving ~600 KB/s), 24 s more to make the streets and places, plus the calls
for the addresses; 490 MB at most.

### The streets and places

`src/build/`, from the region's OpenStreetMap extract and the network's new timetable (rules and fields: `docs/pipeline.md` § 6):

- `extract.rs`: three passes over the region's file, which stays on the disk: the nodes of the area and the relations; the
  ways with a node there; the positions of their nodes. The ways with a `highway` tag, whole and with all their tags, go to
  the version's `osm.pbf`, written by `pbf.rs` (the crate `osmpbf` only reads): the rules of walking, cycling and driving
  stay applied at the load, so another version of the engine reads the same file. Midi-Pyrénées in 18 to 20 s.
- `mod.rs`: the named features with a category (`categories.rs`), duplicates merged; the stations (`stations.rs`); the
  addresses (`addresses.rs`); the file. `text.rs`: names compared, French addresses tidied.
- `zones.rs`: the same zones as before from a quicker method: the pairs of groups that may join are kept sorted and
  updated at each merge (the longest walk of two groups joined, to a third, is the longer of the two), instead of all
  looked at again.

Checked against the former scripts (Node and osmium) on the same inputs (the extract of 2026-10-28, the timetable of 30 October,
the IGN's answers recorded): `places.json` **identical byte for byte** (17,383 places, 780 zones), once these differences,
wanted, made in the scripts too:

- names sorted without accents nor capitals rather than in French alphabetical order, which needs a big library: 1,800
  places change rank, no zone changes;
- a building in several parts is at the mean of all of them, not of the first: 12 places move by a few metres;
- `5 bis Rue X` no longer becomes `5 Bis Rue X`: 129 addresses, a defect of the script;
- positions averaged on whole numbers: 2 places move by a metre.

The service's answers are the same with the new `osm.pbf` and with osmium's extract: 120 questions drawn at random,
identical byte for byte. It is lighter (10 MB, 77 before, which had the buildings too) and the engine starts in 2.5 s
instead of 4.6. Lyon, with a file for it and nothing else changed: the 1,150 zones of the experiment of the same day, 2,766
stations (its bus stops have no parent station: grouped by name within 300 m), 85 s with its extract downloaded already.

## Cycling (decided by the user 2026-12-13)

MOTIS spent most of its CPU on bike and car times once the engine took walk and transit (`docs/architecture.md` § Load
test with the engine): the bike first, the closest to walking.

- **Ways** (`osm::cyclable`): any `highway` but motorways, trunk roads, **stairs** (even with `bicycle=yes`), and the
  unbuilt or special ones; not where `bicycle=no` (or `private`, `use_sidepath`), nor where `access=no` or `motorroad=yes`
  unless `bicycle` allows it.
- **Speed**: 15 km/h, as MOTIS; **11 km/h among pedestrians** (footway, pedestrian street, path, bridleway, platform) unless
  `bicycle=yes`, `designated` or `permissive`, and where `bicycle=dismount` (stated by the user: ridden a little more
  slowly, not on foot); 11 km/h too off the graph (from a point to its street). No slope (MOTIS has none without
  elevation data; Toulouse is rather flat), no time to lock the bike.
- **One-way streets kept**, but not for contraflow lanes: `oneway:bicycle=no`, `cycleway…=opposite…`,
  `cycleway:…:oneway=no | -1`; `oneway:bicycle` wins over `oneway`; a roundabout is one-way.
- **The graph** (`bike.rs`, `walk::Graph::with_links`): the walking graph's structure made general, each segment with a
  cost each way or closed that way; costs in milliseconds (the walking graph keeps millimetres, unchanged). Its own
  largest strongly connected part (since the car, below; directions ignored before, which changed none of the bike's
  measures), its own grid to place points. Read with the walking ways in one pass over
  the file (`osm::read`).
- **Per request**: one Dijkstra per cyclist, 90 min at most (22.5 km: the whole area), from the cyclist forwards, run in
  the same parallel step as the walks; ~50 ms each on the PC. No contraction needed for now.
- **Measured** (PC, 6 threads, feed of 2026-12-08): start-up 4.0 → 4.5 s; memory at start 153 → 239 MB. Against MOTIS's
  bike times of the `kesako.js` oracle (30 groups x 3 people x 316 bars, 27,848 pairs both reach): ratio engine / MOTIS
  median 0.99 (p5 0.93, p95 1.02); 81 % within 1 min, 98 % within 3 min; the extremes on one remote bar ~90 min away
  (La Besalada, the engine up to 10 min faster: a road MOTIS avoids, most likely). 502 pairs only MOTIS reaches, 500 of
  them beyond the engine's 90 min. The service, bike configuration of the 30 groups, judged by MOTIS's times: gap 0.0 /
  0.1 / 1.5 min (median / mean / max), 24 groups of 30 the same bar, 70 ms a computation (120 ms with MOTIS's bike).
- MOTIS still draws the bike's street path (as the walk's): it may differ from the route timed.

## Driving (decided by the user 2026-12-13)

The car was MOTIS's last time computed for the service; with it in the engine, MOTIS only draws the street paths.

- **Ways** (`osm::drivable`): motorway, trunk, primary, secondary, tertiary (and their links), unclassified,
  residential, road, living street, service; a track only where allowed explicitly. Access read from the most precise
  key: `motorcar`, then `motor_vehicle`, `vehicle`, `access`; `no`, `private`, `agricultural`, `forestry` forbid (14,774
  ways are private or closed in the extract), `yes`, `permissive`, `designated`, `destination` allow.
- **Speed**: the way's `maxspeed` (24 % of the drivable ways have one; the first of a list, mph converted, France's
  `FR:urban` 50, `FR:rural` 80, `FR:motorway` 130, `FR:zone30` 30, `FR:zone20` and `FR:living_street` 20, `FR:walk` 6),
  else a default by kind (km/h): motorway 130, its links 90, trunk 110, its links 70, primary 80, secondary 70, their
  links 50, tertiary 50, unclassified, residential and road 30, living street, service and track 20. No traffic: a free
  flow, as MOTIS's.
- **One-way streets** with no exception; a roundabout and a motorway are one-way unless `oneway=no`. **Turn
  restrictions ignored** (914 in the extract, 652 `no_…`, 253 `only_…`, 14 through a way): the engine picks a bar, it is
  not a GPS (decided by the user, not measured).
- **Door to door**: from a point to its closest drivable street and from the street to the place, the straight line
  **at walking speed** (5 km/h, stated by the user), the 5 min of parking added by the middleware as before.
- **60 min at most** (`LONGEST_DRIVE`; stated by the user: nobody drives 90 min for a drink).
- **The graph** (`car.rs`): the bike's general graph, costs in milliseconds, its own grid. **Largest strongly connected
  part** (every node reaches every other following the directions, Kosaraju, `walk::largest_component`): with the
  largest weakly connected part, 114 places of the hypercentre (Capitole, Carmes) were out of reach by car for everyone,
  placed on one-way streets leaving the pedestrian area, which no car can enter. The walking graph is unchanged (both
  ways everywhere), the bike's measures too.
- **Measured** (PC, feed of 2026-12-08): start-up 4.6 s; memory at start 277 → 336 MB. Against MOTIS's car times of the
  evaluation oracle (`~/motis/eval`, 10 groups x 3,808 places, 132,199 pairs both reach, none that only MOTIS reaches,
  1,081 only the engine): ratio engine / MOTIS median 0.94 (p5 0.79, p95 1.08); 53 % within 1 min, 85 % within 3 min.
  By MOTIS's time: under 5 min 1.08 (the walk to the street at 5 km/h), 5–10 min 1.02, 10–20 min 0.93, 20–30 min 0.87,
  30–60 min 0.83: the engine is faster on fast roads (`maxspeed`, default speeds), the extremes 10 min faster on 30–40
  min trips. Neither models traffic; speeds kept as they are (decided by the user). A computation with a car participant: 86–99 ms (with MOTIS's car times
  0.16–0.26 s).

## Street paths (decided by the user 2026-12-13)

The paths drawn on the map, MOTIS's last part in the service (one `/plan` per participant and place shown).

- **The geometry is already in the graph**: a segment follows the OSM nodes of its way (since 2026-12-14 between two
  intersections, through the points of its pieces), so the path follows the streets' shapes, without a shapes file.
- **Each search remembers where it came from**: the Dijkstra records, for each node reached, the node it was reached
  from at the best cost (`Search::previous`, 4 bytes a node, kept with the distances by each thread and request). From
  the place's foot on its street, the path goes back node by node to the origin's, then is reversed; the straight lines
  from the points to their streets close it (on foot for the car: from the door to the road). `Graph::path` chooses the
  way as `Graph::distance` does (`Graph::best`), so **the path drawn is the trip timed**.
- **One search per participant and mode** for all the places shown (`Engine::paths`, in parallel), where MOTIS took
  one call per pair. One leg per trip (as MOTIS's), polyline precision 5 (about a metre), every node kept.
- **Stopped once its places are reached** (2026-12-14, after the load test, where the paths took 38 % of the engine's
  CPU): `Graph::walk_toward` runs the same Dijkstra but stops at the first node taken from the heap whose distance, plus
  the straight line to each place, is no less than the best way known to it (every way still to come passes through a
  node at least that far). Measured on the 120 questions of the load test, on the PC: the same 240 answers, a paths call
  2.5 times faster (mean 49 → 19 ms), its work 6 times smaller on foot, 3.4 by bike, 2.8 by car.
- **Not for the times toward every place** (measured the same day): stopping once every candidate of the type is reached
  would settle 95–100 % of the nodes on foot and by bike (candidates are everywhere within the 90 min), 78–82 % by car,
  and checking hundreds of targets at each step costs more than it saves. The way to faster times is a smaller graph
  (the intersections only, done the same day, below).
- **The walks of the transit trips** (to the first stop, between two lines, from the last stop) follow the streets too:
  one search per distinct starting point (`walks_on_streets`), 15 min at most; a walk the graph cannot draw stays
  straight (a change Tisséo's `transfers.txt` gives between stops our walks do not join).
- **Measured** (PC, 2026-12-13). Against MOTIS's `/plan` paths (the 35 points of the evaluation groups x 8 bars spread
  over the area; 99 walks, 247 rides, 280 drives both give): length engine / MOTIS median 0.98 on foot (p10 0.94, p90
  1.02), 0.98 by bike, 1.00 by car (p90 1.12); the engine's points within 25 m of MOTIS's path: median 71 % on foot,
  63 % by bike (in a grid of streets, two ways of the same length often differ), 98 % by car. A path: median 195 to
  487 points, 0.5 to 1.2 KB encoded, 3.5 KB at most. `/v1/paths` of a computation: ~58 ms with bike or car
  participants (whole-area searches: their cost to watch in the next load test), ~18 ms on foot only. Answers
  (integration test, groups T1 and Q3): walk + transit 8 to 73 KB raw, 1 to 5 KB gzip (with MOTIS's straight walks 7 to
  67 KB, 1 to 4); mixed 5 to 86 KB, 2 to 7 KB gzip (with MOTIS's paths 7 to 117 KB, 2 to 11: precision 7 there).
  Computation then paths: 74 to 110 ms.
- **The rides along their lines** (stated by the user 2026-12-13: the metro looked rigid, MOTIS drew it smoothly): the
  feed's `shapes.txt` is read (325 shapes, 190,000 points in Tisséo's; every trip has one), each ride cut between its two
  stops by `shape_dist_traveled` (given by `stop_times.txt` and `shapes.txt`): the first stop, the shape's points between,
  the last stop (`Feed::shape_between`); every point kept (decided by the user; Douglas-Peucker at ~2 m if the answers grow
  too much). A trip without a shape or the distances stays drawn through its stops. Measured: a metro A ride from Basso
  Cambo 1.2 KB encoded; an answer of three participants (two by metro, one by bike) 53 KB raw, 5.6 KB gzip; live memory
  unchanged (253 MB with large allocations returned at once; 389 MB resident at start on the PC's 16 threads, the
  predecessors of the paths' searches kept by the allocator, as without the shapes).

## The graph reduced to intersections (2026-12-14)

Decided by the user after the load test (the searches toward every place being most of the engine's work), before
contraction hierarchies (perhaps for Paris).

- **Nodes**: the points of the largest connected part that join one, three or more OSM segments, or two whose way through
  differs (another speed or opening each way, a loop back to the point). A loop without any such point gets one of its
  points as a node. OSM has no tag for an intersection: two ways cross where they share a node, which is how OSM draws
  them (a missing shared node, a bridge or a mapping error, was a missing crossing before too).
- **Segments**: the chains of OSM segments (the *pieces*) between two nodes, one cost each way, the sum of the pieces'
  costs. The pieces stay for placing points (on the closest piece, as before) and drawing paths; a point's place on a
  segment is its distance from the first node, and the costs to the ends are summed piece by piece, so **every cost is the
  same as before, to the millimetre or millisecond**. A search records for each node the arc it came by (no longer the
  previous node: two segments may join the same nodes).
- **Measured** (PC, the 120 questions of the load test asked twice, one at a time, against the engine before the change):
  the same 240 answers; nodes 907,139 → 206,407 on foot, ~897,000 → 208,889 by bike, ~598,000 → 124,040 by car (989,670,
  977,045 and 629,696 pieces); `/v1/times` 53 → 23 ms on average (the street searches 42 → 12 ms: by bike 106 → 29,
  on foot 32 → 11, by car 47 → 9, summed over the participants), `/v1/paths` 16.6 → 6.4 ms, `/v1/trips` 20 → 18 ms; the
  engine's memory at most 864 → 532 MB (16 threads); loading unchanged (4.4 s).

## Regional trains (decided by the user 2026-12-14)

Tisséo's feed has the metro, the trams and the buses, not the TER: from Muret, Colomiers or Labège, the train is often the
fastest way into Toulouse. The SNCF publishes one feed for all its trains (TGV, Intercités, TER, and some coaches),
[on transport.data.gouv.fr](https://transport.data.gouv.fr/datasets/horaires-sncf) (ODbL, updated daily; the former
`export-ter-gtfs-last.zip` addresses still answer, with timetables of 2025). Measured on the feed of 2026-12-13 (until
2027-05-31), Tuesday 2026-12-15: 4.8 MB zipped, 60 MB of `stop_times.txt` for the whole of France; inside the box of
the area (`cities/toulouse.toml`), 26 stations and 296 trains a day stopping at least twice there (the engine cuts to the
slightly larger box of Tisséo's stops: 30 stations, with Le Fauga, Villenouvelle, Baziège and Toulouse La Vache) (294 TER trains, 2 TER coaches; no TGV nor
Intercités: they stop at Matabiau only). Its `transfers.txt` is empty.

Decided by the user:

- **Several feeds given to the engine** (`<gtfs-dirs>`: `gtfs,sncf`), rather than a script merging them into one
  beforehand (one step less in the nightly update, the cut tested in Rust). The first feed is the network: its ids are
  kept (the places file names its stops), the others' are prefixed with their directory's name (`sncf:`), and their stops
  outside the box of the first one's stops are left out, then the trips left with fewer than two stops (a train from
  Bordeaux keeps its stops from Montauban's side of the box on). Riding between two stops of the box through stops
  outside it stays one ride.
- **The days served are the first feed's** (rather than the days both cover): a day without the trains' timetable gives
  trips without trains, worse but never wrong; the nightly update warns when the trains' feed is missing. For the same
  reason a later feed whose directory is missing is left out (said on the error output, `sncf empty` in the version):
  only the first one is needed to serve.
- **5 min at least for any change toward a train** (`csa::TRAIN_CHANGE`; 2 min, `CHANGE`, otherwise): a station's stop is
  its centre, not the platform, and a train leaves on time. From a bus at Portet, 3 min on foot, the train 4 min after
  the bus's arrival is missed; between two trains of a station (one stop per kind of train, at the same place) too. A
  feed's `transfers.txt` still prevails for its stops. First decided between trains only, widened once the Portet trip
  was seen.
- **Stations are not candidate places for now**: the trains serve the trips only, the places file and the zones are
  unchanged.
- **No other mode within a trip** (declined by the user 2026-12-14): the stops are reached on foot only, as before; a bike
  or a car to the station, then the train, would complicate the method too much. From Péchabou, 3 km from Escalquens, the
  trips are Tisséo's buses.

Measured (PC, the kesako groups' 90 people, Tuesday 2026-12-15, on foot and transit):

- Loading: 0.56 → 0.85 s for the feeds (49 stops, 568 trips, 2,590 stop times more), peak memory +25 MB; a day's
  connections 270,422 → 271,582. A request of 10 people for the bars at 19:00: 44.1 → 45.1 ms (`measure bench`).
- No time gets worse, and many get better: at 19:00, 15 % of the (person, bar) times shorter by at least 30 s (median
  11.7 min) before the 5 min rule, every person faster somewhere. Examples at 07:45: Muret → Capitole 63 → 43 min (P5 to
  Matabiau, metro A), Colomiers → Matabiau 57 → 41 min (C16 to Saint-Cyprien Arènes, metro A), Labège Innopole → Capitole
  53 → 35 min (C3).
- The proposals of the 30 groups (`scripts/eval/kesako.js` groups, through two local middlewares), with the 5 min rule:
  bars at 19:00, the best place changes for 5 groups (gain up to 3.0 min of score), a train in the proposals of 6;
  restaurants at 12:30, 2 groups (3.5 min), 3; stations at 19:00, 8 groups (9.5 min), 12. With 2 min toward a train
  rather than 5, bars at 19:00 changed for 7 groups, up to 8.6 min (K09, by the bus 316 and the train at Portet above).

## The trip shown: the fewest rides, then the earliest (decided by the user 2026-12-14)

The score of a place counts the wait until the meeting time, so several trips often have the same score: leaving at the
same time, any trip arriving by the meeting time is as good. The trip shown used to be the earliest arrival at the first
stop got off at found among the stops near the place, which could be absurd: Colomiers → Le Saint-Aubin (Tuesday
2026-12-15, 14:45) rode the metro A past Jean Jaurès to Marengo-SNCF and back one station, Jean Jaurès having one stop per
direction, both as good for the score.

Decided by the user: of the trips as good as the best, **the one with the fewest rides, then the earliest** (fewer changes
are worth more for comfort than an arrival earlier that changes nothing to the score; rather than the earliest, then the
fewest rides). `csa::Rounds`: RAPTOR's rounds on Connection Scan, level k the earliest arrivals with at most k rides from
the best departure, computed until one reaches the place by the best's deadline (`departure + time`). The scores are
unchanged; the `journeys` stage of `POST /v1/trips` went from ~0.3 to ~1.5 ms a call (4 ms at most, measured on the
middleware's integration tests).

## The HTTP API (2026-12-10)

`src/engine.rs` answers, `src/api.rs` reads and writes JSON, `engine serve <city.toml> <data-folder> [address:port]`
listens (127.0.0.1:8091 by default). Contract validated by the user on 2026-12-09, for the middleware only (network
`backend`):

- `GET /v1/health`: `status`, the versions (`places`: the first 12 hexadecimal digits of the SHA-256 of the places file, as
  the middleware's; `gtfs`: the timetable's first and last days, `20261207-20270110`, Tisséo's feed having no
  `feed_info.txt`; each other feed's name and days after it, `20261207-20270110 sncf 20261213-20270531`) and `days` (the
  first feed's).
- `GET /v1/city` (2026-12-15): what any client needs to know of the city served, from its configuration (`cities/`,
  `src/city.rs`): `id`, `name`, `timezone`, `area` (where places are looked for) and `startArea` (0.1 degree around it, where
  people may start), both {`minLat`, `maxLat`, `minLon`, `maxLon`}, `center` (the median position of its candidate places: Toulouse's is 250 m from the Capitole, Lyon's by the Rhône, in the middle of the city,
  without anything to configure), `days` (as `/v1/health`), `credits` (the timetables'
  publishers, the network's first; OpenStreetMap is always to credit besides), `places` (their version). The middleware
  reads it every minute (`docs/architecture.md` § The middleware serves several cities).
- `GET /v1/places` (2026-12-15): the version's `places.json` as it is, for the search of an address by name in the page.
  Compressed once at loading (gzip at its best level: 3.2 MB → 531 KB for Toulouse, ~0.3 s more to start), always sent
  compressed, its version as `ETag`.
- `POST /v1/reload` (2026-12-14) **removed 2026-12-15**: the engine watches its data folder instead (`src/data.rs`,
  `src/server.rs`): `<data-folder>/current`, a link to `versions/<name>/` (`osm.pbf`, `places.json`, `gtfs/<id>/`), looked
  at every minute; another target is loaded beside the data served, then replaces it. A version that does not load is
  logged, the old one stays served, and it is not tried again until the link changes.
- `POST /v1/proposals` (2026-12-14, the method moved from the middleware: `src/method.rs`, `docs/architecture.md` § The
  method moves into the engine) {`meetingTime`, `placeType`, `participants` 1–10 of {`lat`, `lon`, `walk`, `transit`, `bike`,
  `car`, `people` 1–15}, all required} → the middleware's answer without `meetingTime`, times in seconds from the meeting
  time: {`proposals` [indices in `places`], `zones` [{`name`, `kind`, `places`, `others` [{`id`, `name`, `category`, `lat`,
  `lon`}]}], `places` [{`id`, `name`, `category`, `lat`, `lon`, `street`, `postcode`, `city` (when known), `zone` (not for a
  station), `score`, `trips` per participant {`mode`, `seconds`, `travel`, `departure` and `arrival` (transit), `legs`}}],
  `data` {`sources`, `sha256`}}. Street legs: one, `departure` −seconds, `arrival` 0.
- `POST /v1/place` {the same and `place`, an id}: {`place` {as above, `reachable`, `score` only when reachable, `trips`
  with null for whoever cannot reach it}, `data`}; 400 `invalid_place` unless a candidate of a zone of the type.
- The times behind both (`Engine::times`, a route of its own, `/v1/times`, until 2026-12-15): per participant and mode, one
  column per candidate of the type, in the places file's order. On foot all the way, **90 min at most** with the walk mode
  (decided by the user 2026-12-09, to improve later), 15 min at most for a participant with transit only (the short walk,
  decided by the user 2026-11-08), nothing without either mode. Transit: the profile's best time as above, at least one
  vehicle; the two kept apart (2026-12-13; at first a transit-only participant's short walk was folded into transit). By
  car, door to door; the method adds the parking time. The street trips shown (`Engine::paths`, the route `/v1/paths` until
  2026-12-15): the trip as the times count it (90 min on foot or by bike, 60 by car), drawn from the origin to the place
  (§ Street paths).
- `POST /v1/trips` {`meetingTime`, `trips` 1–500 of {`from` {`lat`, `lon`}, `to` a candidate's id}} → {`gtfs`, `trips`: per
  request a trip or null}. The trip `times` counts, with at least one vehicle (as the middleware keeps of MOTIS's), in the
  middleware's `Trip` shape (`seconds`, `wait`, `departure`, `arrival`, `legs` of `mode` in MOTIS's names, `from`, `to`,
  `departure`, `arrival`, `path` as an encoded polyline with its `precision`, `line`, `headsign`, `color`, `stops`), empty
  fields left out. **Times are seconds from the meeting time** (negative before it): the middleware has the time zone
  (`time/tzdata`), the engine needs none. **The trace is simple** (decided by the user 2026-12-09, to improve later):
  straight lines for walks, the stops passed for rides (`shapes.txt` not read; both drawn better since, § Street
  paths). Stateless: the profiles are computed again
  (one pass for the distinct origins), then one scan per origin and departure. **No longer the middleware's** since
  2026-12-14: kept (2026-12-15) for the server's nightly `engine-update`, which checks with it that a new timetable gives
  a metro and a train trip before serving it.
- Removed on 2026-12-15, once the middleware asking `/v1/proposals` was deployed: `/v1/times` and `/v1/paths`. The measures
  of this document that name them were taken before.
- Refused as the middleware's API does: unknown fields, a body over 64 KB (413), errors as a fixed code (`bad_json`,
  `unknown_field`, `bad_meeting_time`, `outside_timetable`, `bad_place_type`, `bad_participants`, `bad_position`,
  `bad_trips`, `unknown_place`…) that never echoes the input; 404 and 405 otherwise. The log has one line per request
  (method, path if one of the API's, status, time), nothing of the body; since 2026-12-14, followed by the time of each stage
  (`src/stages.rs`, for the load test): `POST /v1/paths 200 132.2 ms | searches 131.9 car 107.6 bike 129.3` (measured);
  `walk`, `bike`, `car` are the work summed over the participants (or origins), spread over threads, so possibly more than the
  wall time (`searches`; for `/v1/times`, `streets`, then `connections`, `profiles`, `egress`, the transit's stages running
  beside the bike and car searches since 2026-12-14, `streets` the time until the last street search); `/v1/trips`: `access`,
  `connections`, `profiles`, `journeys`, `street_walks`.
- Loaded once (the places' walks to their stops included: ~1.3 MB, computed at start-up rather than stored), then read-only,
  shared by one thread per core (`Arc`); each request has its own working memory. No timeout on reading a request:
  only the middleware reaches the engine.
- Measured 2026-12-10 (PC, 16 threads, feed of 2026-12-08, Tuesday 2026-12-15 at 19:00, 10 people drawn among the
  stations, through HTTP): ready in 5.4 s, 133 MB resident. Medians of 8 requests:

  | `/v1/times` | candidates | walk and transit | transit only |
  |---|---|---|---|
  | bars | 316 | 110 ms | 46 ms |
  | restaurants | 1,456 | 121 ms | |
  | stations | 1,779 | 118 ms | |

  The walk of 90 min (a Dijkstra over ~7.5 km around each participant, on every OSM node) costs ~6 ms a person and
  passed the 100 ms.
- Walks on several threads (2026-12-13, decided by the user): `walk::in_parallel` shares a list between one thread per
  core (`std::thread::scope`, no new dependency), each with its own Dijkstra memory, results in order. Used for the walks
  computed at start-up (places to stops, stops to stops) and for the participants' walks of a request; the profile pass
  stays on one thread. Measured as above: **ready in 4.0 s** (5.4; what remains is mostly reading OSM, ~3 s, on one
  thread), `/v1/times` with walk and transit **66 ms** for bars (110), 70 ms for restaurants (121) and stations (118);
  transit only unchanged, 48 ms. Under load the threads of a request compete with the other requests' (one thread per
  core already): the gain is for a request alone. Next for the walk: a graph contracted to intersections (decided by the
  user, to do). `/v1/trips`, 10 people × 15 bars (3 zones of 5): 57 ms, 148 trips of 150, 166 KB.

## The day's connections kept, and two chains side by side (2026-12-14, decided by the user)

From the audit of the engine (2026-12-14), two changes of the work per request, the answers unchanged (240 answers of
`/v1/times` and `/v1/trips`, 120 questions, identical to the byte with the engine before):

- **The day's connections kept** (`csa::Day`, `Engine::day`): listing the connections of a window went over every trip of
  the feed, kept those running that day and sorted them, ~8 ms a request, done again by `/v1/trips`. Now the first request
  of a day lists the whole day once (from 90 min before its midnight to 10 min after the next: every window of a meeting
  that day), sorted by arrival, ~30 ms; a request cuts its window from it by binary search on the arrival, then leaves out
  the connections that left before the window (`Day::window`), well under a millisecond; `/v1/trips` sorts its window
  back by departure for its scans at a fixed departure (`csa::by_departure`, the same order as `Feed::connections`, hops
  of one trip with the same times included). The last 3 days asked are kept (today and tomorrow are most of the requests),
  ~6.5 MB each on Tisséo (270,000 connections of 24 bytes); the run numbers are the day's (~12,700 runs instead of
  ~2,100 for a window: the scan's array of runs grows, negligibly). In Rust: the list of days under a `Mutex`, which only
  guards the list; each day in a `OnceLock` (a cell filled once: requests of a new day arriving together wait for one
  computation instead of each doing it), behind `Arc`s, so that a request keeps its day if it leaves the list.
- **Two chains side by side** (`Engine::times`): the bike and car searches, one task per participant and mode, on one
  side; the walks, then the transit (window, profiles, best times), which needs only the stops the walks reach, on the
  other. A request lasts about the longer chain instead of their sum. `walk::in_parallel` now hands each item to the next
  free thread (a shared counter, `AtomicUsize`), instead of fixed shares of the list: tasks of unequal length (a bike
  search takes about twice a car's) keep every thread busy to the end. The bike searches come first, the longest.
- **Measured** (PC, the engine pinned to 6 cores with `taskset` to come closer to the server, the middleware and the load
  generator on other cores; the 120 questions of the load test for Tuesday 2026-12-15 19:00, steps of 40 s; feed of
  2026-12-08). Not the server's figures (slower cores, other services), only the gain on one machine:

  | Simultaneous | Before: a minute | median | p95 | After: a minute | median | p95 |
  |---|---|---|---|---|---|---|
  | 1 | 1,151 | 55 ms | 74 ms | 1,487 | 39 ms | 57 ms |
  | 2 | 2,262 | 55 ms | 75 ms | 2,697 | 43 ms | 64 ms |
  | 4 | 3,402 | 70 ms | 105 ms | 3,804 | 60 ms | 95 ms |
  | 6 | 3,801 | 93 ms | 140 ms | 4,379 | 80 ms | 122 ms |
  | 8 | 3,893 | 122 ms | 182 ms | 4,562 | 103 ms | 151 ms |

  The engine's stages, mean of the first 1,500 requests: `/v1/times` 25.1 → 18.4 ms (window 5.0 → 0.2 ms), `/v1/trips`
  22.0 → 15.8 ms (window 7.5 → 1.3 ms, the sort by departure included). The capacity grows by ~17 %, the cache's work
  saved; the chains side by side save ~2 ms more on these questions (few have a bike or a car: the two chains last about
  as long), more for a request with bikes and cars, nothing under full load (every core busy already). The single pass
  of the group was already in place (`csa::profiles_of_group`, step 3 above).

## Decided

- No ULTRA (Baum et al.: shortcuts that make walks of any length between stops usable by RAPTOR or CSA): with walks capped
  at 10 min the walks between stops are few (a bounded Dijkstra per stop). It would matter if walks, or bike, between stops
  were unbounded (2026-12-09).
- The code lives in `engine/` in this repository, to move if it grows (2026-12-09).
- The number of changes does not weigh in a place's score (stated by the user 2026-12-14, to see later): the score stays
  made of raw times (mean and longest door-to-door trip, all modes), easier to interpret than a metric derived from others;
  changes only choose the trip shown.
- Each point placed on its closest street only (2026-12-14, measured): reaching a place from any street within 20 or 50 m more
  than its closest one (3,808 candidate places, 40 origins, walk 30 min, bike and car 45 min) shortens 1 % of the times by
  more than 1 to 1.5 min (walk, bike, car), 0.1 to 1 % by more than 3 min; these are upper bounds, since a farther street may
  be across a wall or water. Driving: no place snaps to a motorway or trunk; 4 bus stops to a road of 90 km/h, 185 places to
  a `primary` or `secondary` (70–80 km/h), where one can stop. Not worth the extra searches.
