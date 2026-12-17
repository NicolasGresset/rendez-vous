# Architecture: the choices and their reasons

What the service is made of, and why. `docs/pipeline.md` follows a computation step by step, `docs/engine.md` describes the
engine's algorithms and their measures, `docs/evaluation.md` measures the proposals.

## Overview

The page asks one question, with the participants, and gets one complete answer. Everything is computed on the server; the
browser only calls the IGN Géoplateforme for addresses and OpenStreetMap for the map's images.

```mermaid
%%{init: {"look": "classic", "theme": "base", "themeVariables": {"lineColor": "#4F7F68", "edgeLabelBackground": "#FFFFFF"}}}%%
flowchart TD
    page["<b>Page</b><br/>form, map, results, search of places"]
    proxy["<b>Web server</b><br/>HTTPS"]
    mw["<b>Middleware</b> (Go)<br/>validation, limits, city, local times, feedback"]
    e1["<b>Engine of a city</b> (Rust)<br/>trips, scores, zones, paths"]
    e2["<b>Engine of another city</b>"]
    page -- "one question, one answer" --> proxy
    proxy --> mw
    mw --> e1
    mw --> e2
    classDef service fill:#FFFFFF,stroke:#2F5D4A,stroke-width:2px,color:#1F2933
    class page,proxy,mw,e1,e2 service
    linkStyle default stroke:#4F7F68,color:#1F2933
```

- **Page**: static files, no framework, no build step. The form, the map, the results, the instant search of places. No
  routing, no scoring.
- **Middleware**: what makes the service robust in front of the Internet. It knows no place and computes no trip.
- **Engine**: one per city, everything in memory, reachable by the middleware only.

## All the logic on the server

At first the page computed everything in the browser, calling public routing services. Options: a filtering relay in front
of a routing engine, the page keeping the method; or a server answering one question. Chosen: **the server**. One network
call instead of dozens, a single route to validate, and no key to ask visitors for. No progress streaming: an answer is quick
enough.

When the server does not answer, the page says so, as soon as its first call fails, before the visitor clicks. No
fallback on another service.

## A home-made engine, in Rust

The service first used [MOTIS](https://github.com/motis-project/motis), an excellent general engine. It bounded everything
(~60 computations a minute), mostly because it routes the walk from each destination to its stops at every call, although that
walk does not depend on the time. The targets here are known beforehand: their walks can be computed once, and all the
participants' searches go toward the same places. The gain expected was algorithmic, not from the language.

- **Language**, options: Go (already the middleware's), Rust, C++ (no memory safety), Python (too slow for this without
  extra libraries). Chosen: **Rust**, also to learn it; Go would likely have been fast enough.
- **Scope**: walking and public transport first, then cycling, driving, and the paths drawn on the map. MOTIS is no longer
  called by the service; it remains the reference the engine is checked against.
- **Interface**: HTTP and JSON. Set aside: gRPC (code generation in two languages), a binary format (the exchange is
  negligible against the computation).
- **Simultaneous requests**: the data does not change once loaded and is shared without locks; each request has its own
  working memory.

The rules of each mode, their options and their measures are in `docs/engine.md`.

## Two programs, the method in the engine

Options, once the engine computed everything:

1. One Rust program. But facing the Internet takes timeouts, a graceful stop, bounds on every input and time
   zones, which neither Rust's standard library nor the small HTTP server used here provides; a larger HTTP stack means about a
   hundred crates.
2. The middleware keeps the method (candidates, score, zones) and asks the engine for times, then trips, then paths.
3. Go keeps what makes the service robust; the engine takes the whole computation, behind one route.

Chosen: **3**. The places file is in the engine only, so two services can no longer hold different versions; one call
instead of three, the exact trips reusing the searches of the times; the method in one language, tested without a network. Go
was chosen for the middleware for its HTTP server, its JSON and its time zones in the standard library, its strict types,
and the single static binary it gives.

The answers of the former chain and of the new one were compared byte for byte on 321 questions: identical. Moving
the method made a computation a little shorter (39 → 34 ms, one at a time on a 16-core PC).

## The method

### Every place scored

The first method estimated each zone by one representative place, then computed exact times for the best ones only, since
each time was expensive. Once the engine made every time exact and cheap, options: keep it; judge each zone by its best place;
score every place, the zones serving only the proposals' diversity and presentation. Chosen: **every place scored**. Judging
a zone by one place could lose the best place of the city; this loses nothing, and it is simpler to explain.

- Down the ranking, a place is proposed if its zone has no proposal yet and it is at least 500 m from those kept. Three
  proposals.
- Each proposed zone shows its best places. The trips to its others are computed when one is chosen (`POST /v1/place`).
- A station is a zone of its own.

### One score

The mean time per person, plus half of what the longest trip has above the mean. Two scores were offered at first, this one
and the mean alone; one is enough: it says that the question was thought through, without asking a newcomer to pick a metric.
Changes of line do not weigh in it: raw times are easier to understand.

### Zones

Places of a kind at most 5 minutes apart on foot, made beforehand with the places, since they do not depend on the question
(`docs/evaluation.md` § Clusters). The walks between places come from the engine, at 5 km/h.

## API contract

`POST /v1/{city}/proposals`: versioned, so that the format can change without breaking open pages.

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

No string from a visitor is trusted: every field is typed, bounded or taken from a closed list, and anything else is
refused with a fixed error code (`{"error": "invalid_time"}`) that never echoes the input (`middleware/validate.go`). An error
about a participant carries their index, so that the page can point at their card.

| Field | Rule |
|---|---|
| `meetingTime` | Exactly `YYYY-MM-DDTHH:MM`, the city's time (the server handles daylight saving), minutes 00, 15, 30 or 45, between now and the end of the city's timetable |
| `placeType` | `station`, `bar`, `cafe` or `restaurant` |
| `participants` | 2 to 10 |
| `lat`, `lon` | Finite numbers inside the city's area and 0.1 degree around it (its engine's `startArea`) |
| `modes` | Non-empty, no duplicate, among `walk`, `bike`, `car`, `transit` |
| `people` | Integer, 1 to 15 |
| Anything else | Unknown fields refused; body at most 16 KB |

The answer (`middleware/answer.go`) is complete, so that the page needs no file to show it, and indirect: places and zones
in tables, the proposals as indices into `places`.

| Field | Content |
|---|---|
| `meetingTime` | As asked |
| `proposals` | Each kept zone's best place, best first (indices into `places`) |
| `zones` | The kept zones: `name`, `kind`, `places` (their scored places, best first, indices into `places`), `others` (the zone's places without times: `id`, name, category, position; scored when chosen, by `POST /v1/place`) |
| `places` | `id`, `name`, `category`, `lat`, `lon`, `street`, `postcode`, `city` (when known), `zone` (index into `zones`, absent for a station), `score` (seconds, lower is better), `trips` |
| `trips` | One per participant, in the question's order: `mode` (the fastest), `seconds` (scored: with transit, the wait until the meeting time when arriving early), `travel` (shown: door to door), `departure` and `arrival` (transit only), `legs` |
| `legs` | `mode` (MOTIS's names, kept by the engine: `WALK`, `BIKE`, `CAR`, `BUS`, `SUBWAY`, `TRAM`…), `from`, `to`, `departure`, `arrival` (a street leg arrives at the meeting time), `path` (Google's polyline and its precision), and for a line `line`, `headsign`, `color` (`#RRGGBB` only), `stops` |
| `data` | The places file's source dates and the first digits of its SHA-256 |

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

Errors of the computation: the engine down, `503 engine_unavailable`; the deadline passed, `504 timeout`; nobody can
reach any place, `200` with empty lists; a visitor who left gets nothing, and the work stops.

**`POST /v1/{city}/place`**: the trips to one other place of a proposed zone, chosen in the page. Computing every place of the zones
at once would mean up to 86 restaurants, and not offering them would drop a wanted feature. The body is the question plus
`"place": "<id>"`, which must be a place of a zone of the type asked, else `400 invalid_place`. The answer:
`{"place": {id, name, category, lat, lon, reachable, score, trips}, "data"}`; unlike a proposal, someone may not reach the
place: then `reachable` is false, `score` absent and that participant's trip `null`.

`GET /v1/cities`, `GET /v1/{city}/places`: below, The middleware serves several cities. `POST /v1/feedback`: below, Feedback.

## Security of the API

The API is public: anyone can call it, not only the page.

- **Limits** per client, on computations, places, files and feedback, and a bound on the computations at once for the whole
  service (`middleware/limits.go`). They are wide enough for several people behind one address, and refusals say when to try
  again. Bodies and times are bounded too.
- **Strict input**, above. Errors expose nothing internal.
- **Privacy**: positions are sent by `POST` over HTTPS, so they never sit in an address or an access log. No IP address and no
  position in the logs: only the time, the route, the status, the durations and the number of participants. IP addresses
  live in memory only, for the limits.
- **Isolation**: only the web server is exposed; the engines are on a private network that only the middleware reaches. Minimal images, without
  a shell, run as an ordinary user on a read-only file system.
- CORS allows the site's origin only. It protects visitors, not the server: `curl` ignores it.

## Load test

`middleware/cmd/loadtest` sends the 120 questions of `scripts/load/questions.js` (10 groups x 3 configurations of modes x 4 place
types, a Tuesday at 19:00) straight to the middleware, with 1 to 32 clients at once, 2 minutes each. On a PC with 6 cores:

| At once | MOTIS: a minute, median | Engine for walking and transit | Engine alone | Engine after its audit (2026-12-14) |
|---|---|---|---|---|
| 1 | 36, 1.3 s | 244, 0.26 s | 418, 0.15 s | **1,083, 55 ms** |
| 2 | 52, 2.0 s | 391, 0.34 s | 738, 0.17 s | **1,955, 59 ms** |
| 4 | 59, 3.7 s | 458, 0.59 s | 906, 0.27 s | **2,632, 84 ms** |
| 8 | 60, 7.1 s | 458, 1.05 s | 933, 0.52 s | **2,928, 159 ms** |
| 16 | | | 938, 1.03 s | **2,969, 316 ms** |
| 32 | | | 937, 1.96 s | **3,000, 625 ms** |

- **~3,000 computations a minute**, 50 times the service with MOTIS. The engine bounds the whole, its processor full from 6
  clients on; the middleware uses a third of a core.
- The audit's gains: street graphs reduced to their intersections, searches stopped once every place is reached, the
  day's connections listed once and kept (`docs/engine.md`).
- **Where the engine's work goes**: cycling 49 %, public transport 24 %, walking 19 %, driving 8 %.
- **Memory**: 367 MB at rest, 634 MB at most.

## The engine's data

### `engine update`

A command of the engine downloads, checks and prepares a city's data (`docs/engine.md` § The update of the data), rather than
scripts in other languages: hosting a city then needs the image only.

- **New timetables are checked for any city**, without a trip named beforehand: the files whole, 14 days ahead at least, the engine
  really loaded on them, then each of the next 10 days compared with the same date in the version served, so that a public
  holiday is not an alarm: no mode gone, and at least 20 % of the trips there were. The network's feed refused: nothing changes. Another
  feed's: the one served is kept. An option forces a real change through.
- **Streets and places** made again every 30 days, or when the city's file changes what they depend on; refused with less
  than 80 % of the places of a type, or of the streets.
- **The streets kept as a small `.osm.pbf`**: a standard format, the rules still applied when loading. Rather than a format of
  our own (a little quicker to load, to be made again at each change) or the region's whole extract (15 s more at each start).
- **Addresses** from the IGN's service, with nothing to configure, rather than national files by département. If it fails, the
  places served are kept.

### A new version taken without a restart

The engine looks at its data folder every minute and loads a new version beside the one served, then switches: requests under way
finish on the old data. A version that does not load changes nothing. Options: a restart (the service cut for a few seconds), a route
to call (a secret to share, each copy of an engine to call), the update run by the serving engine (which would then need the
Internet and write access). Chosen: **watching the folder**: the update and the service share nothing else, so whoever hosts
chooses what runs the update and how often.

Measured with two clients asking all along: 20 changes of version, 2,949 requests, none failed, 96 ms at most. Memory stays level
only if each load runs on a thread of its own, with the memory freed given back afterwards (`engine/src/live.rs`): glibc keeps
freed memory for the thread that took it.

### Regional trains

Several timetables can be combined. The first is the city's network, whose days are the ones served; the others are cut to the
area of its stops (`docs/engine.md` § Regional trains). Merging the files beforehand would be one more step, with its own failures.

## Deployment

- **Images built by GitHub Actions**: tests, then build, then push, tagged with the commit. Deploying is changing a tag, rolling
  back is putting the previous one: what runs is what was tested.
- **Middleware**: a static binary, nothing else in the image.
- **Engine**: on a base with glibc. A static build with musl was 15 to 20 % slower per request, because of its memory allocator.
- Both answer a health check of their own, the images having no HTTP client.
- A new connection costs several round trips: the page opens it at the first use of the form (`GET /v1/health`), so that it
  is ready for the click.

## Other cities and self-hosting

Goal: anyone can host the tool for their city, by configuration only.

- **One TOML file per city, read by the engine only** (`cities/`): comments and typed values; rather than JSON (no comments) or
  YAML (guesses types). It describes the territory and its data, nothing about the form: the engine tells any client
  what it needs.
- **One engine per city**, rather than one for several: simpler, and a city that fails, restarts or changes its data does not touch the
  others. Each takes its own memory, at most: Toulouse 581 MB, Lyon 841 MB, Paris and its inner suburbs 2.6 GB.
- **One middleware for all of them**: one domain, one certificate, one set of limits.

### The middleware serves several cities

`ENGINES=toulouse=http://engine:8091,lyon=http://engine-lyon:8091`: nothing else names a city in the middleware
(`middleware/city.go`).

- **The city in the path**, rather than a field of the question: readable in the logs, and an unknown city is a plain `404
  unknown_city`. The routes without a city mean the first of `ENGINES`, for the pages opened before.
- **What it knows of a city comes from its engine** (`GET /v1/city`: area, time zone, days of the timetable), asked every
  minute. An engine that says another city's id than `ENGINES` is refused: a wrong address would otherwise propose the places of another
  city.
- **`GET /v1/cities`** lists them for the page, with `available`, false once an engine no longer answers.
- **An engine down stops its city only.**
- **`GET /v1/{city}/places`**: the places, for the address search. Kept compressed in memory (0.5 MB for Toulouse, 0.9 MB for Lyon)
  and asked again only when their version changes. The browser keeps them and checks each time (`ETag`).

### The page shows several cities

- **One address per city**, `/lyon`, rather than `?ville=lyon`: easier to share. One rule of `vercel.json` sends any
  address of one word to the page, so a new city needs nothing there; an unknown one shows the default city.
- **`/` is the city chosen last** on this browser (`localStorage`, its only use), else the first of `ENGINES`.
- **The choice is in the sentence** that says what the tool does, where a list replaces the name once several cities are served.
- **Nothing of a city is in the page's code**: name, center, area, time zone, credits and places come from the API.

## Addresses

- **Places** (bars, stations, shops, companies…) are searched in the browser, instantly and with typos, in the city's file.
- **Street addresses** come from the IGN Géoplateforme, its `/search` route rather than `/completion`, which lost a word being typed:
  on 41 addresses typed letter by letter, the expected suggestion is shown after 61 % of the keystrokes against 45 %
  (`scripts/geocode-compare.js`). For any city, the search keeps to the départements of its places, then to its area
  (`docs/pipeline.md` § 2).

## The map's images

OpenStreetMap's own, loaded by the visitor's browser. Serving them would add 0.5 to 2 MB per visit to the server's
traffic. Their usage policy is to be checked if the audience grows.

## Feedback

Visitors can leave a rating, a comment and, if they tick a box, the state of the page, so that their result can be replayed
as they saw it.

- **In the page**: a link in every footer and a button under the results open the same native `<dialog>` (`js/feedback.js`). The
  box is **not ticked by default**, with a warning: positions are often homes, sometimes other people's. A folded list says in words
  what is sent.
- **What is sent** with the box ticked: the positions (not the addresses typed), modes and people, the place type and meeting time, and the
  **answers as received**, sent back by the page. Keeping each answer on the server for a while would have meant keeping the positions of
  everyone for a feedback that mostly never comes. The positions are not rounded: the replay must be exact.
- **Stored** as one JSON file each on the server (`middleware/feedback.go`). Set aside: a mail service (a third party), GitHub
  issues (positions made public), a database (too much for a few files). Decoded strictly into the server's own types, bounded in number
  and size, never interpreted.
- **Deleted after 6 months.** The legal basis is the visitor's consent (`legal.html`).
- **Replayed** by `scripts/replay-feedback.js`: the dev server shows the page with the answers carried by the file, without a new computation,
  since timetables change.

## The page "Comment ça marche"

Written in Markdown (`docs/kesako.md`) and turned into a page by `scripts/build-explainer.mjs`, with a library used in
development only: the site keeps no dependency and no build step. A test fails while the page is not current. It tells the method of its
time, with MOTIS and estimates, on purpose.

## Checks before production

Vercel publishes the page once the tests pass. The three browsers (Firefox, and phone-sized Chrome and Safari) run at once, in
Playwright's own image, which is quicker and safer than installing them at each run. They are skipped when only the engine, the middleware or the
docs changed since the last commit whose checks all passed (`scripts/page-changed.sh`); comparing with the previous push could let a broken
page go live.

## Shared links and search engines

Each page names its own address, its icons, and the title, description and image a messaging app shows. The image is drawn by
`scripts/build-site-images.mjs` rather than taken from the page: readable at a small size, and without map tiles, which would need their
credit in it. No analytics.
