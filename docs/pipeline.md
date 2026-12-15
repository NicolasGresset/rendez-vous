# Rendez-vous — processing pipeline

How the meeting point finder turns participants into proposed places. The page (`index.html`, `js/`, static, on Vercel)
collects the participants and asks **one question** to the service's API; the server (`middleware/`, Go, on the author's
home server, behind Caddy) computes with the home-made engine (`engine/`, Rust: walk, transit, bike and car times, trips and
street paths) and answers. Architecture, API contract and the reasons of
each choice: `docs/architecture.md`. No key, no settings and nothing stored in the browser.
How it works, for visitors: the page `comment-ca-marche.html` (static, no call).

Participants have no name field (removed 2026-10-29): they are "participant 1, 2…", with a color each,
shown as a disc in their color with their number (the label is kept for screen readers). The
proposals are numbered pins (map, legend, results), so that places and people do not look alike;
the chosen place is orange, and a pin without a number when it is not a proposal (another place of its
zone); the other places of the chosen place's zone are small grey pins.

People per participant (2026-10-29): after the modes, a chip (a person icon and 1) opening a
stepper − [n] +, folded again when the focus leaves it with one person (1 by default; the API accepts 1 to 15 and says so
beyond), for a team or a company leaving from one place with the same modes (people going another way: a second
participant at the same place). Every person counts as one in the mean time; the longest trip does not depend on the
people. Shown as ×n next to the participant's disc on the map and in their trip. 2 to 10 participants with a position.

One place type at a time (stations, bars, cafés or restaurants: one goes to a bar or to a restaurant, not to both), and a
meeting time among the next 24 hours' quarter hours (from the one already begun, the city's time): a time already past today
means tomorrow, with tomorrow's timetable; only the list says so, by a mark at midnight (`slots.js`). The results: the 3 proposals (each a zone's best place, with the zone as
context), each participant's trip as one line (mode, time, lines taken) and its steps folded under "Voir l'itinéraire"
(a click anywhere on the card folds or unfolds them), the paths on the map, and the zone's other places, folded, any of
them computed when chosen.

A change to a participant or to the place type makes the result stale, also during a computation: its call is cancelled
(`js/cancel.js`, one `AbortSignal`), nothing of it is shown. While the server computes (about 1 to 3.5 s), a line of text
says so. The API's refusals become messages in French (`js/api.js`): too many computations (with the wait), a busy
service, a computation too long, a time gone by, a participant outside the area, a service unavailable.

Feedback (2026-12-09, `js/feedback.js`, `docs/architecture.md` § Feedback): "donner un avis" in the footer of every
page, "Un avis sur ce résultat ?" under the results; a dialog with an optional rating (5 stars), a comment and a box,
not ticked by default, joining the participants' positions, modes and people, the place type and meeting time and the
answers shown. `POST /v1/feedback`, one file per feedback on the server, kept 6 months; replayed in the page by
`scripts/replay-feedback.js` without any call.

Phones (screen 768 px wide at most, 2026-12-08, `js/steps.js`): one screen at a time, (0) a welcome saying what the
tool does and an "Essayez !" button (which opens the connection to the service), (1) the participants (two cards by default, three
on computers, so that the screen fits without scrolling) and a "Suivant" button (two placed at least), (2) place type and meeting time, (3) the proposals, then the map (the result is a place to
share). Each screen is a history entry, so the phone's back button goes back a screen; on screens 2 and 3 one back
button at the same place, above the screen ("← Participants", "← Lieu et horaire"), and "Étape n sur 3" on its right.
No card frames there (one block per screen, the width for its content); the transport modes are icons (their names on
computers), on one line with the people chip down to 360 px with the system's font at 125 %. Text 16 px on phones;
every text color at 4.5:1 at least on its background (WCAG AA, `tests/unit/contrast.test.mjs`), trip cards tinted
with 10 % of the participant's color. Nobody is placed with a click on the map on phones (the map is shown with the
results only); computers show everything at once, the map beside the form. The "Suivant" and "Trouver le lieu" buttons look ready (blue)
only when they can be used: two participants placed at least, and for the computation the service answering (its
health checked at the first use of the form, again at the next use after a failure); otherwise they look disabled
(`aria-disabled`) but stay clickable and say why.

The diagrams are [Mermaid](https://mermaid.js.org/) code: GitHub renders them, and any
Mermaid editor (e.g. https://mermaid.live) can display or export them.

Legend used in the diagrams:

- **blue**: a call over the network
- **green**: the city's places (`places.json`)
- **orange**: algorithm choice
- **grey**: user input

## 1. Overview

```mermaid
flowchart TB
    classDef api fill:#DBEAFE,stroke:#2563EB,color:#0C1A2E
    classDef local fill:#DCFCE7,stroke:#15803D,color:#0C1A2E
    classDef algo fill:#FFEDD5,stroke:#EA580C,color:#0C1A2E
    classDef user fill:#F1F5F9,stroke:#7A90AA,color:#0C1A2E

    subgraph OFFLINE["engine update, every month (engine/src/build/)"]
        direction TB
        GEOFABRIK[("Geofabrik<br/>OSM extract Midi-Pyrénées")]:::api
        OSMIUM["extract.rs: the city's area,<br/>amenity / office / shop / craft features<br/>(and its streets, for the engine)"]:::algo
        OSMPLACES["mod.rs:<br/>named features with a kept category (§ 6);<br/>same name within 300 m merged;<br/>short / former names as aliases"]:::algo
        GTFS[("Tisséo GTFS<br/>data.toulouse-metropole.fr")]:::api
        STOPS["stations.rs:<br/>stop areas, metro if a metro line stops,<br/>else bus; tram / cable car only dropped"]:::algo
        REVCSV[("IGN Géoplateforme<br/>reverse/csv, bulk")]:::api
        ADDR["address of every place: OSM address<br/>when it has a street, else nearest BAN address,<br/>'près de' beyond 30 m"]:::algo
        ZONES["zones.rs (the engine's walks):<br/>bars, cafés, restaurants grouped into zones<br/>within 5 min on foot"]:::algo
        GEOFABRIK --> OSMIUM --> OSMPLACES
        GTFS --> STOPS
        OSMPLACES --> MERGE["one list"]
        STOPS --> MERGE
        MERGE --> REVCSV --> ADDR --> ZONES
    end

    ZONES --> DATA[("places.json, the engine's and, through<br/>GET /v1/{city}/places, the page's<br/>~17,400 places, one category each;<br/>candidates and their zones")]:::local

    subgraph BROWSER["In the browser (js/)"]
        direction TB
        INPUT["Participants (2 to 10): position, modes, people<br/>Place type (one), meeting time (next 24 h, quarter hours)"]:::user
        SEARCH["2. Address search"]
        RESULT["Results: proposals, trips, paths on the map"]
        INPUT --> SEARCH
    end

    subgraph SERVER["Home server (Docker), behind Caddy"]
        direction TB
        MW["middleware (Go): validation, limits,<br/>3. method by zones, score, answer"]:::algo
        ENGINE[("engine (Rust)<br/>walk, transit, bike, car, paths,<br/>Tisséo and SNCF GTFS + OSM extract")]:::api
        MW --> ENGINE
    end

    DATA --> SEARCH
    DATA -->|"built into the image"| MW
    INPUT -->|"POST /v1/{city}/proposals"| MW
    MW -->|"answer"| RESULT
```

## 2. Address search (search.js, geocode.js, autocomplete.js, participants.js)

```mermaid
flowchart LR
    classDef api fill:#DBEAFE,stroke:#2563EB,color:#0C1A2E
    classDef local fill:#DCFCE7,stroke:#15803D,color:#0C1A2E
    classDef algo fill:#FFEDD5,stroke:#EA580C,color:#0C1A2E
    classDef user fill:#F1F5F9,stroke:#7A90AA,color:#0C1A2E

    TYPE["User types<br/>in an address field"]:::user
    TYPE -->|">= 2 chars, instant"| LOCAL["Local search: typed words<br/>(accents / case ignored, split on apostrophes)<br/>against name, aliases, former names,<br/>category label + synonyms, city;<br/>stop words optional, every other word required;<br/>typos tolerated from 4 letters (1) and 8 (2);<br/>sorted word index: only the places of the<br/>most selective word are scored (all if it<br/>matches > 25 %), ~0.4 ms on a PC"]:::algo
    LOCAL --> JSON[("GET /v1/{city}/places<br/>loaded once the page is shown; words per field<br/>and sorted word index built then, ~16 ms")]:::local
    LOCAL --> RANK["Rank: places found without typos first,<br/>then score rounded down,<br/>then metro > others > bus,<br/>then distance to the located participants<br/>(the city's center if none), then shortest name; max 5"]:::algo
    TYPE -->|">= 3 chars, 250 ms debounce"| COMPLETION[("Géoplateforme search, autocomplete<br/>addresses (BAN) + points of interest (BD TOPO)<br/>with their category, in the places' départements,<br/>those out of the city's area left out, max 6<br/>(not /completion: it loses a word being typed)")]:::api
    RANK --> LIST["Suggestions:<br/>local places first, then addresses"]
    COMPLETION --> LIST
    LIST -->|"choice"| POS["Position recorded<br/>(field framed in green)"]:::user

    GEO["'ma position actuelle'"]:::user --> BROWSERGEO["Browser geolocation"]
    BROWSERGEO -->|"at once"| POS
    BROWSERGEO -->|"then"| REVERSE[("Géoplateforme reverse<br/>1 call, label only")]:::api
    REVERSE -.->|"address shown when it arrives"| POS
    MAPCLICK["Click on the map<br/>(active participant)<br/>or drag of a participant's<br/>point (computers only)"]:::user -->|"at once, exact point"| POS
    MAPCLICK -->|"then"| REVERSE
```

The city (`city.js`, 2026-12-15): as it opens, the page asks `GET /v1/cities`, then shows the city of its address (`/lyon`),
else the one chosen last on this browser (local storage), else the first. Its name in the page is a list to choose from
when several are served. The map's and the searches' center, the time zone, the credits and the places come from there.

The Géoplateforme knows no area, only départements: the page gives those of 1 % at least of the city's places (from their
postcodes: 31; 01, 38 and 69 for Lyon), asks 20 results and shows the first 6 within the area where one may start.
Measured 2026-12-15 letter by letter: the expected address or place is among the 6 after

| | Toulouse, 41 texts (558 keystrokes) | Lyon, 21 texts (284) |
|---|---|---|
| One département, as before (31; 69) | 60.8 % | 66.5 % (nothing in the Ain, such as Miribel) |
| **The places' départements, then the area** | **60.8 %** | **64.8 %** (Miribel found) |
| No département, 50 results around the center, then the area | 45.5 % | 51.1 % |

and none shown is refused by the API afterwards: in Toulouse, 139 of the suggestions shown before were out of its area.

Placing on the map: the *active* participant (highlighted card, named above the map) is the one
whose card was focused or touched last; at load, the first one. Once it is placed, by a suggestion,
"ma position actuelle" or the map, the next participant without a position becomes active, none if
all are placed, and none once the computation starts, so that a click on the result map moves
nobody. A single click waits 300 ms: a double click (or double tap) only zooms. Clicks on the
participants' and places' points do not reach the map. A participant's point is
a disc in their color with their number, as in their card (no permanent label). On computers
(`pointer: fine`), it can be dragged (by hand, written when it was a circle marker, which Leaflet
does not drag); not on touch screens, where it would fight with panning. The map does not recenter
after a map placement.

Score of a place (constants at the top of `search.js`, starting values to tune):

- each typed word keeps its best match over all fields: quality × field weight;
- quality: whole word 3 (also for an abbreviation: `st` = `saint`), start of a word 2, start of a
  word with typos 1 (see below), only when the place has no word equal to it or starting with it;
- weight: name 1, alias 0.8, category label or synonym 0.6, city 0.6, former name 0.3;
- + 2 when the name starts with the whole query, + 1 when every required word matches in the name;
- stop words (le, la, les, l, de, du, des, d, au, aux) add their match but may match nothing,
  unless the query has only stop words.

Sorted word index: every distinct word of every field (~11,300) with the places that have it,
built in the browser right after the data file. Shipping it precomputed would add ~100 KB
(brotli) to download, slower than building it below ~16 Mbit/s. A typed word finds its places by
binary search; only the places of the most selective required word are scored. Same results as
a scan of every place (checked on 830 queries); ~0.4 ms per keystroke on average on a PC instead
of ~3 ms, and never slower: a very common prefix (one letter, "to" for Toulouse) falls back to the scan.

Typos: a typed word of 4 letters or more may start a word with 1 typo, from 8 letters with 2 (a
letter replaced, added or removed, or two neighbouring letters swapped: optimal string alignment
distance to a start of the word, so that a word still being typed matches). Shorter words get
none: with 3 letters and 2 typos almost every word matches. Places matched only through a typo
come after every place found without one, whatever their score (otherwise "la cale" put "Les
Caves de la Maréchale" before "Le Cale Pain", the stop word adding its whole-word match). The
typo search walks the sorted word index as an implicit trie, with no extra memory but the number
of first letters each word shares with the next one (one byte per word): one row of distances
per letter, kept while the next words share the letters, and every word sharing a start skipped
once that start decides. Measured 2026-10-30 on a PC over 1,000 typed words with one random typo:
0.08 ms per word (0.5 ms at worst) with 1 typo, 0.27 ms (1.3 ms) with 2; same words as a distance
computed over every word (400 checks); a keystroke costs ~0.3 ms more on average. About 30 words
and 250 places per typed word with 1 typo, 480 and 3,800 with 2, hence the thresholds. Measured
earlier (2026-10-29, bench not kept): counting a swap as one typo catches 13 % more typos for the
same cost; a deletion index (SymSpell) would take 24–32 MB and 0.2–0.6 s to build, for 0.1 ms
less. Not done: phonetic matching ("jores" for "jaures", two typos at 5 letters; declined).

## 3. Computation (middleware/zones.go)

```mermaid
flowchart TB
    classDef api fill:#DBEAFE,stroke:#2563EB,color:#0C1A2E
    classDef local fill:#DCFCE7,stroke:#15803D,color:#0C1A2E
    classDef algo fill:#FFEDD5,stroke:#EA580C,color:#0C1A2E

    START(["Question: participants, place type, meeting time T"]) --> VALID["Middleware: validation (validate.go): types, bounds,<br/>Tisséo area, quarter hours; then the limits<br/>per client and for the service (limits.go)"]:::algo
    VALID -->|"one call: engine POST /v1/proposals"| GROUPS["Engine (method.rs): candidates, every place of the type,<br/>each in its zone (a station alone)"]:::algo
    DATA[("places.json<br/>loaded by the engine at start-up")]:::local --> GROUPS

    subgraph FIRST["Every place scored, exactly"]
        STREET[("Engine::times, once: every participant's walk<br/>(90 min at most; 15 min for transit without walk),<br/>transit, bike (90 min) and car (60 min, + 5 min to park)<br/>to every candidate of the type, exact")]:::api
    end
    GROUPS --> FIRST
    FIRST --> RANK1["Each participant's fastest mode,<br/>score, ranking"]:::algo

    RANK1 --> KEEP["Proposals: down the ranking, a zone's best place<br/>if no proposal is in its zone nor within 500 m"]:::algo
    KEEP --> SECOND[("Each proposed zone: its 5 best places;<br/>their transit trips, Engine::trips at once<br/>(arriving by T + 10 min, shortest time from leaving to T or arrival)")]:::api
    SECOND --> FINAL["Score = (mean per person + longest) / 2;<br/>zones best first by their best place"]:::algo
    FINAL --> PATHS[("Street paths of every scored place:<br/>Engine::paths at once, 1 search per participant and mode")]:::api
    PATHS --> ANSWER["Answer, times from T: proposals, zones (their places,<br/>the others without times), each trip with its legs;<br/>the middleware turns the times into the city's time"]:::algo

    ANSWER -.->|"the visitor chooses another place of a zone"| PLACE["POST /v1/place (engine /v1/place): that place's<br/>street times, exact transit, score, paths"]:::algo
```

Times of the whole computation, measured on a 16-core PC with the engine and MOTIS local (3 or 4 participants, walk +
transit, 2026-12-13, every place scored): 60 to 75 ms whatever the place type; with bike and car participants 86 to
99 ms (0.18 to 0.28 s while MOTIS gave the car's times).
Before the engine (MOTIS alone): bars ~1 s, restaurants ~2 s, stations ~3.3 s, the estimate being most of it
(`docs/architecture.md` § The method by zones); from outside on the server: 1.6 to 3.5 s with the network.

## 4. Calls of one computation

With `P` participants and `T` participants who may take transit:

```mermaid
sequenceDiagram
    autonumber
    participant U as User
    participant B as Browser
    participant C as Caddy + middleware
    participant E as engine

    U->>B: first use of the form
    B->>C: GET /v1/health (opens the connection, says if the service answers)
    U->>B: Trouver le lieu
    B->>C: POST /v1/proposals
    C->>E: /v1/proposals (the whole method: times, trips of the places shown, street paths)
    C-->>B: proposals, zones, trips (zstd or gzip)
    B-->>U: proposals, trips, paths on the map
    opt the user chooses another place of a zone
        B->>C: POST /v1/place
        C->>E: /v1/place (the engine checks it is a place of a zone of the type)
        C-->>B: its trips
    end
    opt the user sends a feedback
        B->>C: POST /v1/feedback (rating, comment; the state if the box is ticked)
        C-->>B: ok (one file written on the server)
    end
```

| Call | Per computation | Limit |
|---|---|---|
| `GET /v1/health` | once per page, at the first use of the form | not logged when it answers |
| `POST /v1/{city}/proposals` (`/v1/proposals`, the first city's, for the pages opened before) | 1 | per client 50 a minute and 1,000 a day (IPv4 address or IPv6 /64); 4 computations at once for the service |
| `POST /v1/{city}/place` (`/v1/place`, the same) | 1 per other place of a zone chosen | per client 300 a minute and 3,000 a day |
| `GET /v1/cities`, `GET /v1/{city}/places` | 1 of each as the page opens | places file: per client 60 a minute and 2,000 a day |
| `POST /v1/feedback` | 1 per feedback sent | per client 10 an hour and 20 a day; body ≤ 512 KB; 2,000 files or 200 MB stored at most |
| Engine of the city (from the middleware only) | 1 `/v1/proposals` (or `/v1/place`); besides, `/v1/city` every minute | 4 calls at once (one per computation), 10 s each, the computation 25 s; a refusal (400) not asked again |
| Géoplateforme search | 1 per pause while typing (≥ 3 chars) | 50 a second per IP address (IGN, 2026) |
| Géoplateforme reverse | 1 per "ma position actuelle", map click or drag of a point | 50 a second per IP address, with search (IGN, 2026) |

A computation's answer weighs 8 to 220 KB raw, 3 to 19 KB compressed (measured 2026-11-08). The engine's trips draw the
walks along the streets, the rides along their line (`shapes.txt`, cut between the two stops); the engine draws the street paths
of walk, bike and car too.

Links of the chosen place (no call until followed): its OpenStreetMap page (`openstreetmap.org/node/…`
for an OSM feature, a marker at its position for a Tisséo stop) and a Google Maps search (name and
address, so that Google shows the place's own page; position for a stop). "Partager le lieu" sends
name, address, meeting time and the OpenStreetMap link to the system share sheet (`navigator.share`), or
copies them to the clipboard where there is none (most computers).

## 5. Data sources and licences

| Data | Source | Licence / policy |
|---|---|---|
| Bars, restaurants, companies, shops, schools… | OpenStreetMap via Geofabrik, extract of 2026-10-28 | ODbL |
| Metro stations, bus stops | Tisséo GTFS, 2026-11-02 | ODbL |
| Place addresses | OpenStreetMap, else IGN Géoplateforme (Base Adresse Nationale), 2026-11-02 | ODbL / Licence Ouverte |
| Walk, transit, bike, car, paths | the home-made engine on the Tisséo GTFS and the SNCF's (its trains in the Tisséo box: the TER; both updated every night) and an OpenStreetMap extract | ODbL |

The places file's dates are in its `sources` field (and in every answer of the API, `data.sources`).
| Map tiles | OpenStreetMap | tile usage policy |

## 6. Place categories

`engine update` makes the file (`engine/src/build/`, `docs/engine.md` § The streets and places) from the city's configuration
(`cities/`), every month, as `places.json` in the city's data folder; the API gives it to the page. `data/pois-toulouse.json` is
a copy of Toulouse's for the tests and the scripts, not deployed.

Every place of `data/pois-toulouse.json` has exactly one `category` code; the French label of
each code is in the file's `categories` table. The code depends on where the place comes from
(`engine/src/build/categories.rs`):

| Source | How the code is set | Examples |
|---|---|---|
| Tisséo GTFS stop area | `metro` if at least one metro trip stops at one of its stop points, else `bus` if a bus trip does; stop areas served only by tram or cable car are left out | `metro`, `bus` |
| OpenStreetMap feature with a `name` | the first tag present among `amenity`, `office`, `shop`, `craft` (in this order) that is kept, written `key=value` | `amenity=bar`, `office=company`, `shop=bakery` |

OSM tags kept:

- `amenity`: only a listed set of values people look for by name (bar, restaurant, school,
  pharmacy, bank, café, town hall, cinema…); benches, lockers, chargers… are dropped, and the
  next key is tried.
- `office`, `shop`, `craft`: every value except `shop=vacant`.

Labels: a listed code gets its own label (`office=company` → "entreprise"); an unlisted
`office`, `shop` or `craft` value gets the key's label ("bureau", "commerce", "artisan").
The code always keeps the precise OSM tag, so a label can be refined later without
regenerating the file's codes.

Candidates: the service only proposes `amenity=bar`, `pub`, `biergarten` (the page's "bars"), `amenity=cafe` ("cafés"),
`amenity=restaurant`, `metro` and `bus` places (`placeCategories` in `middleware/data.go`); every other place is for the
address search only. Only candidates keep their OSM or GTFS `id` (the API names a place by it); the ids of the other
places would weigh a quarter of the file.

Duplicates: within one source, the same name (accents and case ignored) closer than 300 m is
one place, whatever its categories: it takes the category first in the order bar, restaurant,
metro, bus, other amenities, office, shop, craft, and the position and address of its best
described feature (an address, then a node rather than a building). An OSM `amenity=bus_station`
named like a Tisséo stop area within 300 m is that stop area and is dropped. Other OSM places
named like a nearby stop (a school, a church, a clinic) stay apart: the stop is named after them.

Fields (generation normalizes them, the browser only reads them):

| Field | Presence | Content |
|---|---|---|
| `id` | candidates only | OSM `node/…`, `way/…`, `relation/…` or Tisséo `stop_area:…` |
| `category` | always | code, see above |
| `name` | always | as written in OSM or the GTFS, trimmed only (capitals are often real acronyms) |
| `lat`, `lon` | always | node, mean of a building's outer ring, or stop area position; 5 decimals |
| `street` | ~17,200 | house number and street, street type capitalized |
| `postcode`, `city` | all but 2 | commune in its BAN spelling, without CEDEX; CEDEX or missing OSM postcodes replaced by the BAN one |
| `addrSrc` | with an address | index in the top-level `addressSources` table (`["osm", "ban"]`), not read by the page. `osm`: the place's own OSM street; `ban`: the nearest BAN address (bulk reverse geocoder), or, when none is found, only the postcode and city of the nearest one within 500 m (no street) |
| `near` | some `ban` | the BAN address is more than 30 m away ("près de") |
| `aliases` | ~700 | OSM `short_name`, `alt_name`, `official_name` (split on `;`) |
| `oldNames` | ~140 | OSM `old_name`, kept apart: it sometimes names the previous business at the address |
| `zone` | bars, cafés, restaurants | index in the top-level `zones` table |

Zones (`engine/src/build/zones.rs`, the last step), one
kind at a time (bars, cafés, restaurants): complete linkage, so that no two places of a zone are more than 5 min apart on foot, either
way, with the engine's walking times (the walks of at most 5 min between the candidate places,
the times the service shows; MOTIS's until 2026-12-14) (no chaining: it runs away, `docs/evaluation.md` § Clusters); lone
places are zones of one. Top-level `zones`: `[{ kind, name, lat, lon }]`, the position of the representative,
the place closest to the zone's centroid. Names, automatic: a lone place's own name; otherwise the metro station or bus stop closest
to the representative; several zones on one stop: the closest to it keeps the name, the others
take their most represented street not taken yet (ties in alphabetical order), else the stop and a number.
149 zones of bars (35 of 3 places or more, 18 of 2, 96 of 1; largest 10), 99 of cafés (31, 13, 55; 15),
532 of restaurants (140, 124, 268; 42) (with MOTIS's times: 161, 109 and 581). Used by the service (`middleware/zones.go`, § 3): the middleware loads the file
at start-up, keeps the candidates, and refuses to start on an inconsistent one. Every place is scored; a proposed zone shows its 5 best places
with their trips (until 2026-12-13: the representative and 4 places farthest first, `docs/evaluation.md` § A maximum
of places). The others are listed without a trip: choosing one asks `POST /v1/place`, without changing the proposals.
