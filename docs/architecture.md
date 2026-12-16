# Rendez-vous — architecture and its decisions

The reference for the self-hosted service (the computation moved from the browser to the author's server, live since
2026-11-08), and why each choice was made. It records decisions as they are taken (from 2026-11-07); `docs/pipeline.md`
describes what runs, step by step. The machine itself (virtualization, firewalls,
remote access, backups) is documented in a private repository: this file only states what the service
needs from it.

## Status (2026-12-09)

| Part | State |
|---|---|
| Server reachable in HTTPS at `api.onsevoitou.fr` | Done: Caddy forwards `/v1/*` to the middleware (HSTS, 413 beyond 16 KB, 404 elsewhere); from 5G: ~50 ms to connect, ~200 ms for a first request |
| MOTIS (routing engine) on the server, not exposed | Done: tested from inside |
| Middleware (Go), `middleware/` | Skeleton deployed and tested from outside (2026-11-07): `GET /v1/health`, CORS, request log, image (4 MB to download) built by CI; `POST /v1/proposals` validates the question; places file, MOTIS client, score and method by zones checked against the page, the answer with street paths, errors 503 / 504, the limits per client and for the service (2026-11-08), `POST /v1/place`; **deployed** (2026-11-08, image `a92fbe0`): first real question from outside (3 participants, bars, Sunday 19:00) answered in 1.64 s with the network, 5 KB transferred (zstd) |
| The page calling the middleware | Done and live (2026-11-08): one call, the former engines removed from the page |
| Automatic timetable (GTFS) update | Done 2026-12-08, nightly, monitored (below, MOTIS on the server); from 2026-12-02 to 12-08 the expired timetable gave no transit trip |
| Load test of the whole chain | Done 2026-11-12 (below, Load test): ~60 computations a minute, limits kept as they are |
| Visitors' feedback | Done and live 2026-12-09 (below, Feedback): `POST /v1/feedback`, one file per feedback on the server, replayed locally |

## Overview

The page sends one request with the participants, the server does all the work and answers the proposals; the browser
only calls the IGN Géoplateforme for addresses and OpenStreetMap for the map images. Until 2026-11-08 all the logic ran
in the browser, which called openrouteservice, Transitous or Tisséo directly (below, Former engines).

```mermaid
flowchart LR
    page["Page (Vercel)<br/>form, map, results,<br/>local place search"]
    tiles["OpenStreetMap tiles"]
    subgraph home["Home server (one VM, Docker)"]
        caddy["Caddy<br/>HTTPS, HSTS, body limit"]
        mw["Middleware (Go)<br/>validation, limits, candidates,<br/>zones, scores"]
        motis["MOTIS 2.11.4<br/>street + transit routing,<br/>geocoding"]
    end
    page -- "POST /v1/proposals, /v1/place, /v1/feedback (HTTPS)" --> caddy
    caddy -- "network edge" --> mw
    mw -- "network backend" --> motis
    page -- "map images" --> tiles
```

- **Page** (static, on Vercel): the form, the map, the results, and the instant local search of places
  (`data/pois-toulouse.json`). No routing, no scoring.
- **Caddy**: the only exposed component (TCP 443), terminates HTTPS with a Let's Encrypt certificate and
  forwards `/v1/*` to the middleware.
- **Middleware**: validates the request, applies the limits, picks candidates with the precomputed zones,
  calls the engine and MOTIS, computes the score, answers; keeps the visitors' feedback in files.
- **Engine** (`engine/`, Rust, in the middleware and deployed since 2026-12-13): walk, transit, bike and car times to
  every candidate, transit trips, street paths; reachable only by the middleware.
- **MOTIS**: no longer called by the service since the street paths moved to the engine (2026-12-13); still on the
  server until the cleanup (its container and nightly update), and kept locally as the oracle of the measures.

## Decisions

Each entry: what was decided, the options considered, and why.

### All the logic leaves the browser (2026-11-07)

- Options: (A) a filtering relay in front of MOTIS, the page keeping candidates, zones and scores; (B) a
  middleware answering one request.
- Chosen: **B**. One network call instead of dozens (each ~35 ms from a phone on 4G), a single route to
  validate instead of part of the MOTIS API, and the target architecture already stated in `CLAUDE.md`.
  No progress streaming: the method by zones took ~0.2 s with a local MOTIS on a 16-core PC
  (`docs/evaluation.md`), so one answer is enough.
- Later, possible: sending each participant's position as soon as it is entered, so that part of the work
  is done before the button is pressed. It needs a session id, positions kept briefly in memory, and the
  visitor's consent (`legal.html`), since positions would leave before any click.

### The middleware is written in Go (2026-11-07)

- Options: JavaScript on Node (reuses `engine.js`, `debug-motis.js`, their tests and `scripts/eval`),
  Python (FastAPI and pydantic), Go, Rust.
- Chosen: **Go**. The middleware orchestrates more than it computes, so its speed matters little; Go gives
  a single static binary in a tiny image, an HTTP server and JSON in its standard library, strict types
  for validating input, and simple concurrency for the many parallel calls to MOTIS. JavaScript was ruled
  out by the author, who does not master it; rewriting also lets `scripts/eval` measure the deployed API.
- A home-made routing engine, if one is written, is a separate service in the language that suits it.

### A home-made engine, in Rust (decided by the user 2026-12-09)

- **Why an engine**: MOTIS bounds everything (load test: ~60 computations a minute, ~3 cores per computation), and the
  estimate dominates the time, ~3.9 ms per destination because MOTIS routes each destination's walk to its stops at every
  call (`docs/evaluation.md` § Cost of the estimate), although that walk does not depend on the time. The expected gain is
  mostly algorithmic (fixed targets indexed once, several participants toward the same targets), not from the language.
- **Language**, options: Go (already the middleware's: one language, possibly a package of the middleware), Rust, C++
  (MOTIS's language; no memory safety), Python (too slow for a timetable scan without extra libraries). Chosen: **Rust**,
  for learning it; two server languages are acceptable since the services only meet through a defined interface. Go
  would likely have been fast enough: at the times expected, Rust's edge over Go would not be visible.
- **First scope**: walking and transit in the engine (transit needs walking: to the stops, from them, between them); bike,
  car and the drawing of street paths stay with MOTIS for now. Any engine with transit needs the timetable imported again
  as it changes (nightly today); the engine can swap a new snapshot in while running, without the restart MOTIS needs.
- **Interface**: HTTP/1.1 and JSON on the `backend` network, as with MOTIS today: the middleware's client, timeouts,
  cancellation and bound on calls in flight carry over, and it is readable with `curl`. Not encrypted, like the calls to
  MOTIS: that network is reachable only by the services. Options set aside: gRPC / protobuf (code generation in two
  languages, more tools), a binary format (only if a measure shows JSON weighs: a few hundred KB at most here).
- **Simultaneous requests**: the engine serves them itself (data immutable after loading, shared without locks, each request
  its own working memory, at most one worker per core); the policy (per-client limits, computations at once, deadlines)
  stays in the middleware.
- **Responsibilities**: the engine knows the network (times from origins to an indexed set of targets, a trip for one
  pair); the middleware keeps the product's rules (candidates, zones, score, diversity, answer).
- **The engine's API** (validated by the user 2026-12-09, written 2026-12-10, `docs/engine.md` § The HTTP API):
  `POST /v1/times` gives every participant's walk and transit times to *every* candidate of a type (columns in the places
  file's order, its version in the answer so the middleware can check it holds the same file); `POST /v1/trips` the transit
  trips to show, in the middleware's `Trip` shape, times in seconds from the meeting time (the time zone stays in the
  middleware); `GET /v1/health`. Options weighed: own trips with a simple trace (chosen: the trip shown is the one counted;
  straight walks and the stops passed, `shapes.txt` later) or MOTIS's `/plan` for the trips (a second engine whose trip
  may differ from the time counted); the places' walks to their stops computed at start-up (~1 s, ~1.3 MB) rather than
  stored; `tiny_http` (synchronous, a thread per core, few dependencies) rather than an asynchronous stack (`hyper`/`tokio`:
  many crates, nothing gained at a few requests a second); the walk all the way bounded at 90 min (the longest trip),
  to improve. Port 8091 by default (the local middleware uses 8090).

### The engine in the middleware (decided by the user 2026-12-13)

- **Method**, options: (a) keep the method by zones (first round, 20 exact, 3 zones 500 m apart, their places) and only
  replace the calls; (b) score every place exactly, the zones serving only diversity and grouping, which would need
  MOTIS's bike and car times to every place. Chosen: **(a)**, the smallest change, results comparable with the
  evaluation; (b) to measure later (done the same day, below: (b) adopted). One `POST /v1/times` gives every participant's walk and transit times to every
  candidate of the type (so the first round is exact, no longer an estimate); `POST /v1/trips` the trips shown, in one call
  for all the pairs (500 at most); MOTIS keeps bike and car times. The short walk of a transit participant without
  walking (15 min) is bounded by the engine and checked again by the middleware, which keeps the product's rules.
- **No fallback on MOTIS** when the engine fails: the computation fails (503 `engine_unavailable`), as for MOTIS.
  MOTIS's code for transit (`one-to-many-intermodal`, `/plan` for journeys) is removed.
- **MOTIS keeps the street paths** drawn (the engine draws its walks as straight lines). A path MOTIS cannot give is
  left out, as before: with MOTIS down, walk and transit questions are still answered, without the walks' paths.
- **Same places file**: the engine's columns follow the file's order, so the middleware refuses an answer whose places
  version is not its own (both hash the file the same way).
- Client: the MOTIS client's call logic (a bound on calls in flight, a timeout, one retry, a cap on the answer) is
  shared (`client.go`); at most 4 calls to the engine at once (one per computation; the engine spreads a request's walks
  over its threads itself). Since 2026-12-14 each computation logs a line `computation` (route, outcome, wait for a place,
  time, and for each route of the engine the calls, their time, their wait for a slot and the decoding: `stages.go`),
  nothing of the question; and since the same day each failed attempt of a call (retried once), its time and its kind, a
  fixed word: `timeout`, `network`, `status_503`…, `too_large`, `decode`, `cancelled` (as `paths_failed 1`,
  `paths_failed_ms 10000.2`, `paths_failures timeout`: the 14.4 s computation of the load test left no trace of its
  failed call). `ENGINE_URL`, default `http://engine:8091` (`ENGINES` since 2026-12-15, one engine per city).
- Measured on the 16-core PC (engine and MOTIS local, the integration tests, Tuesday 2026-12-15 19:00, 3 or 4
  participants on walk + transit): a whole computation **70–100 ms** for every place type (MOTIS alone: bars
  0.96–1.21 s, restaurants 1.80–2.15 s, stations 3.16–3.55 s); with bike and car participants 0.26–0.37 s. On the
  server (6 cores, shared), to measure with the load test once deployed. Not measured yet: how the proposals compare with
  the evaluation's oracle (the engine walks at 5 km/h, MOTIS at ~4.3 km/h).
- Deployment (Docker image, nightly import of the timetable with the engine's restart) after this local validation:
  below, Deployment of the engine.

### The method moves into the engine, Go stays the front door (decided by the user 2026-12-14, done the same day)

After the engine's audit (2026-12-14), the question was whether to merge the middleware into the engine. Options:

1. **One Rust program, one process** (two crates: `engine`, the computation, and `api`, the HTTP front): one language,
   image and CI, no JSON between them, no second copy of the places file. But the HTTP side facing the Internet would rely
   on `tiny_http` 0.12, checked in its sources: no timeouts at all (a slow client holds a thread for ever), one system
   thread per open connection without a ceiling (a thread refused by `pids_limit` panics its accepting thread: the server
   stops accepting while alive), no bound on a header's length, no graceful stop (and the standard library cannot catch
   SIGTERM); Rust's standard library has no time zones either (needed for "now in Toulouse" and the answer's absolute
   times). Caddy's settings and a hand-written rule for French daylight saving time would cover most of it, or a larger
   HTTP stack (`hyper`/`axum`, a hundred crates).
2. **Two programs, as now**, over HTTP/JSON: the exchange between two containers of the same machine (up to ~166 KB) is
   negligible against the rest; shared memory would only add synchronisation, the middleware needing the engine's
   results, not its data.
3. **A soft merge**: Go keeps what makes the service robust in front of the Internet (`net/http` and its timeouts,
   graceful stop, CORS, the request log, the validation of the request's form, the per-client quotas, the computations
   at once, the deadline and the retry, the feedback, the conversion of times relative to the meeting into Toulouse time);
   the engine takes the whole computation: the fastest mode, parking, the score, the ranking, the zones and the spaced
   proposals, the exact trips and the second ranking, the answer's places and paths, the other places of a zone
   (`/v1/place`), behind one route of the engine.

**Chosen: 3** (the user felt option 1 lost robustness; JSON over HTTP between the two is fine). What it brings: the places
file only in the engine's image (the middleware no longer needs it: the engine checks that a place belongs to a zone of
the type, and returns the sources' dates), so the two services can no longer hold different files (today each image
holds its own copy, from its own commit: deploying one without the other after a change of the file is what the
middleware's SHA-256 check guards against); one call instead of three (times, trips, paths), the exact trips reusing the
profiles of the times; the business logic in one language, tested without a network. Its cost: ~630 lines of Go
(`zones.go`, `answer.go`, `score.go`) and their tests rewritten in Rust, the answers of both compared on fixed questions
before switching (as for the port to Go, 2026-11-08). The isolation stays: two processes, two Docker networks, the
engine never exposed. Steps: the method in the engine and the comparison; Go switched to the new route; the Go code no
longer used and the places file of its image removed.

Done: `engine/src/method.rs` (the method), `engine/src/places.rs` (the whole places file: names, addresses, zones,
sources, checked at start-up as the middleware did), the engine's routes `POST /v1/proposals` and `POST /v1/place`
(`docs/engine.md` § The HTTP API: the middleware's answer, times in seconds from the meeting time); the middleware calls
them (`middleware/engine.go`) and converts the times into Toulouse time; a place the engine refuses is a 400
`invalid_place`, not asked again nor counted in the client's quota. The places file left the middleware's image
(`PLACES_FILE` gone): deploy the engine first, then the middleware. Both deployed on
2026-12-14, in that order, and checked in production. The engine's former routes `/v1/times` and `/v1/paths` were then
removed (2026-12-15). `/v1/trips` is kept for one caller: the server's nightly `engine-update`, which asks it for a metro
and a train trip before serving a new timetable. Option not chosen: ask `/v1/proposals` instead and remove the three; the
check would depend on which places the method proposes, where `/v1/trips` asks for one exact trip.

Checked: the final answers of the former chain (the middleware of `f35ed82` and the engine of `e24c88b`) and of the new
one compared byte for byte on 160 questions (the load test's 120, walk + transit, walk + bike, car, bike; and 40 drawn with
a fixed seed: transit only, walk only, all four modes, car or bike with transit, 1 to 3 people, 08:00 to 23:45) and on 161
`/v1/place` (other places of the proposed zones, places shown, five invalid ids): all identical. Reading the places file's
numbers exactly needed serde_json's `float_roundtrip` (its default parsing may be one bit off, and the positions now go
from Rust to Go). A first version was 20 % slower: it asked the street paths place by place, where the middleware asked
them in one call (one search per participant and mode); once grouped, measured on the PC (engine on 6 cores, 30 s a
step): 1 computation at a time 1,536 → 1,738 a minute (median 39 → 34 ms), 4 at a time 4,170 → 4,344 (57 → 54 ms), 8 at a
time 4,522 → 4,732 (105 → 101 ms).

### The engine's data reloaded without a restart (decided by the user 2026-12-14, done the same day)

**Since 2026-12-15 the engine notices new data by itself** (§ Other cities and self-hosting): `/v1/reload` and `engine
reload`, below, are gone, the replacement under way requests is the same. Measured again on the PC with two clients
asking all along: 20 reloads, 2,949 requests, none failed, 96 ms at most; memory 420 MB after the first, level at
~560 MB from the tenth, 1.09 GB at the peak.

Every night the new timetable meant restarting the engine (a few seconds without it, the requests in flight cut). Now
the engine keeps its data behind an `Arc` it can replace (`engine/src/live.rs`); `engine-update` asks it to reload
(`/engine reload` run inside its container, as `/engine health` is; `POST /v1/reload` answers only the loopback, a
request from another container gets 404 as an unknown path). The engine loads the new generation from the same paths
on a thread of its own, then switches: requests in flight finish on the old data, the next ones use the new; the
answer comes once the old data is freed, with the new versions (`/v1/health`'s). A failed load changes nothing: the old
data stays served, the command exits 1 and `engine-update` only renames its folders back. One reload at a time (another
gets 409). Independent of the merge above.

Measured on the PC (Toulouse, 16 threads): 4.5 s a reload; 40 requests sent during reloads all answered (57 ms at most);
memory 390 MB at rest, 877 MB at the peak of a reload (both generations), within the 1.5 GB. A first version gained
400 MB a reload (3.2 GB after 7): glibc keeps memory freed in the allocation arena of the thread that took it, and each
reload ran on another of the threads taking requests. Now the load runs on a thread that ends with it (a new thread
takes the arena a finished one left, so each load reuses the room of the one before) and `malloc_trim` gives the free
pages back afterwards: 350–390 MB over 20 reloads.

### Zones stay precomputed offline

(Since 2026-12-15 by `engine update`, with the places, every month.)

`scripts/build-zones.js` builds them once (walking times from the engine since 2026-12-14, below; from MOTIS before) into the
places file. The middleware
loads that file at start-up and only *uses* the zones at each request (estimate every zone, exact times
for the best, 3 distinct zones, then their places: `docs/evaluation.md` § Zones).

### Zones from the engine's walks (2026-12-14)

(Since 2026-12-15 the engine makes the zones itself, `engine/src/build/zones.rs`: § Other cities and self-hosting.)

The last use of MOTIS: `scripts/build-zones.js` asked a local MOTIS for the walks between neighbouring places. Options:
the engine's HTTP API (`/v1/times`, each place as a participant on foot: no new code, but an engine to start and stop),
`/v1/paths` pair by pair (a path drawn for each pair, thrown away), or a command of the engine. Chosen by the user: a
command, `engine zone-walks <osm.pbf> <places.json> <seconds>` (the walks between candidate places as JSON), which
`build-zones.js` runs through cargo: the zones are an important step of the service, and the whole regeneration runs in
one go, without a server. 3.1 s for the 3,808 places, 7 s for the whole script.

The engine walks at 5 km/h, MOTIS at 1.2 m/s (4.3 km/h): 5 min cover 417 m instead of 360 m, so zones grow (bars 161 → 149
zones, cafés 109 → 99, restaurants 581 → 532; 260 s would have given back MOTIS's distance and most of its zones). Kept by the
user: 5 min, the page saying "à moins de 5 min à pied" with the engine's times; what matters is how the zones work, not their
names or shapes. The article's figures of the zones (`docs/kesako.md`, `scripts/zones-steps.js`) still show MOTIS's.

### One score (2026-11-08)

- First decided (2026-11-07): no score in the request, both scores (équitable, égalitaire) derived from one
  computation, the zone shortlist being the union of each score's.
- Then (decided by the user 2026-11-08): **only the équitable score** (the mean time per person plus half of what the
  longest trip has more). One score is more intuitive: it says the question was thought through and this is the best
  way to rank, without asking a newcomer to pick a metric. Another score may come back later, deliberately. The page
  is to lose its score setting.

### API contract (2026-11-07)

`POST /v1/{city}/proposals` (versioned path, so the format can change without breaking open pages; the city in it since
2026-12-15, § The middleware serves several cities):

```json
{
  "meetingTime": "2026-11-09T19:00",
  "placeType": "bar",
  "participants": [
    { "lat": 43.6045, "lon": 1.4442, "modes": ["walk", "transit"], "people": 1 },
    { "lat": 43.5557, "lon": 1.4746, "modes": ["bike"], "people": 2 }
  ]
}
```

No string from the user is trusted: every field is typed, bounded or taken from a closed list, and anything
else is refused with a `400` carrying a fixed error code (`{"error": "invalid_time"}`), never echoing the input.
Implemented in `middleware/validate.go` (2026-11-07): the body must be `application/json` (so browsers always send a
preflight), is read through a 16 KB limit, decoded refusing unknown fields and anything after the first value, then
turned into typed values (time in the city's zone, the time zone database built into the binary). Error codes:
`unsupported_media_type` (415), `body_too_large` (413), `invalid_json`, `invalid_time`, `time_out_of_range`,
`invalid_place_type`, `invalid_participants`, and, with `"participant": <index>` so that the page can point at the
card, `invalid_position`, `outside_area`, `invalid_modes`, `invalid_people` (400). A meeting time up to 15 min in the
past is accepted (the page offers the quarter hour already begun), and a day of the city's timetable is required (30 days
ahead at most until 2026-12-15). Go's decoder matches field names regardless of case (`MEETINGTIME` is accepted): harmless,
the value still goes through the same checks. A valid question gets `501 not_implemented` until the computation exists.

| Field | Rule |
|---|---|
| `meetingTime` | Exactly `YYYY-MM-DDTHH:MM`, the city's time (the server handles daylight saving), minutes 00, 15, 30 or 45, between now and the end of the city's timetable |
| `placeType` | `station`, `bar`, `cafe` or `restaurant` |
| `participants` | 2 to 10 |
| `lat`, `lon` | Finite numbers inside the city's area and 0.1 degree around it (its engine's `startArea`; Toulouse: longitude 1.10–1.72, latitude 43.32–43.85) |
| `modes` | Non-empty, no duplicate, among `walk`, `bike`, `car`, `transit` |
| `people` | Integer, 1 to 15 |
| Anything else | Unknown fields refused; body at most 16 KB |

The answer (decided 2026-11-08, `middleware/answer.go`) is complete, so that the page needs no file to show it, and
indirect: places and zones in tables, the proposals as indices into `places`.

| Field | Content |
|---|---|
| `meetingTime` | As asked |
| `proposals` | Each kept zone's best place, best first (indices into `places`) |
| `zones` | The kept zones: `name`, `kind`, `places` (their scored places, best first, indices into `places`), `others` (the zone's places without times: `id`, name, category, position; scored when chosen, by `POST /v1/place`) |
| `places` | `id`, `name`, `category`, `lat`, `lon`, `street`, `postcode`, `city` (when known), `zone` (index into `zones`, absent for a station), `score` (seconds, lower is better), `trips` |
| `trips` | One per participant, in the question's order: `mode` (the fastest), `seconds` (scored: with transit, the wait until the meeting time when arriving early), `travel` (shown: door to door), `departure` and `arrival` (transit only), `legs` |
| `legs` | `mode` (MOTIS's names, kept by the engine: `WALK`, `BIKE`, `CAR`, `BUS`, `SUBWAY`, `TRAM`…), `from`, `to`, `departure`, `arrival` (a street leg arrives at the meeting time), `path` (Google's polyline and its precision), and for a line `line`, `headsign`, `color` (`#RRGGBB` only), `stops` |
| `data` | The places file's source dates and the first digits of its SHA-256 |

Street paths (walk, bike, car) come with **every scored place** (decided by the user 2026-11-08: any scored place shows
at once; one call per participant whose fastest mode there is a street one; a path MOTIS cannot give leaves `legs`
empty, as the page today; from the engine in one call since 2026-12-13, § Street paths in the engine). Measured 2026-11-08 (16-core PC, local MOTIS, groups T1 and Q3 of the evaluation, walk +
transit or car, bike, walk + transit, bars, restaurants, stations): at most 28 street paths, **15–70 ms**; the answer
**8–213 KB raw, 3–18 KB with gzip** (mostly the journeys' encoded paths), so Caddy compresses the answers (`encode zstd gzip`).

A simple example: two participants, bars, one zone shown of three, one place of it scored, another not (paths cut):

```json
{
  "meetingTime": "2026-11-10T19:00",
  "proposals": [0, 2, 4],
  "zones": [
    { "name": "Carmes", "kind": "bar", "places": [0, 1],
      "others": [ { "name": "Le Filochard", "category": "amenity=bar", "lat": 43.5951, "lon": 1.4446 } ] }
  ],
  "places": [
    { "name": "Le Bar Basque", "category": "amenity=bar", "lat": 43.5960, "lon": 1.4449, "zone": 0, "score": 1185,
      "trips": [
        { "mode": "transit", "seconds": 1260, "travel": 1140,
          "departure": "2026-11-10T17:39:00Z", "arrival": "2026-11-10T17:58:00Z",
          "legs": [
            { "mode": "WALK", "from": "START", "to": "Jean Jaurès", "departure": "2026-11-10T17:39:00Z",
              "arrival": "2026-11-10T17:44:00Z", "path": { "points": "…", "precision": 7 } },
            { "mode": "SUBWAY", "from": "Jean Jaurès", "to": "Carmes", "departure": "2026-11-10T17:44:00Z",
              "arrival": "2026-11-10T17:52:00Z", "line": "B", "color": "#FFCD00", "stops": 3, "path": { "points": "…", "precision": 7 } },
            { "mode": "WALK", "from": "Carmes", "to": "END", "departure": "2026-11-10T17:52:00Z",
              "arrival": "2026-11-10T17:58:00Z", "path": { "points": "…", "precision": 7 } } ] },
        { "mode": "bike", "seconds": 960, "travel": 960,
          "legs": [ { "mode": "BIKE", "departure": "…", "arrival": "…", "path": { "points": "…", "precision": 7 } } ] }
      ] }
  ],
  "data": { "sources": { "osm": "2026-10-28", "gtfs": "2026-11-02", "addresses": "2026-11-02" }, "sha256": "4f2a9c1e07b3" }
}
```

(Here the first participant arrives at 18:58, 2 min early: `seconds` counts those 2 min, `travel` does not. The score:
the mean (1260 + 960) / 2 = 1110, plus half of what the longest trip has more, (1110 + 1260) / 2 = 1185.)

Errors of the computation (decided 2026-11-08): MOTIS failing after its retry, `503 engine_unavailable`; the 25 s
deadline passed, `504 timeout` (decided by the computation's own deadline, whatever call hit it); nobody can reach
any place, `200` with empty lists; a visitor who left gets nothing (their calls stop).

Every place, scored or not, carries its `id` (the OpenStreetMap or GTFS id of the places file), to name it in the
second route.

**`POST /v1/place`** (decided by the user 2026-11-08, option A of three: computing every member of the kept zones at
once would mean up to 86 restaurants instead of 15, and not offering them would drop a wanted feature): the trips to
one other place of a kept zone, chosen in the page, since the proposals compute at most 5 places of a zone (the
limit decided 2026-11-03). The body is the question plus `"place": "<id>"`; the id (64 characters at most) is only
looked up among the candidates loaded, and must be a place of a zone of the type asked, else `400 invalid_place`. The
answer: `{"place": {id, name, category, lat, lon, reachable, score, trips}, "data"}`; unlike a proposal, someone may
not reach the place: then `reachable` is false, `score` absent and that participant's trip `null`. Same validation,
deadline, errors and computations at once as the proposals, but its own quotas per client: 300 a minute, 3,000 a day
(a visitor may look at several places in a row). Measured from outside on the server (2026-11-08, 3 participants, restaurants): the proposals 2.67 s, 7.6 KB; one other place 0.22 s, 1.7 KB.


### Security of the API (2026-11-07)

The API is public: anyone can call it, not only the page. The threats considered: abuse (saturating the
machine), crafted input, leaking personal data (positions, IP addresses), a compromised container used to
reach further.

| Threat | Protection |
|---|---|
| Abuse by one client | **50 computations a minute and 1,000 a day** per client, whatever the cities (a computation = one `POST /v1/{city}/proposals`, the whole chain), 60 places files a minute and 2,000 a day (up to ~1 MB each, over a home connection), counted per IPv4 address and per **IPv6 /64** (one subscriber has a whole /64, so per address would be trivial to bypass); a `429` with the delay, shown as a clear message in French |
| Saturation, even by legitimate users | **At most 4 computations at once**; a request finding them busy waits up to ~5 s, then gets a `503` with a delay; timeouts on each computation and each MOTIS call. No daily ceiling for the whole service (the load test of 2026-11-12 led to keeping the limits as they are) |
| Huge or slow requests | Body ≤ 16 KB (Caddy and Go; 512 KB for a feedback, which may carry an answer), header read timeouts |
| Crafted input | The strict contract above; JSON decoding refusing unknown fields; errors expose nothing internal |
| Another site using visitors' browsers | CORS allowing only `https://onsevoitou.fr` (CORS protects visitors, not the server: `curl` ignores it) |
| Interception | HTTPS (TLS encrypts the path, query, headers and body; an observer sees only the IP addresses, the host name, timing and sizes), HSTS; positions sent by `POST`, so they never sit in URLs or access logs |
| Reaching MOTIS from the front | Two Docker networks: `edge` (Caddy–middleware) and `backend` (middleware–MOTIS); Caddy cannot reach MOTIS |
| A compromised container | Minimal image (the Go binary alone, no shell), non-root user, read-only file system, no Linux capability, memory limit |

- Implemented 2026-11-08 (`middleware/limits.go`): the client is the last address of `X-Forwarded-For` (set by Caddy
  from the connection; only Caddy reaches the middleware), an IPv4 address or an IPv6 /64, an IPv4 address written as
  IPv6 counted as IPv4; requests without a readable address share one count. Rolling windows: at most 50 computations
  in 60 s and 1,000 in 24 h, counted when a valid question starts computing (an invalid one costs nothing; one refused
  as busy is not counted). Refused: `429 {"error": "rate_limited", "retryAfter": s}` and a `Retry-After` header, the
  wait being until the oldest computation leaves the window. Busy: 4 computations at once (`MAX_COMPUTATIONS` to change it, for a load
  test; the calls to the engine at once follow); a request waits up to
  5 s for a place, then `503 {"error": "busy", "retryAfter": 10}`. Memory bounded: clients without a computation for
  a day are forgotten every 10 min, and at most 100,000 clients are remembered (beyond, new ones are refused as busy).
- **Every limit per client times ten** (50 computations a minute and 1,000 a day rather than 5 and 100, 300 places a minute
  and 3,000 a day rather than 30 and 300; decided by the user 2026-12-15, before sharing the tool widely): several people behind one
  address (an office, a campus, a mobile operator) share its count, and 5 blocked them together. The 5 dated from MOTIS,
  ~60 computations a minute in all; the engine does ~3,000 (§ Load test after the engine's audit), so one client at its limit takes
  under 2 %. The 4 computations at once still protect the service.
- Logs: **no IP address and no position** (an IP address is personal data under the GDPR); only time, route,
  status, duration, number of participants and error code. IP addresses live in memory only, for the limits.
  May be revisited.
- Updates of the Docker images (Caddy, MOTIS, the middleware's base): by hand, monthly.
- Bypassing the per-client limit by changing IPv4 address needs real means (commercial VPNs, cloud machines,
  botnets); the global limits protect the machine whatever the number of addresses.
- The thresholds are starting values: they are to be set from a **load test** of the whole chain (response
  time, median and worst; CPU, memory, I/O and storage of each container), raising the number of
  simultaneous computations step by step (1, 2, 4, 8…) with requests drawn from the evaluation groups.

### Load test (2026-11-12; limits kept as they are, decided by the user 2026-12-08)

`middleware/cmd/loadtest` sends the 120 questions of `scripts/load/questions.js` (the 10 evaluation groups x 3 mode
configurations x 4 place types, Tuesday 19:00) straight to the middleware on the server, each request with its own
client address from the benchmarking range 198.18.0.0/15 (so that the per-client limits do not stop it), by steps of
1, 2, 4, 6 and 8 simultaneous clients of 2 min each, then a burst of 20 at once. Times without Caddy, TLS and the
network (~150 ms more for a new connection).

| Simultaneous | Computations a minute | Median | p95 | `busy` | MOTIS CPU (6 cores = 600 %) |
|---|---|---|---|---|---|
| 1 | 36 | 1.3 s | 4.8 s | 0 | 296 % |
| 2 | 52 | 2.0 s | 5.3 s | 0 | 493 % |
| 4 | 59 | 3.7 s | 7.6 s | 0 | 568 % |
| 6 | 58 | 6.2 s | 10.1 s | 8 of 125 | 567 % |
| 8 | 60 | 7.1 s | 11.4 s | 28 of 147 | 567 % |
| 20 at once | | | | 11 of 20 | |

- **MOTIS bounds everything**: one computation already uses ~3 cores (the middleware runs up to 6 MOTIS calls at
  once); 4 computations fill the 6 cores. The middleware itself uses 10–20 % of a core and at most 50 MB; MOTIS at
  most 346 MB.
- **Capacity: ~60 computations a minute.** Beyond 4 at once, waiting only grows. Every `busy` came after exactly
  5.0 s, no error, no timeout; the worst time (12.4 s) stays far from the 25 s per computation.
- Alone, by place type (median): bars and cafés 1.2 s, restaurants 2.5 s, stations 4.5 s (3.3 s on the 16-core PC):
  the stations' estimate is where speeding up would pay most.
- One client at its limit (5 a minute) takes ~8 % of the capacity: about a dozen would be needed to saturate.
- Decided: keep 4 simultaneous computations and the other limits; no CPU or memory cap on MOTIS until another service
  shares the machine.

### Load test with the engine (2026-12-13)

The same test and questions (Tuesday 2026-12-15 19:00), after the engine and every place scored were deployed:

| Simultaneous | Computations a minute | Median | p95 | `busy` |
|---|---|---|---|---|
| 1 | 244 | 0.26 s | 0.44 s | 0 |
| 2 | 391 | 0.34 s | 0.56 s | 0 |
| 4 | 458 | 0.59 s | 0.92 s | 0 |
| 6 | 456 | 0.81 s | 1.27 s | 0 of 918 |
| 8 | 458 | 1.05 s | 1.55 s | 0 of 923 |
| 20 at once | | 1.72 s | 2.74 s (max) | 0 of 20 |

- **Capacity ~460 computations a minute, 7.6 times November's 60**; no `busy` any more, the burst of 20 included (11 of
  20 refused then): beyond 4 at once, requests wait their turn well within the 5 s.
- **MOTIS still bounds the whole** (up to 525 % of the 6 cores, p90 491 %): bike and car times to every place and the
  street paths. The engine uses at most 109 % (p90 91 %) and 287 MB (210 MB idle, limit 512 MB, ~135 MB on the PC); the
  middleware 45 % and 36 MB.
- Alone, by place type (median): bars 0.23 s, cafés 0.21 s, restaurants 0.37 s, stations 0.31 s (November: 1.2, 1.2,
  2.5, 4.5 s).

### Load test with the engine alone (2026-12-14)

The same 120 questions (Tuesday 2026-12-22 19:00), once the engine did everything (bike, car and the paths too), with the
limits lifted (`MAX_COMPUTATIONS=1000`, the engine's memory up to the VM's, no CPU cap), steps of 1 to 32 clients of 2 min,
then a burst of 100; each stage timed (the engine's and the middleware's logs). Report with charts: a private artifact of
the user.

| Simultaneous | Computations a minute | Median | p95 | Engine CPU | Engine memory (max) |
|---|---|---|---|---|---|
| 1 | 418 | 0.15 s | 0.19 s | 224 % | 516 MB |
| 2 | 738 | 0.17 s | 0.21 s | 417 % | 582 MB |
| 4 | 906 | 0.27 s | 0.38 s | 534 % | 718 MB |
| 6 | 930 | 0.40 s | 0.54 s | 566 % | 868 MB |
| 8 | 933 | 0.52 s | 0.71 s | 575 % | 904 MB |
| 16 | 938 | 1.03 s | 1.35 s | 572 % | 1,018 MB |
| 32 | 937 | 1.96 s | 2.66 s | 572 % | 1,203 MB |
| 100 at once | | 5.44 s | 6.52 s (max) | | 1,208 MB |

- **Capacity ~935 computations a minute** (twice the 2026-12-13's), reached at 6 at once: the engine serves one request
  per core, beyond which time is only waiting in front of it. No error in 15,512 computations; the middleware's own work
  ~5 ms a computation.
- **Where the engine's CPU goes**: the bike 60 % (the search toward every place for the times, then the same search again
  for the paths), walking 16 %, the car 12 %, transit 9 %. The paths weigh 38 %.
- **Memory**: each parallel search has its arrays over the graph's ~900,000 nodes (~206,000 since the graph's reduction to
  intersections); once freed, glibc keeps them (an arena
  per thread), so the engine grows with the load and does not shrink: 516 MB with one client, over the 512 MB limit.
- One computation of 14.4 s: one call unanswered for 10 s (the call's timeout), retried 2 s later; the engine itself never
  took more than half a second.
- Decided by the user: the engine's memory to 1.5 GB; **4 computations at once kept** (some room for the machine's other
  services, ~3 % of throughput less); the middleware unchanged. Next: stop the searches once their targets are reached
  (the paths first), and a graph reduced to intersections. Both done the same day and measured locally (`docs/engine.md`
  § Street paths and § The graph reduced to intersections): the same answers, the engine's work per computation about
  halved on the 120 questions, its memory at most 864 → 532 MB; deployed the same evening (§ Load test after the engine's audit).

### Load test after the engine's audit (2026-12-14, evening)

The same 120 questions (Tuesday 2026-12-22 19:00) and steps as the morning's (1 to 32 clients, 2 min each, then a burst
of 100), `MAX_COMPUTATIONS=1000`, the engine at its production memory (1.5 GB) and `pids_limit` raised to 400 for the
test. Engine `e56ceab`: since the morning, the street graphs reduced to their intersections, the paths' searches
stopped at their places, the day's connections kept, the bike and car beside the transit scan. Without the regional
trains: the server had no SNCF feed that day (`/data/current/sncf: no such feed`).

| Simultaneous | MOTIS (2026-11-12) a minute, median | Engine + MOTIS (12-13) | Engine alone (12-14 morning) | Now (12-14 evening) |
|---|---|---|---|---|
| 1 | 36, 1.3 s | 244, 0.26 s | 418, 0.15 s | **1,083, 55 ms** |
| 2 | 52, 2.0 s | 391, 0.34 s | 738, 0.17 s | **1,955, 59 ms** |
| 4 | 59, 3.7 s | 458, 0.59 s | 906, 0.27 s | **2,632, 84 ms** |
| 6 | 58, 6.2 s | 456, 0.81 s | 930, 0.40 s | **2,847, 120 ms** |
| 8 | 60, 7.1 s | 458, 1.05 s | 933, 0.52 s | **2,928, 159 ms** |
| 16 | | | 938, 1.03 s | **2,969, 316 ms** |
| 32 | | | 937, 1.96 s | **3,000, 625 ms** |

(The November and 12-13 tests kept 4 computations at once and went up to 8 clients.) p95 now: 82, 93, 151, 202, 252,
442, 845 ms. Engine CPU (6 cores = 600 %): 173 % with one client, ~540 % from 6 (the morning: 224 % and ~570 %); its
memory at most **634 MB** (morning: 516 MB with one client, 1,203 MB at 32), 367 MB at rest; the middleware ~37 % of a
core. Alone (one client), by place type: bars 55 ms, cafés 53, restaurants 63, stations 50 (12-13: 0.23, 0.21, 0.37,
0.31 s; November: 1.2, 1.2, 2.5, 4.5 s).

- **Capacity ~3,000 computations a minute**: 3.2 times the morning's 935, 50 times November's 60 with MOTIS. Alone, a
  computation takes 55 ms (the morning 150 ms, November 1.3 s). The engine still bounds the whole, its CPU full from 6
  clients on.
- **Where the engine's work goes**: the bike 49 % (its times 32 %, its paths 17 %), transit 24 % (the profile scan done
  twice, for the times and again for the trips: 9 % + 8 %), walking 19 %, the car 8 %; the paths 20 % in all.
- **A call lost in a burst**: in the burst of 100, 18 computations took 12.4 s: their `/v1/times` call got no answer for
  10 s (the call's timeout), then the retry answered in ~100 ms. The engine never received them (reproduced locally: the
  calls sent outnumber the requests the engine logged, by 1 to 4 a burst, always a computation's first call, on a new
  connection). Cause, in `tiny_http` 0.12's thread pool (`util/task_pool.rs`): a thread waiting for work counts as free
  until it wakes up; two connections arriving together both see it free, the second waits in the queue for a thread, and
  every thread is held by a connection the middleware keeps open between calls (the engine has no idle timeout). The
  morning's lone 14.4 s computation was most likely the same. **Fixed in the middleware**: one connection per call,
  closed after it (`DisableKeepAlives`), so a thread is freed after each answer: no loss in 5 local bursts of 100,
  throughput unchanged (1,482 against 1,454 a minute alone, 4,625 against 4,560 at 8, the PC). To deploy.
- Next, already decided: the method in the engine (the trips reusing the times' profile scan: about 8 % of the
  engine's work saved) and the data reloaded without a restart (done since).

### Deployment of the middleware (2026-11-07)

- **Code in this repository**, in `middleware/` (excluded from the Vercel deployment). What the service is: the
  middleware (the intelligence: the engineering choices, zones, representatives), the server's backend (address
  completion, geocoding) and the interface, all designed for this service; they change together, so one repository
  and one CI. A home-made routing engine, if any, would live elsewhere (and the middleware might then move with it).
- **Image built by GitHub Actions**: tests, then build, then push to GHCR, tagged with the commit. The server only
  pulls: deploying is changing the tag in its `compose.yaml`, rolling back is putting the previous one. What runs is
  what was tested.
- **Data coupled to the code**: the places and zones file is built into the image. The algorithms were tested on given
  versions of the data, and that pairing is what is guaranteed. The image is built from the repository's root
  (`.dockerignore` keeps the context to `middleware/` and `data/pois-toulouse.json`), so a change of the file also rebuilds it.
  At start-up the middleware keeps only the candidates (bars, pubs, biergartens, cafés, restaurants, metro and bus
  stations), computes each zone's representative (its member closest to the zone's position, as `debug-motis.js`), and
  refuses to start on a broken file (zone index out of range, a bar without zone, a zone without place…). The answers'
  data version: the file's source dates and the first 12 digits of its SHA-256.
- Caddy kept in front, even for one service: it handles certificates (ACME), HTTP/2, and is the only exposed process,
  apart from the application (a restart or a crash of the middleware does not touch HTTPS), and other services will
  come. Go could serve TLS itself (`autocert`), at the cost of redoing all that.
- Caddy: HSTS, body ≤ 16 KB, `/v1/*` to the middleware on `edge`, 404 for the rest. The middleware: CORS (including
  the `OPTIONS` preflight), the client's IP from Caddy's `X-Forwarded-For` (trusted because only Caddy can reach it),
  a `-healthcheck` mode of its own binary for Docker (the image has no shell). First deployed with `/v1/health` only,
  to validate the whole chain (CI, image, server, Caddy) before the computation.
- Limits: the per-client quotas and the queue belong to the middleware, which knows what a computation costs and
  answers a precise error; Caddy's standard build has no rate limiting (a plugin means building and maintaining a
  custom Caddy). A coarse flood limit common to all services could be added to the proxy later.
- Latency (to do in the page): a `POST` with a JSON body triggers a CORS preflight (`OPTIONS`, one round trip),
  cached by `Access-Control-Max-Age` (browsers cap it: 2 h in Chrome, 24 h in Firefox). A new connection costs
  TCP + TLS (~150 ms measured from 4G, against ~35 ms on an open one). So the page warms the connection: a
  `GET /v1/health` once the form is in use (the connection then stays open for the click, and a server that is down is
  known before the click); `<link rel="preconnect">` alone does not last (unused sockets are closed after seconds).

### Deployment of the engine (decided by the user 2026-12-13)

- **Image built by GitHub Actions** like the middleware's (`.github/workflows/engine.yml`: `cargo fmt --check`, clippy,
  tests, then the image pushed to GHCR, tagged with the commit; Rust 1.100.1 as here, installed by the runner's rustup,
  no third-party action). Base: distroless `cc` (no shell, non-root, with glibc), built on Debian 13 like it. Options:
  a static musl build on distroless `static` (the middleware's base), measured 15–20 % slower per request and 1.4 s
  slower to start (musl's memory allocator); another allocator crate (a dependency, C code). Chosen: glibc. Docker's
  health check runs `engine health` (a plain HTTP request on a socket: no HTTP client in the image).
- **Data**, options: in a volume shared with MOTIS (chosen: the same timetable generation for both engines, rolled back
  together), or in the image (an image a night). The places file is in the image, as for the middleware (the data the
  code was tested on); the middleware checks both hold the same file.
- **New timetables**: the nightly update prepares the engine's data (the unzipped feed and the OSM extract) beside
  MOTIS's import, tests a temporary engine on them, swaps, then **restarts the engine** (options: a restart, a few
  seconds without engine; a hot reload, more code; chosen: the restart). Details in the private repository of the
  machine.
- Not encrypted, no port published: only the middleware reaches it (network `backend`).
- **Deployed 2026-12-13** with the middleware calling it. The nightly update's check, a metro trip tomorrow and three
  weeks ahead, was brought to 10 days ahead the same day (decided by the user): that day's feed had the metro only
  until 31 December (trams and buses until 7 January), and the check blocked the update. Updated every night, 10 days
  ahead is enough.

### The MOTIS client (2026-11-07, removed 2026-12-13)

`middleware/motis.go`. **First the same questions as the page** (decided by the user): the comparison of the proposals
must show identical results before any change is made on purpose, otherwise a difference could not be told apart
from a porting mistake.

- Street times (removed 2026-12-13, all times then coming from the engine): `POST /api/v1/one-to-many`, one participant to many places, 4 h at most, points matched within 250 m
  (car: + 5 min to park, added by the computation). Transit estimate: `POST /api/experimental/one-to-many-intermodal`,
  forward from the participant. Exact trip: `GET /api/v6/plan`, arriving by the meeting time + 10 min, 5 itineraries,
  `detailedTransfers=false`; the best is the page's `bestJourney` (least time from leaving to the meeting time or the
  arrival, whichever is later; at equal time the latest departure).
- Checked 2026-11-07 against a real MOTIS (`motis_integration_test.go`, build tag `integration`, not in CI: it runs the
  page's `transitTrip` through Node on the same pairs): 110 pairs, 95 identical trips to the second, 15 without trip
  on both sides.
- Paths passed on as MOTIS encodes them (Google's polyline format, as the page receives them from Transitous today
  and decodes): about 5 times lighter than coordinates. Line colours kept only when they are `#RRGGBB`.
- **One limit for the whole middleware**: at most 6 calls to MOTIS in flight, every computation together (6 cores).
  MOTIS already queues the calls beyond its threads (`n_threads`, all the cores by default), so a per-computation limit
  would add a second queue; the middleware's own bound keeps work in flight finite, its waiting counted in the
  computation's deadline. A generic, fair queue between computations is later work (the user's).
- Timeouts, two kinds: **10 s per call of the middleware to MOTIS**; a deadline for the whole computation, from the
  visitor's request to the answer (proposed 25 s, under the server's 30 s write timeout). A failed call is tried once
  more after 2 s; an answer that does not fit the question (wrong number of durations) is not retried. Answers over
  16 MB are refused.
- **Cancellation**: each request carries a context, cancelled when the visitor's connection or HTTP/2 stream ends;
  Caddy then cancels its request to the middleware, and the calls to MOTIS stop (no retry once cancelled).
- After the comparison (decided by the user, done 2026-11-08): a participant with transit but without walking may also
  get a trip **entirely on foot, of 15 min at most** (before, such a trip was dropped, so a place 400 m away counted as
  unreachable for a bus/metro-only participant); longer, the place is unreachable for their modes. It is one more
  street call per such participant, and the trip then shows as a walk. And `detailedTransfers=true`: the map also draws
  the walks between two lines. Checked against the page, which keeps `false`: the same 95 trips of 110 pairs and the
  same 90 proposals of 90, so no choice changes; the answer grows by 1 to 4 % raw, at most 1 KB with gzip.
- HTTP: visitor ↔ Caddy in HTTP/2 over TLS; Caddy ↔ middleware ↔ MOTIS in HTTP/1.1 inside the VM. HTTP/3 (QUIC, UDP
  443) would save a round trip on a new connection and survive a phone switching networks; one request per computation
  and the warm-up make that small. Possible later: UDP 443 to open on the box and publish.

### Scores and ranking (2026-11-08)

`middleware/score.go`, as `debug-motis.js` `scorePlaces` and `engine.js` `SCORES`: each participant's fastest mode
among the times known (with transit, the time counts the wait until the meeting time when arriving early, the time
shown does not), then the équitable score; a place someone cannot reach is left out; equal scores keep the candidates' order
(JavaScript's sort is stable: `sort.SliceStable`, tested on 60 places since Go's sort is stable by chance below 12).
Between two modes of equal time, the page's choice depends on the order its answers arrive; the middleware takes the
first of walk, bike, car, transit: same score, only the mode shown may differ.

### The bike in the engine (decided by the user 2026-12-13)

After the load test, MOTIS bounded the service with bike and car times: the bike moves to the engine first, the
closest to walking (rules and measures in `docs/engine.md` § Cycling: 15 km/h, 11 km/h among pedestrians, one-way
streets kept but for contraflow lanes, no stairs). `POST /v1/times` takes an optional `bike` per participant (an older
middleware still works: deploy the engine first). The middleware asks the engine and MOTIS at once (MOTIS for the car
only), which brought a mixed computation from 0.23–0.34 s (the bike added in sequence) to 0.16–0.26 s (0.18–0.28 s with
MOTIS's bike). MOTIS keeps drawing the bike's street path.

### The car in the engine (decided by the user 2026-12-13)

MOTIS's last times for the service: the car moves to the engine (rules and measures in `docs/engine.md` § Driving:
`maxspeed` or a default speed by kind of road, one-way streets, turn restrictions ignored for now, the street reached
on foot at 5 km/h, 60 min at most). Options for the part between a point and its street: at walking speed (chosen by
the user, the car being door to door: it is the walk from the door to the car and from the car to the place), at the
street's speed, or nothing. The 5 min of parking stay in the middleware. `POST /v1/times` takes an optional `car` per
participant (deploy the engine first). The middleware no longer asks MOTIS any time (`StreetDurations` and the
one-to-many call removed): a computation no longer waits for MOTIS, which only draws the street paths once the
proposals are known (a path MOTIS cannot give is left out, as before), so **MOTIS down no longer fails a computation**.
A computation with a car participant: 86–99 ms (0.16–0.26 s with MOTIS's car). The engine's car graph keeps only its
largest strongly connected part (114 places of the hypercentre were otherwise out of reach by car). Against MOTIS's car
times, the engine is 6 % faster at the median, up to 17 % on trips over 20 min (fast roads); neither models
traffic. Options: (a) keep the speeds, (b) lower the fast roads' to match MOTIS, (c) a delay at traffic signals. Chosen
by the user: **(a)** for now. Turn restrictions stay ignored (decided by the user): the engine picks a bar, it is not
a GPS, and implementing them (a graph whose nodes are the segments) to measure their effect is not worth it.

### Street paths in the engine (decided by the user 2026-12-13)

The engine draws the street paths (`docs/engine.md` § Street paths): each Dijkstra remembers the node each node was
reached from, so the path drawn is the trip timed, one search per participant and mode for every place shown (MOTIS:
one `/plan` per pair). Chosen by the user: a new route `POST /v1/paths` (not `/v1/trips` widened: its shape is
transit's), called with the trips once the proposals are known; **one leg per trip**, as MOTIS's (not walk, drive,
walk for the car: the page does not change); and the transit trips' walks along the streets too (straight lines until
then). The answers' sizes are measured (`docs/engine.md`); whether the paths cost too much is for the next load test.
The middleware no longer calls MOTIS: `motis.go`, its client, `MOTIS_URL` and `runAll` are removed, the JSON client's
tests run on the engine's client. A path the engine cannot give leaves the trip without legs, as before; the footer
credits our own engine instead of MOTIS.

### Regional trains in the engine (decided by the user 2026-12-14)

The engine reads the SNCF's feed beside Tisséo's, so that trips may take the TER (`docs/engine.md` § Regional trains,
with the measures). Options and choices: several feeds loaded by the engine, the others cut to the box of the first
one's stops and their ids prefixed (rather than a merging script, one more step with its own failures in the nightly
update); the days served are Tisséo's, the trains when their feed has them (rather than only the days both cover, where
a failure on the SNCF's side would close the service); at least 5 min for any change toward a train (rather than the walk
alone, which let a bus at Portet catch a train 1 min after a 3 min walk); stations not yet candidate places. The feed is
downloaded each night with Tisséo's (data only: no new service called by the page nor by the API; the footer and
`data/README.md` credit the SNCF, ODbL). One request of 10 people: +1 ms.

### Every place scored, the zones for diversity (decided by the user 2026-12-13)

With the engine, every place's walk and transit times are exact and come in one call: the first round of the method by
zones no longer estimates anything, and judging a zone by its representative only loses (K27 of `kesako.js`: the
representative 14 s past the T + 10 min limit, its zone dropped though another of its bars was the best of the city;
`docs/evaluation.md` § Every place scored). Options: (a) keep the method; (b) judge each zone by its best place; (c)
score every place and keep the zones only for the diversity of the proposals and their presentation. Chosen by the
user: **(c)**. `middleware/zones.go`:

- every place of the type scored: walk and transit (and bike and car since 2026-12-13) from the engine (one call), car
  (and bike) until then from MOTIS (one one-to-many call per participant and mode, to every place: up to 1,779 for
  stations);
- the proposals: down the ranking, a place is kept if its zone has none yet and it is at least 500 m from those
  kept; a zone is judged by its best place only (left out, its other places are too: a proposal is always its
  zone's best place);
- each proposed zone shows its 5 best places (instead of the representative and 4 places farthest first), the others
  listed; the trips of those places asked in one `POST /v1/trips`. The order stays the times' (the trips have the same
  times; a place whose trip is not found leaves its zone).

The zones' representative is gone from the middleware. The answer's format does not change. Measured on the 30 groups:
the method loses nothing against every place scored (30 of 30), 60–75 ms a computation in walk and transit, 0.18–0.28
s with bike or car (16-core PC).

### The method by zones (2026-11-08, replaced 2026-12-13)

`middleware/zones.go`, as `debug-motis.js` `scoreZones`: every zone's representative estimated (street times, one
call per participant and mode; the transit estimate, one forward search per transit participant leaving 60 min before
the meeting time), ranked; the 20 best exact, 20 more at a time while fewer than 3 zones 500 m apart are kept; then up
to 4 other places of each kept zone, farthest first, exact; the zones best first by their best place. A failure of
MOTIS fails the computation (as the page; to revisit). **Stations** (decided by the user 2026-11-08): each station is
a zone of its own (no second round), instead of the page's former method around the barycenter; to measure against it
with `scripts/eval`.

- **Same proposals as the page**: `zones_integration_test.go` (build tag `integration`) runs the page's `scoreZones`
  through Node and the middleware on the same MOTIS: the 10 evaluation groups x 3 mode configurations x bars, cafés,
  restaurants, next Tuesday 19:00: **90 questions, 90 identical** (zones, places, order, scores), 2026-11-08.
- A bug found by Go's race detector and fixed before any use: two street modes of one participant wrote the same map
  from two goroutines. Calls now keep their results apart and are written once all are done; CI runs `go test -race`.
- Time of the middleware alone (16-core PC, MOTIS local, 6 calls at once, 3 or 4 participants on walk + transit):

  | Place type | Estimated | Whole computation | of which the estimate |
  |---|---|---|---|
  | Bars | 161 | 0.96–1.21 s | 0.5 s |
  | Cafés | 109 | 0.94–1.11 s | |
  | Restaurants | 581 | 1.80–2.15 s | 1.3 s |
  | Stations | 1,779 | 3.16–3.55 s | 2.8 s |

  The estimate dominates and grows with the places estimated (~1.5 ms each): MOTIS's one-to-many-intermodal routes the
  walk from each point to its nearby stops. The 60 exact journeys take ~0.25 s; street times 0.1–0.2 s. The page took
  1.8 s for bars (`docs/evaluation.md`). To measure on the server (6 cores, shared). Possible gain, not decided: for
  stations, MOTIS's one-to-all (the times at every stop from one search) instead of the per-point estimate; for zones,
  precomputed walks from each representative to its stops.

### The page on the middleware (decided by the user 2026-11-08)

- **No fallback**: when the server does not answer, the page says the service is unavailable for a while, as soon as
  the warm-up call fails (before the click). No visitor key any more; the server's uptime is to be monitored.
- **The former code goes**: the engines and their keys (`engine.js`, `ors.js`, `transitous.js`, `tisseo.js`, `motis.js`,
  `debug-motis.js`, `keys.js`) and the trial's relays (`api/`); `scripts/eval` goes through the API.
- **No debug view** for now: it served the development; debugging will be local, when working on a home-made engine
  or a better estimate.
- **No settings card**: its score, engine, candidate count and keys have no object any more.
- **One place type at a time** (decided by the user 2026-11-08: one goes to a bar or to a restaurant, not to both): four
  exclusive choices in the form, as the API takes one `placeType`.
- Wired 2026-11-08: `js/api.js` (the calls and the French messages of the error codes), `js/answer.js` (from the form to
  the question, from the answer to what is shown; polylines decoded there). No progress bar any more: a line of text
  while the server computes (about 1 to 3 s). The connection is warmed up (`GET /v1/health`) at the first use of the form.
  The page still loads the places file for the instant address search. On the developer's machine the dev server relays
  `/v1/` to the API (`API_URL`), which accepts only the site's origin. The answers carry each place's address, for the
  links and the share button.

### The page "Comment ça marche" (decided by the user 2026-12-09)

How the tool works, for visitors: `comment-ca-marche.html`, linked from the navigation (on phones, on the welcome
only) and the footer of every page. Options weighed: (1) Markdown as the source and a script with a Markdown library
as a development dependency, the page committed; (2) the same with a converter written by hand; (3) HTML alone as the
source. Chosen: (1). The author writes in Markdown (`docs/kesako.md`); `scripts/build-explainer.mjs` (marked, like
ESLint a development tool) writes the page, so the site keeps no dependency and no build step, and no Markdown
converter is rewritten. A unit test fails while the page is not current. The page loads nothing from a third party.

Images (decided by the user 2026-12-09): at first the figures' scripts wrote PNG to `docs/img/` and the build converted
the ones the article used to WebP in `assets/img/comment-ca-marche/`, so every figure was kept twice (4.4 MB of PNG for
1.7 MB of WebP), plus frames the article did not show. Options: (1) keep both, the PNG as a lossless original; (2) the
scripts write WebP straight where the page serves them, and the article points there (GitHub shows WebP too). Chosen:
(2), one copy and a build that only writes HTML; the originals are not kept, a figure is redrawn by its script. Each
image is the smaller of lossy (quality 82) and lossless WebP (`scripts/webp.js`, `webp.py`): neither always wins. A
test fails on an image of the folder the article does not use.

### A domain of its own: onsevoitou.fr (decided by the user 2026-12-15)

The tool leaves the author's personal domain (`rendez-vous.gresset-bourgeois.fr`, API `api.rendez-vous.…`) before being
shared widely.

| Choice | Options | Taken, and why |
|---|---|---|
| Address of the page | `onsevoitou.fr`, or `www.` | **`onsevoitou.fr`**: shorter to say and type; `www` redirects to it. It is the only new origin CORS allows |
| DNS of the API | A dynamic record of its own; a CNAME to the author's existing one | **Its own**, kept current from the server: a CNAME would tie the new domain to the author's in public DNS. Cost: one more DNS credential |
| Name of the tool | "Rendez-vous", or the domain's | **"On se voit où ?"** on the pages: one thing to remember. The repository, the images and the code keep `rendez-vous` |
| The author's name on the pages | Everywhere, footer only, legal notice only | **Legal notice only**, with `contact@onsevoitou.fr`. The link to GitHub stays, so this is discretion, not anonymity |
| The old addresses | Cut, or kept for a while | The page redirects permanently (308) to the new one; the old API name and origin are **kept during the switch**, for the pages already open, then removed |

Order, so that nothing is ever down: the API answers on both names and accepts both origins; the new domain serves the
page; the page calling the new API goes live; only then does the old address redirect.

### What search engines and shared links read (2026-12-15)

Each page names its own address (canonical), its icons, and the title, description and image a messaging app shows for its link
(Open Graph); `robots.txt` and `sitemap.xml` list the pages. The image is drawn by `scripts/build-site-images.mjs` rather
than a screenshot of the page: readable at a small size, and no map tiles, which would need OpenStreetMap's credit in it.
Nothing is sent to anyone: no analytics. The words of the page itself are left for after the other cities.

### Faster checks before production (decided by the user 2026-12-15)

Vercel publishes the page once the browser tests pass: 3 min to 3 min 30 at each push, of which about 2 min of tests and
30 to 80 s of installing browsers, even when only the engine or the docs had changed.

| Choice | Options | Taken, and why |
|---|---|---|
| The three browsers | One after the other on one machine, side by side, or fewer browsers | **One machine each, at once**: same tests. Safari stays: two layout tests failed there only (2026-12-08), and it cannot run on the author's machine |
| Pushes without the page | Always test, or skip | **Skipped** when only `engine/`, `middleware/` or the docs changed (46 of the last 80 commits). The list names what is skipped, so an unknown folder runs the tests. Compared with the last commit of `main` whose checks all passed, not the previous push: a push of docs after a broken page must not let that page go live |
| The browsers on GitHub's machines | Installed at each run, with a limit, with several attempts, or Playwright's own image | **Playwright's image** (pinned, the version of `package-lock.json`): ready in 20 to 30 s on 9 runs although it weighs 990 MB. Installing them took 15 to 92 s and hung four times in two days; cutting and starting again worked but cost 2 min 30 |

The job `browser-tests`, which Vercel waits for, keeps its name and gathers the result.

Measured with the image (2026-12-15, 3 runs each): Chrome about 1 min, Firefox 1 min 15 to 1 min 25, Safari about 1 min 35, which sets
the total.

### Feedback (decided by the user 2026-12-09)

Visitors write a feedback easily: an optional rating out of 5 (stars), a comment, and, if they want, the state of the
page sent with it, so that the author can replay what they saw. The first piece of the "report mode" (CLAUDE.md).

- **Where in the page**: a link "donner un avis" in the footer of every page (`/#avis`: from another page, the tool opens
  with the dialog; the hash is then removed, a reload does not open it again), and a button "Un avis sur ce résultat ?"
  under the results. Both open the same native `<dialog>` (`js/feedback.js`): stars (radio buttons; a click on the
  chosen one takes it back), a comment (2,000 characters at most), a box **not ticked by default** "Joindre les
  positions et le résultat" with a warning (positions are often homes, sometimes other people's: join them only with
  their agreement) and a folded list, in words, of what is sent, which follows the box. A rating or a comment is needed.
- **What is sent**: the rating, the comment, phone or computer (the layout, no user agent). With the box ticked: the
  participants placed (position, modes, people; not the addresses typed, which only describe the positions), the place
  type and meeting time, and when a result is shown, the question as asked, the **answers as received** (the
  proposals', and the places of a zone asked since) and the place chosen. Positions are **not rounded**: the replay must
  be exact.
- **The size** (options: (A) the page sends the answer back, the body limit raised on this route only; (B) the server
  keeps each answer in memory for a while, the page sending its id). Chosen: (A). The service stays stateless and keeps
  nobody's positions in memory for a feedback that will mostly never come; an answer is 8 to 220 KB raw (measured
  2026-11-08), so the route takes up to **512 KB** (Caddy: `request_body` per path; the other routes keep 16 KB). The
  answer sent back could be forged: it would only mislead the author. It is decoded **strictly into the server's own
  types** (unknown fields refused at every depth), its indices checked, then stored as such, never interpreted.
- **Where it is stored** (options: (1) the middleware, files on the server; (2) a Vercel function and a mail service;
  (3) GitHub issues). Chosen: (1). No new service, the positions never leave the author's machine. (2) would bring
  server code to Vercel and a third party; (3) would publish positions (public repository). One JSON file per feedback
  in `FEEDBACK_DIR` (a Docker volume, the container's file system staying read-only), named by the time received and a
  random suffix; written apart then renamed (never half-written). No SQLite: a Go dependency for a few files that `ls`,
  `jq` and `scp` read. Unset or not writable, the route answers `503 feedback_unavailable`, the rest works.
- **No notification** (options: none and `scp`; an e-mail by SMTP; a push service). Chosen: none for now: the author
  fetches the files over WireGuard (`scp`, home-server runbook).
- **Bounds** (`middleware/feedback.go`): per client **10 an hour and 20 a day** (same counting as the computations;
  a refused feedback is not counted); at most **2,000 files or 200 MB** in the directory, beyond which every feedback
  is refused as unavailable and the log says the storage is full, so that nobody can fill the disk; strict validation
  as for a question, but lenient where a feedback needs it (any number of participants up to 10, maybe without modes,
  people up to 1,000, a meeting time maybe past). Nothing of a feedback in the logs (the request line only).
- **Retention: 6 months**: the middleware deletes older files at start-up and every day (by the time in their name);
  the copies fetched by the author are deleted the same way (home-server runbook). In `legal.html`: the legal basis is
  the visitor's consent (the box, not ticked by default), the retention, and erasure on request.
- **Replay** (`scripts/replay-feedback.js`): `list` shows every feedback of a directory; `show <file>` prints one, then
  starts the dev server with `REPLAY=<file>` on port 3002 (the usual one, 3001, may be running), which adds `/__replay.js` to the tool's page before its scripts. The page
  then places the participants where they were, picks the place type and meeting time and, with a result, sets its
  clock back to when it was shown and answers the API's calls with the answers carried: the visitor's result, not a new
  computation (the timetables change). `window.__rendezVousReplay`, which the page reads, is never set on the site.
  Strangers' files: shape checked, text printed without control characters, names escaped as for any answer. Later:
  "recompute and compare" (the same question on the same weekday to come, the differences shown).

### MOTIS on the server (2026-11-07, removed 2026-12-13)

Once the engine computed every time, trip and path (2026-12-13), MOTIS left the server; it stays on the author's PC as
the oracle of the measures. The nightly update keeps the same steps for the engine alone: download, check, unzip
into a `next` generation, a temporary engine on `next` must find a metro trip Capitole → Ramonville tomorrow and 10
days ahead, then `next` becomes `current` (and `current` `previous`), the engine restarts and must report healthy,
else it rolls back; no import any more (seconds instead of minutes). The history follows.


- Image `ghcr.io/motis-project/motis:2.11.4`, the version of the local evaluation, so results stay comparable.
- Configuration of `docs/evaluation.md` (Tisséo GTFS, OpenStreetMap extract of the Tisséo area, 40 days,
  transfers walked on streets, `onetomany_max_many: 4000`), **plus geocoding and reverse geocoding**, for the
  measure below. No tiles, no web interface: only the API.
- The import (input files → routing data, ~123 MB) runs apart from the server, which reads only its result.
  `first_day: TODAY` makes the 40 days start at the import, so the import must be redone regularly even
  without a new GTFS.
- Measured at rest: ~77 MB of memory (its data is read from files on demand, through the system's cache).
- Timetable update (done 2026-12-08, after the copied GTFS expired on 2026-12-02 and the service found no transit
  trip for six days). Tisséo regenerates its feed every night and it covers only about 5 weeks, so it must be taken
  at least weekly. A nightly timer (05:00, run at the next start when the server was off) downloads the feed, checks
  it (zip, files, at least 14 days of timetable), and imports it when it changed or the last import is over 7 days
  old, into a `next` copy of `current` (only the timetable part is redone, ~1 min) while the server keeps running.
  A temporary MOTIS on `next` must find a metro trip Capitole → Ramonville tomorrow and 10 days ahead (21 until 2026-12-13); only then
  `current` becomes `previous` (the only older generation kept: past timetables are useless) and `next` becomes
  `current`, MOTIS restarts (a few seconds without service), and the same test on the service rolls back if it
  fails. Failures and silences (no successful run for 3 days) are e-mailed by an external monitoring service, which
  receives only the failed step's name. OpenStreetMap by hand for now.

### Geocoding: IGN or MOTIS (2026-11-07, to measure)

- The instant local search of places stays in the browser (speed, tuned ranking: aliases, typos, metro first).
- To measure: MOTIS geocoding (OpenStreetMap addresses) against the IGN Géoplateforme on real addresses. If
  OSM's house numbers are good enough around Toulouse, IGN is dropped (one third party less; what is typed
  then goes to the author's server only). Its cost: one request to the server per keystroke for addresses,
  and no address completion when the server is down.
- Which IGN endpoint (decided by the user 2026-12-09): `/search` with `autocomplete`, not `/completion`. The latter
  lost a word being typed ("4 place guy her" found nothing, "4 place guy" found the address). Measured by
  `scripts/geocode-compare.js`, 41 addresses and places typed letter by letter: the expected suggestion is shown
  after 61 % of the keystrokes against 45 %, and found at the end in 37 cases against 36. Both filter on
  Haute-Garonne and take the same data (BAN, BD TOPO), so it is no new third party. Lost: "place wilson" (the
  Place du Président Thomas Woodrow Wilson), which only `/completion` found. The same script will serve for the
  comparison with MOTIS.

### No map tiles on the server (2026-11-07)

The page keeps loading OpenStreetMap's raster tiles from the visitor's browser (`js/map.js`). MOTIS's tiles
are vector tiles for its own interface (Leaflet would need a plugin), and serving them would add 0.5–2 MB
of traffic per visit through a home connection. OSM's tile usage policy is to check if the audience grows.

### Places per city (settled 2026-12-15: one file per city, served by the API, below)

The places file is ~490 KB as served for the Toulouse area: fine in the browser. For other cities it may
grow too big: load one file per city, or move the search to the server (a request per keystroke). To decide
when a second city comes.

### Other cities and self-hosting (decided by the user 2026-12-15)

Goal: announce the tool to the French-speaking community and let anyone host it for their city, by configuration only.

- **What is tied to Toulouse leaves the code for a configuration**, before adding any city; Lyon is the test that the
  mechanisms generalize.
- **One TOML file per city, read by the engine only**: comments and typed values, the fields checked by a Rust `struct`;
  rather than JSON (no comments), YAML (guesses types) or a schema language (one more tool). It describes the territory
  and its data, nothing about the form: the engine tells any client what it needs (name, area, days, credits).
  Written 2026-12-15: `cities/toulouse.toml`, every field in `cities/README.md`, read by `engine serve` and at each reload.
- **One middleware for all the cities**, sending each question to its city's engine: one domain, one certificate, one set
  of limits; the isolation that matters is the engines'. The page is one site with a choice of city. Done
  2026-12-15 (§ The middleware serves several cities, § The page shows several cities).
- **The data's update becomes a command of the engine** (`engine update`), instead of the server's private script and the Node
  and osmium ones: hosting a city then needs the image only. More crates accepted for it (zip, HTTPS).
- **The engine watches its data folder** (every minute) and loads a new version by itself, instead of being told by
  `POST /v1/reload`: the update and the routing share only the folder, so whoever hosts chooses what runs the update
  and how often (a second container, a cron, by hand), several copies of an engine follow alike, and the one serving keeps
  no Internet access and a read-only folder. Ruled out: the route opened to other containers (a secret, each copy to
  call), a restart (the service cut 5 s on Toulouse, 26 s on Paris, measured on the PC), the update run by the serving
  engine (Internet and write access for it; possible later on top of this).
  Done 2026-12-15 (`engine/src/data.rs`: the folder; `engine/src/server.rs`: the watch). Deployed 2026-12-16 with a new
  folder beside the former one; the server's nightly timer runs the image's `update` in a container removed afterwards.
- **The checks of new timetables work for any city**, in place of a metro and a train trip named in the script: the
  files whole, 14 days ahead at least, the engine really loaded on them, then, for each of the next 10 days, the same
  date compared in the version served (so that a public holiday is not an alarm): no mode gone (the metro missing
  after a date, seen 2026-12-13), and **at least 20 % of the trips there were** (the user's figure; 50 % proposed).
  The network's feed refused: nothing changes, an alert; another's: the one served is kept, an alert. An option
  forces a real change through. Timetables at each update, the OSM extract and the places once a month.
  Done 2026-12-15 (`engine/src/update.rs`, steps in `docs/engine.md` § The update of the data). Alerts
  go to an optional address, `NOTIFY_URL`, called on success or failure as the server's script did (decided by the user).
  HTTPS by `ureq` with `rustls` and the certificate authorities inside the binary: the image has neither curl nor
  certificates to rely on; it costs about 46 crates with `zip`'s and takes the binary from 2.8 to 8.1 MB (6.6 stripped, as in the image). `rustls`'s default
  cryptography (`aws-lc`, in C) was kept rather than set up another by hand. The same program serves and updates, but the one
  serving never calls this code.
- **The streets, places and zones made by the engine too**, instead of `scripts/regenerate-places.sh`, `build-places.js` and
  `build-zones.js` (Node, osmium, unzip), removed once the result was the same (`docs/engine.md` § The streets and
  places). Decided by the user 2026-12-15:
  - the streets kept as a small `.osm.pbf` the engine writes: a standard format, the rules still applied at the load;
    rather than a format of our own, as MOTIS has (a little quicker to load, but to be made again whenever the engine
    changes it; possible later as a cache beside), or the region's whole extract (15 s more at each start);
  - addresses still from the IGN's service (nothing to configure); rather than the BAN's files by département. It
    fails: the places served are kept;
  - made again after 30 days, or when the city's file changes what they depend on; refused with less than 80 % of the
    places of a type, or of the streets (stricter than the timetables': a month changes little, and there are no
    public holidays);
  - stops without a station grouped by name within 300 m: Lyon's buses have none.
- **The places file served by the API** first; a search on the server to consider with Paris, whose file is too big.
- **One engine per city**, rather than one engine holding several: simpler, and a city that fails, restarts or reloads
  does not touch the others; each one takes its own memory (measured on the PC the same day, unchanged engine, at most: Toulouse
  581 MB, Lyon 841 MB, Paris and its inner suburbs 2.6 GB).
- **Two repositories**: the engine and the middleware in one, the page in the other. Split last, once Lyon
  works: until then each change of the interface would need two commits.

### The middleware serves several cities (decided by the user 2026-12-15, done the same day; deployed 2026-12-16)

`ENGINES=toulouse=http://engine:8091,lyon=http://engine-lyon:8091`: nothing else names a city in the middleware
(`middleware/city.go`).

- **The city in the path** (`POST /v1/toulouse/proposals`, `/v1/toulouse/place`), rather than a field of the question:
  readable in the logs, and an unknown city is a plain `404 unknown_city`. `/v1/proposals` and `/v1/place` remain, for
  the pages already open: they mean the first city of `ENGINES`. To remove once the new page is live and those closed.
- **What it knows of a city comes from its engine** (`GET /v1/city`: area, time zone, days of the timetable), instead of
  constants: asked at the start, every 5 s until the engine answers, then every minute (a new timetable changes the
  days). A meeting time is refused outside the timetable rather than 30 days ahead. An engine that says another city's
  id than `ENGINES` is refused: a wrong address would otherwise propose the places of another city.
- **`GET /v1/cities`** lists them for the page, in the order of `ENGINES`, with the engine's words and `available`,
  false once an engine no longer answers. One that never answered since the start is left out (its name is unknown).
- **An engine down stops its city only**: the others answer, its own questions get `503 engine_unavailable`, as before.
- **`GET /v1/{city}/places`**: the places file for the address search, instead of a copy deployed with the page. The
  middleware keeps it compressed in memory (0.5 MB for Toulouse, 0.9 MB for Lyon), asks it again only when its
  version changes, and answers without its engine. The browser keeps it and checks each time (`ETag`, `no-cache`: an
  empty `304` when nothing changed). Rather than the version in the address and a file kept for ever: one
  small request more a visit, after the page is shown, but never an old file and nothing to pass around.
- **The limits are the service's**, not each city's: the cities share the machine.
- **A feedback carries its city** (`state.city`; without it, the first one), and no longer depends on an area: being told
  out of it, or an engine down, are worth a feedback too.

Measured on the PC with both engines (2026-12-15): the middleware 14 MB, Toulouse's engine 455 MB and Lyon's 643 MB
after their first questions; two participants, bars: 32 ms in Toulouse, 115 ms in Lyon (the first question of the day).

Deployed 2026-12-16 in this order: the engine first (the former one has neither `/v1/city` nor `/v1/places`), then the middleware with
`ENGINES`, which is required: it stops at once without it.

### The page shows several cities (decided by the user 2026-12-15, done the same day; deployed 2026-12-16)

- **One address per city**, `/lyon`, rather than `?ville=lyon`: easier to share, better for search engines. One rule of
  `vercel.json` sends any address of one word to the page when no file has it, so a new city needs nothing here; an
  unknown one shows the default city at `/`. Another host needs the same rule.
- **`/` is the city chosen last** on this browser (`localStorage`, the page's only use of it, told by `legal.html`), else
  the first of `ENGINES`. Following a link to a city does not change it. Choosing a city opens its address: the form
  starts again, its positions meaning nothing elsewhere.
- **The choice is in the sentence** that says what the tool does ("…pour tout le groupe, à Toulouse"), where a list
  replaces the name once several cities are served; a browser's own `<select>`.
- **Nothing of a city is in the page's code**: name, center, area, time zone, credits and places come from the API. The
  center is the median of its candidate places, computed by the engine. The search of addresses: `docs/pipeline.md` § 2.
  Still Toulouse's, in the HTML: the title, the description and the shared link's, left to the work on search engines.
- **Cost**: two requests as the page opens (the cities, ~1 KB; the places, 0.5 to 0.9 MB once per version), on the home
  server, the places coming from Vercel before. The service down, the page opens without its city, says so at the first use and asks again.

Deployed 2026-12-16, the server's side first. The page needs the middleware's new routes, and a push on `main` puts it online:
push up to the commit before the page's, deploy the engine and the middleware, then push the rest.

### What the service depends on

The home connection (Orange, public IPv4 not guaranteed fixed: a dynamic DNS record follows it), the domain's
DNS (OVH), Let's Encrypt for the certificate, Vercel for the page, OpenStreetMap for the tiles, and each night the
timetables' publishers (Toulouse Métropole's open data for Tisséo's, the SNCF's on transport.data.gouv.fr). Self-hosting
on a residential line: no contract clause found allowing or forbidding it; a non-commercial, low-traffic
service is assumed acceptable.

### Former engines (until 2026-11-08)

The page computed itself with Transitous, Tisséo and openrouteservice before the middleware. Kept for reference:

- Size of the API answers (measured 2026-10-30, Capitole -> avenue de l'URSS; no change decided):
  Transitous `/plan` ~210 KB raw, ~31 KB gzip (a computation, 3 participants x 8 places: ~750 KB
  downloaded, ~5 MB of JSON parsed); 45 % alerts (no parameter to drop them in the MOTIS spec), 24 %
  walking `steps`; `detailedLegs=false` gives 130 KB raw / 14 KB gzip (scores intact, coarse paths).
  Tisséo `journeys.xml` 89 KB, not compressed (a computation: ~4.3 MB); mostly walking streets and
  WKT; no slimming parameter known (their developer documentation not checked). openrouteservice not
  measured (no key here); `instructions: false` would drop the unused turn-by-turn steps. Possible
  work: `detailedLegs=false` for the scoring calls, then a detailed call per participant for the shown
  place only (+P calls on the shared Transitous quota); ORS `instructions: false`. The user's view:
  little to gain in practice; the real limit is that Transitous and Tisséo seem not to offer selecting
  the fields needed (not checked in detail). The home server would return only those, compressed.
