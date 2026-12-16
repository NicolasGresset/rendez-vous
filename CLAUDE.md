# Notes for Claude Code sessions

Rendez-vous: meeting point finder for the Toulouse area. GitHub `NicolasGresset/rendez-vous` (public),
deployed by Vercel from `main`. Called "On se voit où ?" on its pages, at `onsevoitou.fr`, since the switch of 2026-12-15 (below, Open topics);
the repository, the images and the code keep `rendez-vous`. A project shown on the author's site gresset-bourgeois.fr (repository
`NicolasGresset/portfolio`, where it was born: history before 2026-10-30 says "location page", "site").
This file is excluded from the deployment (`.vercelignore`) but versioned on GitHub.

## Working rules

- UI text in French; code, names, comments, logs and docs in English (`legal.html` is in English).
  PEP8 for any Python.
- Never hard-code or commit keys; never print secret values (redact `.env`).
- List methodological choices (scoring, candidates, time handling, data sources, new external
  services) with trade-offs and ask before coding them. The user likes to measure and test before deciding.
- Commit often on `main`; **push only when the user asks** (each push triggers a Vercel deploy).
- Keep `docs/pipeline.md` (Mermaid diagrams, API calls, data sources) and `README.md` up to date with every change.
- Record every architecture decision with its options and reason, when it is taken (asked by the user 2026-11-07): the
  service's in `docs/architecture.md` (public: no IP address, nothing on the machine's defences), the machine's in the
  private repository `~/repos/home-server` (`docs/decisions.md`, `docs/runbook.md`, copies of its configuration; **in French**,
  the user being its only reader, stated 2026-11-07).
- Keep the tool minimal, for teaching (stated by the user 2026-12-09): import the least it needs to work and depend on
  as few external tools and services as possible, without reinventing the wheel.
- UI rules (stated by the user, 2026-11-02): a click anywhere on a card folds or unfolds it, on every
  card of the project. The page: straight to the point, the default map and no display option. No debug view for now
  (stated by the user 2026-12-09).

## Layout

- `engine/` (2026-12-09): the home-made routing engine in Rust, walking and transit first (`docs/engine.md`: the problem, bounds,
  trade-offs); for now loads an unzipped GTFS feed and lists the connections of a window (`cargo run --release --bin measure -- stats <dir>
  <YYYYMMDD> [HH:MM HH:MM]`), builds the walking graph from OSM (reduced to its intersections since 2026-12-14, the same costs) and the walks between stops and from places to stops
  (`walks <osm.pbf> <gtfs-dir> <places.json> [<stop> <stop>]`, measures in `docs/engine.md`), and Connection Scan at a fixed
  departure (`route <osm.pbf> <gtfs-dir> <YYYYMMDD> <HH:MM> <lat,lon> <lat,lon>`) and the profile of one participant toward
  every place (`profile <osm.pbf> <gtfs-dir> <places.json> <YYYYMMDD> <HH:MM> <lat,lon> [category or place id]`); `zone-walks <osm.pbf> <places.json> <seconds>`
  the walks between candidate places, for the article's figures (`scripts/zones-steps.js`). The zones (5 min at the engine's 5 km/h since
  2026-12-14, MOTIS's before, which the article still shows) are made by `engine update` since 2026-12-15 (`src/build/zones.rs`); `oracle …`
  compares with the MOTIS oracle of `scripts/eval/kesako.js`, `bench …` times a request of k people (one pass for the group,
  `csa::profiles_of_group`); results in `docs/engine.md`; split 2026-12-15 in two programs: `engine` (the service: `src/main.rs`, `src/server.rs`, `src/client.rs`) and `measure` (`src/bin/measure/`: `stats`, `walks`, `route`, `profile`, `oracle`, `bench`; not in the image); since 2026-12-14 a day's connections are listed once and kept (`csa::Day`, the last 3 days),
  and a request's bike and car searches run beside its walks and transit scan (`docs/engine.md` § The day's connections kept). `serve <city.toml> <data-folder> [address:port]` (2026-12-10; the city's configuration since 2026-12-15: `cities/*.toml`, every field in `cities/README.md`, `src/city.rs`, told to clients by `GET /v1/city`): the
  HTTP API for the middleware (`src/api.rs`, `src/engine.rs`: `GET /v1/health`, times in seconds
  from the meeting time; port 8091; the data folder's `current` link looked at every minute, a new version taken without a restart, `src/data.rs`, `src/live.rs`, 2026-12-15 (`/v1/reload` before); `engine update <city.toml> <data-folder> [--force | --every 3d]` (2026-12-15, `src/update.rs`, `src/fetch.rs`) downloads and checks the timetables and makes that new version, its streets, places and zones too (`src/build/`, every 30 days or with `--places`, from Geofabrik's extract and the IGN's addresses; no more Node, osmium nor `regenerate-places.sh`; checked identical byte for byte, `docs/engine.md` § The streets and places); deployed 2026-12-16, the server's nightly timer running `engine update` in a container (`~/repos/home-server`, runbook « Moteur »); `POST /v1/proposals` and `/v1/place`: the whole method, moved from the middleware 2026-12-14, `src/method.rs`, answers checked byte for byte against the former chain; deployed 2026-12-14; `/v1/times` and `/v1/paths` removed 2026-12-15, `POST /v1/trips`, kept for the server's former update script, has no caller left since 2026-12-16). Since 2026-12-13 the middleware
  calls it for walk and transit, and bike and car since 2026-12-13 (`middleware/engine.go`, `ENGINES`; and the street paths, the transit walks along the streets too: the service no longer calls MOTIS; car graph reduced to its largest strongly connected part; method (a): the zones kept,
  no fallback on MOTIS), checked locally by the integration tests (they need `ENGINE_URL`, default localhost:8091, and no MOTIS; the local MOTIS of
  `~/motis/kesako/data`, the oracle, listens on 8081 and has `onetomany_max_many: 4000`); image by `.github/workflows/engine.yml` (`engine/Dockerfile`, glibc on distroless `cc`: musl was 15-20 % slower), data in
  a folder of `vm` prepared by the nightly `engine-update` (MOTIS removed from the server 2026-12-13; `~/repos/home-server`, runbook « Moteur »); deployed 2026-12-13 (the nightly metro check moved from D+21 to D+10 that day: Tisséo's feed had the metro only until 31 December). Tisséo's `transfers.txt` is used over our walks (`csa::Changes`); `<gtfs-dir>` may list several feeds (`gtfs,sncf`, regional trains, 2026-12-14). Dependencies `csv`, `osmpbf`,
  `serde`, `serde_json`, `tiny_http`, `sha2`, `toml`, `ureq`, `zip`, `flate2`, `unicode-normalization`. Rust from rustup here (1.100, `~/.cargo/bin` ahead of Debian's 1.75 in fish's PATH;
  a Bash tool may need `PATH=$HOME/.cargo/bin:$PATH`): `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`;
  CI since 2026-12-13 (`.github/workflows/engine.yml`: fmt, clippy, tests, then the image on `main`). Excluded from Vercel. The user learns Rust with it: explain its idioms as they come.
- `middleware/` (2026-11-07): the server side in Go, which the page calls (`docs/architecture.md`); since 2026-12-14 the front door only (validation, limits, CORS, deadline, feedback, Toulouse times), one engine call per computation, no places file (deploy the engine first); since 2026-12-15 several cities, `ENGINES=toulouse=http://…,lyon=http://…` (required; deployed 2026-12-16 with Toulouse alone), `/v1/{city}/proposals`, `/place`, `/places`, `GET /v1/cities`, what it knows of a city asked to its engine every minute (`city.go`; `docs/architecture.md` § The middleware serves several cities), `/v1/proposals` and `/v1/place` (first city) kept until the new page is live; `gofmt`, `go vet`, `go test` and,
  on `main`, an image pushed to GHCR tagged with the commit (`.github/workflows/middleware.yml`, not a Vercel check); excluded
  from Vercel (`.vercelignore`). No Docker in this WSL: images are built by the CI. Go 1.22 here, 1.27.3 in CI and the image.
  `go test -tags integration -run Integration -v ./...` (not in CI) measures the method and the answers on the real engine
  (`ENGINE_URL`). For MOTIS as an oracle (`~/motis`: `./motis server -d <data>`, stop it afterwards) `onetomany_max_many: 4000` is
  needed (the local `data/config.yml` had 128 on 2026-11-08, the user's experiments: run a copy of `data` with 4000 rather than editing it). The port was checked identical to the
  former page on 90 questions (2026-11-08) before the page's engines were removed.
- Vanilla HTML/CSS/JS, no build step, no server code (it is in `middleware/`): `index.html` (the tool), `legal.html` (legal
  notice and privacy) and `comment-ca-marche.html` (how it works, generated from `docs/kesako.md` by
  `scripts/build-explainer.mjs`: edit the article, then run the script; a unit test checks the page is current), each with
  the same static navigation and footer (a test checks it). Styles: `css/fonts.css`,
  `css/base.css` (variables, navigation, footer, cards), then `css/rendez-vous.css` or `css/article.css` (long texts).
  Code and CSS classes keep the tool's former `location` name (`location-*` classes).
- Local dev: `node scripts/dev-server.js` (port 3001; the portfolio's uses 3000); it applies
  `vercel.json`'s `cleanUrls` and headers, relays `/v1/` to the API (`API_URL`, default the deployed one, which accepts only the site's origin), and `CSP_REPORT=1` (or `only`, not enforced) logs
  Content-Security-Policy violations.
- `vercel.json`: `cleanUrls` (`/legal`; `/legal.html` and `/index.html` 308-redirect), a
  Content-Security-Policy for every path, long cache for `assets/fonts/`. **Any new external service
  called from the page (fetch, image, script) must be added to the CSP**, and the third-party list of
  `legal.html` kept true.
- Fonts (`assets/fonts`, no italic) and Leaflet (`assets/vendor/leaflet`) are served
  with the tool, the places by the API: no third-party request on load besides the map tiles. No cookies.
- Tests and CI (2026-11-03): `npm test` = ESLint, `tests/unit` (`node:test`, no dependency), `tests/e2e` (Playwright, Firefox and a
  phone-sized Chrome here; a phone-sized Safari on GitHub only, WebKit needing system libraries, and no sudo here). No API call, map
  tiles included; any page error or CSP violation fails a test. Port 3001 taken: `BASE_URL=http://localhost:3002 npm run test:e2e`. `.github/workflows/ci.yml` runs them on every push (actions pinned by
  commit). Vercel's Deployment Checks (set by the user, tried 2026-11-03: a failing test kept production as it was, then a passing commit reached it about 2 min after the push) require the jobs
  `lint-and-unit` and `browser-tests` (since 2026-12-15 the latter only gathers the three `browsers` jobs, skipped when only `engine/`, `middleware/` or the docs
  changed since the last green commit of `main`, `scripts/page-changed.sh`; `docs/architecture.md` § Faster checks): renaming a job means updating them in Vercel's settings. A push on `main` is thus live only once they pass; Force Promote on the deployment's page bypasses them. `package.json` is for development tools only (`dependencies` stays empty, a test checks it), kept out of the deployment
  (`.vercelignore`). **A bug fixed or a behaviour added comes with a test; check a new test can fail by breaking the code once.** MOTIS features and
  `scripts/eval` are not in CI (they need local data). `npm audit` (2026-12-09): 3 moderate and 1 critical, all inside ESLint (`minimatch`; `cross-spawn`, Windows only), a tool, not deployed.
- Search engines and shared links (2026-12-15): the head of each page (canonical, icons, Open Graph), `favicon.svg`, `robots.txt`,
  `sitemap.xml` (a new page goes there too, a test checks it); `scripts/build-site-images.mjs` draws the shared image and the icons (`assets/img/site`).
- Ad hoc browser scenarios and screenshots: headless Firefox (`/snap/bin/firefox`) against the dev server, driven through
  WebDriver BiDi by `scripts/firefox-bidi.js` (`withFirefox(async ({ send, context, evaluate,
  screenshot, errors }) => …)`: navigation, in-page scenarios, console errors, screenshots under
  `~/snap/firefox/common/shots`). Always go through it, never launch Firefox by hand: it picks a
  free port (`--remote-debugging-port 0`), uses a fresh profile it deletes, and closes with
  `browser.close`. Pitfalls it avoids (2026-10-29): the snap launcher hides Firefox's arguments, so
  `pgrep -f <profile>` never finds it and a kill hits only its shell (Firefox survives, keeps its
  port: "exit 69" on the next start, and recreates its profile after `rm`); a Bash background task
  killed by hand reports "failed, exit 143/144", which is not a Firefox failure. Startup ~9 s.
- UI tests without API calls: `scripts/location-fixture.js` replays a recorded answer of the API (`scripts/fixtures/rendez-vous.json`: 3
  participants, restaurants, `/v1/proposals` and `/v1/place`, page clock set back to the recording). `openWithFixture(page)` then
  `runComputation(page, scenario)` inside `withFirefox`; `node scripts/location-fixture.js shot` screenshots the results, `record` re-records
  (when the answer's format changes). Use it for every graphical / UX change of the results. After a visible change of the interface, also
  retake the README's `docs/screenshot.jpg` (the fixture's results at 1200 × 908 in Firefox, the navigation cropped, JPEG; retaken 2026-12-09) and the
  interface figures of `docs/kesako.md` if they show it (`scripts/eval/kesako-search-shots.js`, `kesako-recherche-*.webp`).
  The article's figures are WebP files in `assets/img/comment-ca-marche/`, written there by their scripts (`scripts/webp.js`,
  `webp.py`) and pointed to by the article; a test fails on an image the article does not use.
- Evaluation of the proposals (since 2026-10-30, `docs/evaluation.md`; most scripts measure the method before 2026-12-13, kept for the record): `scripts/eval/` compares proposals with the best candidate places of
  the whole file, on 10 fixed groups x 3 mode configurations, with exact times from a **local MOTIS** (`~/motis`, Tisséo GTFS + OSM extract, port
  8080, setup in the doc; no quota). Oracle files in `~/motis/eval`. Shared helpers: `common.js`. `baseline.js` asks a local middleware
  (`API_URL`, default port 8090) through the API, which refuses a past date: build the oracle for a date to come in a directory of its own (`EVAL_DATE`, `EVAL_DIR`).
- `docs/`, `scripts/`, `data/` (Toulouse's places for the tests; sources, ODbL licence)
  are not deployed.

## The tool (`index.html`, `js/`)

Proposes 3 meeting places for a meeting time with a fixed late tolerance (10 min), Toulouse area. Computed on the server
(`docs/architecture.md`); the page asks and shows. Full pipeline: `docs/pipeline.md`.

- Several cities (2026-12-15, live since 2026-12-16 with Toulouse alone; `docs/architecture.md` § The page shows several cities): `city.js`, one address per city
  (`/lyon`, a rewrite of `vercel.json`), `/` the one chosen last (`localStorage`, its only use) else the first of `ENGINES`; everything of a city (name,
  center, area, time zone, credits, places) comes from `GET /v1/cities` and `/v1/{city}/places`: nothing of a city in the page's code.
  A page that needs a new route goes live after the server: push up to the commit before it, deploy, then push the rest.
- `main.js` the form's submission, the answer, the results; `api.js` the API's calls and its error messages; `answer.js` from the form to the
  question and from the answer to what is shown (polylines decoded there); `participants.js` the cards and their points on the map; `autocomplete.js` an
  address field's list, `geocode.js` Géoplateforme, `search.js` local address search (no DOM), `slots.js` meeting time picker, `steps.js` the three screens of phones, `feedback.js` the feedback's dialog, `map.js` Leaflet
  drawing, `results.js` results HTML, `labels.js` shared labels, duration format and `escapeHtml`; `cancel.js` the signal cancelling the work of a stale result.
- Address search: local instant lookup in the city's places (≥ 2 chars), then IGN Géoplateforme
  search (≥ 3 chars, the places' départements then the city's area, addresses and IGN points of interest, no companies).
- `data/pois-toulouse.json`: one list `places` (~17,400) with one `category` code each (OSM `key=value`
  such as `amenity=bar`, `office=company`, or GTFS `metro` / `bus`) and a `categories` label table.
  Candidates: `amenity=bar`, `pub`, `biergarten`, `cafe`, `restaurant`, `metro`, `bus` (only they keep an `id`); the rest is
  for the address search. Address split into street / postcode / city (normalized at generation),
  `addrSrc` (index in the `addressSources` table), `near`; `aliases` and `oldNames` apart. Same name within 300 m = one place (bar > restaurant
  > …). Rules and fields: `docs/pipeline.md` § 6. Made by `engine update`, served to the page by the API; this one is a copy of a `places.json` for the
  tests and scripts, not deployed (2026-12-15). ~3.1 MB raw, ~325 KB at the highest brotli level but ~490 KB as Vercel serves it (measured 2026-10-30), loaded once the page is shown (window load).
- Local search: scored over name, aliases, oldNames, category label + synonyms, city; weights and bonuses
  are constants in `search.js` (`SEARCH_WEIGHTS`…), doc § 2. Typos (2026-10-30): 1 from 4 letters,
  2 from 8 (Damerau, start of a word), quality 1 only where the place has no exact / prefix match,
  places found without typos always first; no phonetic matching (declined). Sorted word index built in the browser after
  loading (~16 ms), ~0.4 ms per keystroke on a PC (scan fallback for very common prefixes).
- Declined by the user: Photon, a service worker, Strasbourg/CTS.

## What the tool is for (stated by the user, 2026-10-30)

A decision aid, not a decision maker: it answers "which place is reachable in a comparable time
by everyone, without penalizing anyone much", quickly and objectively, for anyone; the group then
also weighs habits, prices, a friendly waiter… Its behaviour must stay understandable and
interpretable (results logical to someone who knows the network), not opaque or over-specified:
prefer simple, explainable rules to fine modelling of edge cases. Lateness and personal habits
are out of scope.

## Next big steps (stated by the user, 2026-10-28)

Target architecture (stated by the user, 2026-11-03): Transitous and Tisséo go away for the home server. The page makes a single API call
(participants' positions and modes, then one answer); behind it, self-hosted engines and a middleware that splits the question and gathers the answer.

1. **Home server** (received 2026-11-06: refurbished Lenovo ThinkCentre M720q
   Tiny, i5-8400T 6 cores, 16 GB, 512 GB SSD; other services will share it, so MOTIS does not get
   all of it), hosted at home behind the ISP box, exposing routing services callable from anywhere.
   Goal: replace openrouteservice and
   Transitous (street times, transit journeys, paths), with home-made algorithms (pedagogical
   interest), and deal with deployment, caching, latency, fallback when the box is down.
   Set up 2026-11-06/07 (configuration on the machine, not in this repository): Proxmox host `server`, one Debian 13 VM `vm`
   running every service in Docker, isolated from the LAN by the Proxmox firewall; admin access from outside by WireGuard only;
   `api.rendez-vous.gresset-bourgeois.fr` (CNAME to `home.gresset-bourgeois.fr`, OVH DynHost kept current from `vm`) served
   by Caddy, Let's Encrypt, only TCP 443 opened; measured from 4G: ~35 ms a round trip, ~150 ms a new HTTPS connection.
   Decided by the user (2026-11-07): no map tiles on the
   server (the browser keeps loading OSM's); the API never trusts a string from the user (structured, validated input).
   To do: measure MOTIS geocoding (OSM addresses) against IGN Géoplateforme on real addresses, to drop IGN if good enough;
   for other cities, the places file may grow too big for the browser (load per city, or search on the server).
   MOTIS on `vm` (2026-11-07): `ghcr.io/motis-project/motis:2.11.4`, config of `docs/evaluation.md` plus geocoding and
   reverse geocoding, input files copied from `~/motis`; Docker network `backend`, no port published; tested from inside.
   Timetable update (done 2026-12-08, after the GTFS expired on 2026-12-02 and transit gave nothing for six days):
   systemd timer `motis-update` on `vm` (nightly 05:00, `Persistent`: the user sometimes powers the server off at night),
   checks the feed, imports into `next`, tests a metro trip on a temporary MOTIS, swaps (only `previous` kept), retests,
   rolls back; alerts by healthchecks.io e-mail on failure or 3 days of silence. Tisséo's feed covers only ~5 weeks.
   Script and doc in `~/repos/home-server`; summary in `docs/architecture.md` § MOTIS on the server.
   Load test done 2026-11-12 (`middleware/cmd/loadtest`, results in `docs/architecture.md` § Load test): ~60
   computations a minute, MOTIS bounds everything; limits kept as they are, no cap on MOTIS for now (decided 2026-12-08). Load test of the engine alone (2026-12-14, `docs/architecture.md`): ~935 a minute, the bike 60 % of the engine's CPU, the
   engine's memory raised to 1.5 GB, 4 computations at once kept (room for other services).
   Middleware (decided by the user 2026-11-07): all the intelligence leaves the browser; one POST from the page, the
   middleware (validation, candidates, use of the precomputed zones, calls to MOTIS, score) answers the proposals. Written
   in **Go**, new to the user (who knows Python well, C and C++ fairly, Rust a little), so explain Go as it comes; not
   JavaScript (not mastered), the former page's engines were rewritten there, and `scripts/eval` goes
   through the API. Zones stay built offline (by `engine update`). A home-made
   engine, if any, is a separate service in its own language. Precomputation while positions are entered: later, needs a
   session id (and consent, `legal.html`).
   API contract (decided by the user 2026-11-07, documented in `docs/pipeline.md`): `POST /v1/proposals`
   {meetingTime "YYYY-MM-DDTHH:MM" Toulouse time, quarter hours, within the imported timetable; placeType station | bar |
   cafe | restaurant; participants 2–10 of {lat, lon in the Tisséo area, modes ⊆ walk, bike, car, transit, non-empty,
   people 1–15}}; unknown fields refused, body ≤ 16 KB, errors as a fixed code, never echoing the input. **No score in
   the request**: the costly times are computed once and the answer ranks by both scores (the zone shortlist is the union
   of each score's 20 best); then one score only (équitable, 2026-11-08). Answer: `places` (complete: name,
   category, position, zone and its other places, score, each participant's trip with mode, duration, arrival, path),
   `proposals` [indices into places], data versions (GTFS, places file). Later: a second route
   for the times of another place of a zone, chosen in the page.
   API security (decided by the user 2026-11-07): CORS for the site's origin only (not a protection against abuse);
   per client 50 computations a minute and 1,000 a day (5 and 100 until 2026-12-15: an address may be shared by many) (a computation = one `POST /v1/proposals`, the whole chain), with an
   answer the page turns into a clear message; at most 4 computations at once for the service; body ≤ 16 KB and timeouts;
   strict validation; two Docker networks (`edge` Caddy–middleware, `backend` middleware–MOTIS); minimal image, non-root,
   read-only, no capabilities, memory limit; HSTS; no IP nor position in the logs (may change); images updated by hand
   monthly. Thresholds checked by the load test of 2026-11-12 and kept.
2. **Better meeting point algorithm** (the original goal; the user finds the current result
   disappointing): the plain barycenter ignores modes and is not the Fermat-Weber point (a weighted
   geometric median, Weiszfeld, weights ~ 1 / speed of each participant's mode, is easy); candidates
   within 1 km are too close to each other, so the transit calls bring little information. Ideas:
   cheap estimate over many places, then exact times for a geographically diverse short list;
   a second round around the best area; with one's own one-to-many engine (Dijkstra, CSA / RAPTOR),
   every place could be scored exactly.
3. **Once the home server runs** (stated by the user, 2026-11-02): decide which results can be cached;
   try the tool as it is on Paris, to see how it behaves on a more complex city it was not built for.

Tisséo API (key obtained 2026-10-28, `TISSEO_API_KEY` in `.env`, for tests only): an optional engine of the former page,
removed with the switch to the middleware (2026-11-08). Measured then: 20 journeys in 2.0 s vs 27.7 s for Transitous;
Tisséo network only (no TER / liO), departure time only.

## Open topics (update when they move)

- Next, in this order (stated by the user 2026-12-15): generalize to other cities (Lyon and Paris tried in a session of its own), split the
  repository in two (the server: engine, middleware and data builds; the page), more configuration at deployment so that others can
  self-host with their data, then SEO (including the link's preview) and the README, rewritten by the user (too AI-generated for them).

- Switch to `onsevoitou.fr` (decided by the user 2026-12-15, `docs/architecture.md` § A domain of its own; live since that day, **the old names still to remove**): API at
  `api.onsevoitou.fr` (a DynHost of its own, no CNAME to the personal domain); the author's name in the legal notice only, with
  `contact@onsevoitou.fr`: do not put it back elsewhere on the pages. The old page address redirects on Vercel (307 on 2026-12-15, to make 308). To remove from
  2026-12-17 on, once no page opened before the switch is left: the old API name (`Caddyfile`), the old origin (`compose.yaml` of the middleware), the
  CNAME `api.rendez-vous` at OVH. Kept: the redirect, and `home.gresset-bourgeois.fr` (WireGuard).

- Regional trains (decided by the user 2026-12-14, `docs/engine.md` § Regional trains): the SNCF's GTFS (transport.data.gouv.fr,
  ODbL) beside Tisséo's, `<gtfs-dirs>` = `gtfs,sncf`; the later feeds cut to the box of the first one's stops, ids prefixed
  (`sncf:`), a missing one left out; the days served are Tisséo's; at least 5 min for any change toward a train
  (`csa::TRAIN_CHANGE`); stations not candidates for now. Server side (`engine-update`, compose command) in `~/repos/home-server`.
  Deployed 2026-12-14. Declined by the user (2026-12-14): several modes within a trip (bike or car to a station, then the
  train): too complex, walking + transit is enough. The trip shown: the fewest rides, then the earliest (`csa::Rounds`).
- A meeting time already past today means tomorrow (done 2026-12-14, the page only: the API and the engine already took any
  day of the timetable): the list holds 24 hours of quarter hours from the one already begun, Toulouse time; "demain" only as
  a mark at midnight in the list, nowhere else (stated by the user: people want a place for a typical time, not a date).
- Interface (decided by the user 2026-12-08, done): Atkinson Hyperlegible Next, one font (no monospace: Space Mono, `// prototype`
  and the repeated title made it look "vibe-coded"); a one-line header, no beta badge; phones (≤ 768 px): modes as icons (names on
  computers), the people chip kept, a welcome then three screens (participants, place and time, proposals then map; no card
  frames on phones) with history entries, no
  placing by a click on the map (fingers are not precise enough, stated by the user). A critique with pbakaus's Impeccable detector (run once
  by hand, telemetry off, not installed nor in CI: the user's wish) led to darker muted text and participant colors (WCAG AA), text
  16 px on phones, a step count, and trip cards as blocks tinted with the participant's color (10 % of it on the page's
  background, darker muted text inside) (no border, no left stripe: the
  user chose it among three variants, 2026-12-08).
- Engine audit (2026-12-14, `docs/engine.md` § Open and § Decided): the score stays raw door-to-door times, changes do not weigh in
  it (to see later); driving realism (lights, turns, real-time traffic) a subject of its own, according to the feedback; points
  kept on their closest street (measured: multi-street snapping changes little).
- "Comment ça marche" (`docs/kesako.md`) stays as it is (decided by the user 2026-12-14): it tells how, with limited
  means and by reusing what exists (MOTIS), ingenuity gives satisfying results; that it is outdated by the home-made engine
  is accepted. Do not propose to update it to the engine.
- Inviting people widely: not yet (stated by the user 2026-12-09): a feedback service first (the report mode below), and a domain
  name of its own.
- Feedback (decided by the user 2026-12-09, done; `docs/architecture.md` § Feedback): "donner un avis" in every footer (`/#avis`) and under the
  results, a `<dialog>` (`js/feedback.js`): optional 5 stars, a comment, a box not ticked by default joining the positions (not rounded), place type,
  meeting time and the answers shown (sent back by the page, `POST /v1/feedback` up to 512 KB, Caddy per path). The middleware writes one JSON file per
  feedback in `FEEDBACK_DIR` (volume), 10 an hour and 20 a day per client, 2,000 files or 200 MB at most, deleted after 6 months; no notification, the
  user fetches them by `scp` (`~/repos/home-server/feedback-pull.sh`). Replay: `scripts/replay-feedback.js list|show` (dev server `REPLAY=<file>`,
  `window.__rendezVousReplay`, the answers carried, no call). "Recompute and compare" (the same question on the same weekday to come): not needed for now, to see once the tool is shared (stated by the user 2026-12-14).
- The report mode below, as first imagined (its feedback part is done above): a report mode. After the results, a button sends the user the
  debug details (participants' positions and modes, deployed version, results) with a way to flag a result as odd; also feedback on the interface. The user's idea: an email,
  details in the body and an attachment that can be replayed and inspected in the tool. Points raised: the browser cannot attach files (`mailto:`), so a function and a sending
  service (a new external service: to choose, with DNS records); positions are often homes, some of other people: explicit consent, `legal.html` to update; interface feedback
  sends no position; "review" the result as seen, without any call (timetables change, a new computation may not reproduce it), separate from "recompute and compare";
  imported files come from strangers: validate and escape; measure a result's size (Vercel: about 4.5 MB per request).
- Browser tests sensitive to timing (measured 2026-11-05, Firefox and Chrome x 3 on 2 CPUs with 2 workers: 8 failures in 144 runs, 5 on the commit before the
  trial, so not new; cancelling during a computation, suggestions). `choosing another proposal` failed on GitHub (Firefox, click without effect), not
  reproduced here: smooth scrolling suspected, a much slower one in Firefox did not trigger it either, cause unknown. One retry on CI since then; a test
  reported flaky there is still worth a look. To do: make the cancellation tests independent of the machine's speed.
- The trial with a friend (visitors entering no key, the site's keys in Vercel Functions) ended with the page's switch to the middleware (2026-11-08):
  the relays are removed from the code, and the variables `OPENROUTESERVICE_API_KEY` and `TISSEO_API_KEY` removed from Vercel's settings (stated by the user 2026-12-08).
- Extracted from the portfolio on 2026-10-30 (`git filter-repo`, 52 commits kept; early commits
  lack their styles, which lived in the portfolio's shared `css/style.css`). Pushed; Vercel project
  and DNS done, live at `rendez-vous.gresset-bourgeois.fr` (stated 2026-11-02). The portfolio (`~/repos/personal_web_page`) has
  dropped the tool, redirects `/rendez-vous` and `/location` here and presents it on a projects page (checked 2026-11-03). A new origin: keys and
  settings in localStorage must be entered again once.
- Make sure the repository holds no dead code (stated by the user, 2026-10-28). Audited 2026-11-03 (ESLint and a search of the uses of
  every export, id, CSS class and script).
- Local search: scoring implemented 2026-10-28 with starting weights; the user tunes them after testing.
  Sorted index: built in the browser on purpose (shipping it: +103 KB brotli, slower below ~16 Mbit/s).
  Speed satisfying on the user's phone (Galaxy A33, stated 2026-11-03). Since 2026-10-29, at equal rounded score the
  category (metro > others > bus) wins over distance ("jean jau": the metro station before a nearer
  hairdresser). Reference queries to compare rankings: `node scripts/search-queries.js [query…]`.
- Later: favourite addresses with custom names in the autocompletion.
- Local street routing measured 2026-10-28 (not decided): the OSM extract's highways in the Tisséo box
  give 199,000 graph nodes (intersections) and 268,000 edges; naive binary 4.5 MB, 1.9 MB brotli
  (without the shapes needed to draw paths); one full walking Dijkstra 77 ms on a PC. Would replace the
  openrouteservice matrix (50/day) by one Dijkstra per participant and mode.
- A short walk must be a valid answer (the former page's Transitous answered only `direct` for short trips and counted
  nearby places unreachable). Arriving before the slot is accepted, the wait counted in the time.
- Placing on the map (2026-10-29): a click places the *active* participant (last card focused or
  touched, then the next one to fill; none during and after a computation), a double click only
  zooms, points draggable on computers only (the user feared it would misbehave on phones). Doc § 2.
  Works on the user's phone (stated 2026-11-03).
- Participants (the API's limit, 2026-11-08): 10 at most.
- Links to stops (decided 2026-11-02): no link to their OSM page, a marker there and a Google Maps text search (kind,
  name, city), checked on Carmes. OSM has several points per bus stop; 36 of the 37 metro stations would match.
- Zones kept (stated by the user 2026-11-02: good engineering, `docs/evaluation.md` § What the zones bring). Maximum of places per zone
  (decided by the user 2026-11-03, measured by `scripts/eval/zone-cap.js`): the representative + 4 places picked farthest first (each
  time the place farthest from those picked, the distance to a set being the one to its closest member), not the closest ones, which would
  mostly repeat the same destination. The zone's other places stay listed, their times computed when chosen; the proposals do not change then.
  Since 2026-12-13 (every place scored): a proposed zone shows its 5 best places; a zone is judged by its best place only.
- Later (stated by the user 2026-11-02): on the home server, maybe an engine of one's own instead of MOTIS, doing only what is
  needed; the user has ideas on the transit times.
  Confirmed by the middleware's writing (stated 2026-11-08): MOTIS does not natively do the exact computation wanted (the estimate
  costs ~3.5–4 ms per destination, `docs/evaluation.md`; its own queue of calls is out of reach), nor serve parallel users as the user wishes; an excellent start.
  The many limits set for safety (calls, computations, quotas, deadlines) may over-constrain: the load test is to set them.
- Tuned on Toulouse's bars, to do again elsewhere (stated by the user, 2026-11-02): the 5 min on foot of
  the zones, the 500 m between zones, the 20 exact zones and the 700 m between candidates are measures on this data. For
  another city, export the reasoning and redo the measures (`scripts/eval/centers.js`, `zones.js`), not the values.
- Later (idea of the user, 2026-11-02): with the home server, send the participants' positions as they
  are filled in and validated, so that part of the computation is done before the button is pressed.
- Later, once the home server runs (stated by the user 2026-10-30 and 2026-11-02): an "about / how it
  works" tab (not the main page) explaining how to optimize the search for a city, the place selection, the typing optimizations of the address search, how the site is
  tuned for Toulouse and what another city would need (the same preprocessing of OSM places, and
  a transit source: an API key now, a GTFS feed once the home server computes).
- No keys for visitors (stated by the user 2026-10-30): as a private person they would not enter
  a key on an unknown site, nor create one; the service should work without any (home server).
- Results card (2026-11-02): times shown are door-to-door, without the wait until the meeting
  time (still in the score). Proposals show the mean and the longest trip; per-participant bars
  were tried and removed, the user will decide later what to show.
- Clusters of bars (idea of the user, 2026-11-02, for the home server): propose areas of bars within
  a short walk rather than one bar. Measured, `docs/evaluation.md` § Clusters: maximum diameter needed
  (chaining runs away, ruled out), members often but not always interchangeable with transit. Decided
  by the user: at most 5 min on foot between two bars (MOTIS times, trusted even when odd), arbitrary cuts
  accepted, lone bars are zones, no bonus for richer zones, names 100 % automatic (closest metro / bus stop,
  then street). The method, coarse then finer (the user likes this hierarchy: geographic and in
  computing time, not brute force, so that the service scales; **replaced 2026-12-13** by every place scored exactly, the zones kept
  only for the proposals' diversity and presentation, decided by the user once the engine made every time exact and cheap, `docs/architecture.md`
  § Every place scored; the history follows): every zone's representative estimated (MOTIS one-to-many,
  one forward search per participant, leaving 60 min before the meeting time; no center nor radius), the 20 best exact, the best 3 zones at least 500 m apart, then at most 5 places of each of these 3
  exact. Cafés and restaurants get zones the same way. The geometric median was measured worse on the
  équitable score, not adopted. The page proposes each zone's best place, its zone as context, no address (stated by
  the user), the zone's other places folded and selectable, also as small grey pins for the zone of the chosen place
  only, whose proposal stays pressed. `zone` + `zones` table in the data file (`engine/src/build/zones.rs`), measured by
  `scripts/eval/zones.js`; the method runs in the middleware.
- Place types (decided 2026-11-02): 4 chips, stations, bars (`amenity=bar`, `pub`, `biergarten`: the Black
  Lion, a pub, was missing), cafés (`amenity=cafe`, apart after seeing Starbucks proposed at 19:00),
  restaurants. No opening hours: incomplete data, a misleading filter. No restaurants open late, even if
  bars hide there (Café Triplette). The user does not want to list bars by hand to measure OSM's
  coverage for now.
- One score from the middleware on (decided by the user 2026-11-08): équitable only, the page's score setting to remove; below, the history.
- Scores (2026-10-30): "équitable" (default, Ogryczak's (1 − β)·mean + β·max with β = ½) and
  "égalitaire" (the mean per person); "moyenne + écart" dropped, it can prefer a place worse for
  everyone ((10, 30) min: 40; (20, 30): 35). The user wants few, trustworthy choices: a newcomer
  should not have to think about metrics (as on togather).
- Arrival time (done 2026-11-02): a round meeting time T (quarter hours) and a fixed late
  tolerance of 10 min, instead of the 15 min slot (no setting: measured, 5 to 15 min change little
  at Tuesday 19:00; off-peak not measured). Each participant is counted alone: the first one's wait
  until the second one arrives is not counted (measured: at most 0.3 min lost), arriving before T
  counts as waiting, arriving after T + 10 min is not allowed. The slot only exists for low-frequency
  transit (a bus arriving at 19:01 would otherwise force the one at 18:46).
- Routing engines (2026-10-30): no Valhalla (MOTIS also gives walk, bike and car times); a
  home-made CSA later, possibly **run in the browser** (a day of Tisséo connections is a few MB),
  to investigate another day.
- Comparison with togather (meettogather.com), studied 2026-10-29: Astro + React page, Google Maps JS
  (map, Places autocomplete, key in the page), one backend call `POST api.togather.fr/compute-location`
  {venueType (free text), locations [{address, transport: walking|bicycling|transit|driving, position}]}
  -> 3 Google venues (placeId, rating) with each person's time; measured 1.0 s for 2 people. Speed most
  likely from a server-side Google matrix (all people x all venues in one request) and Places search
  (inferred from mode names, fields and error messages; the backend is not visible). Score: average
  time + gap longest-shortest, weighted equally (their page). No arrival time, share link where
  others add their start, GA4 + PostHog analytics.
- Answer sizes of the former engines (Transitous, Tisséo, measured 2026-10-30): `docs/architecture.md` § Former engines.
- MOTIS `/api/experimental/one-to-many-intermodal` gives durations only (no legs); the middleware uses it forward, one
  search per participant, for the zones' estimate (`middleware/motis.go`); exact trips by `/plan`.
- Decided 2026-10-29 after the togather study (the user values open source and open data, no Google
  API): 3 proposals, links to OpenStreetMap / Google Maps and a share button (no share link to the
  tool itself), no name field (the user may change their mind).
- Next for the Rendez-vous tool (stated by the user 2026-10-29, for a new session):
  - Diversity of the candidates: done 2026-11-02, 8 candidates at least 700 m apart (the user's
    pick, 800 m felt too much), still at most 3 proposals; `docs/evaluation.md` § Diversity.
  - People per participant: done 2026-10-29 (doc § 1): a chip (person icon, 1) after the modes opens
    a stepper − [n] + (the user preferred it folded to always visible), no upper bound, every person
    counts (weighted barycenter, total and mean over people, gap unchanged), at least 2 participants
    placed. On hold: the user once saw + step 1, 2, 4, 6, most likely their mouse double-clicking
    (not reproduced with real mouse and touch clicks in Firefox, one click event each).
