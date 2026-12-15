# On se voit où ?

Where should a group meet? "On se voit où ?" ("where do we meet?") takes each person's starting point and how they travel
(walking, cycling, driving, public transport), and proposes 3 stations, bars, cafés or restaurants of
the Toulouse area that everyone can reach in a comparable time, for a chosen meeting time.

It is a decision aid, not a decision maker: the group still weighs habits, prices and the rest.

**Try it:** [onsevoitou.fr](https://onsevoitou.fr) (French
interface, Toulouse area only). A project by [Nicolas Gresset-Bourgeois](https://gresset-bourgeois.fr).

![The proposals for three participants going to a restaurant, each one's trip, and the paths on the map](docs/screenshot.jpg)

## How it works

1. **Zones**: the places of a kind (bars, cafés, restaurants) are grouped beforehand into zones within a 5 min walk; a
   station is a zone of its own. The places come from a local file of about 17,400 Toulouse places built from
   OpenStreetMap and the Tisséo GTFS feed.
2. **Every place scored**: every place of the kind gets exact times, then the 3 best in distinct zones at least 500 m
   apart are proposed, each with the best places of its zone. Walking, cycling, driving and public transport times, and the paths drawn, come from a
   home-made engine (`engine/`); [MOTIS](https://github.com/motis-project/motis) served until it was ready and remains the reference of the measures. A journey may arrive up to 10 min after the meeting
   time; arriving before it counts as waiting.
3. **Score**: the mean time per person plus half the excess of the longest trip over the mean, so that the one coming
   from far is not penalized much. The 3 best places are shown with each person's journey, step by step.

Visitors can leave a feedback (a rating, a comment and, if they tick a box, the state of the page, replayed by the
author as they saw it).

The page is static (Vercel) and asks one question to the API (`middleware/`, in Go, on the author's home server), which
does all the computing. Addresses are completed instantly from the local file, then by the French IGN Géoplateforme.

How a computation goes is in [docs/pipeline.md](docs/pipeline.md); how the proposals were measured against the best
places of the whole file is in [docs/evaluation.md](docs/evaluation.md); the self-hosted architecture and the reasons of
each choice are in [docs/architecture.md](docs/architecture.md).

## Status

A working prototype, running on a home server (load-tested: about 60 computations a minute), with a feedback form.
Next: replaying feedback against a new computation, deciding what can be cached, and in the longer run a home-made
routing engine.

## Running it locally

No build step, no dependency: vanilla HTML, CSS and JavaScript modules, with
[Leaflet](https://leafletjs.com) served from `assets/vendor/`.

```sh
node scripts/dev-server.js    # http://localhost:3001, http://localhost:3001/lyon
```

The dev server applies the clean URLs and the Content-Security-Policy of `vercel.json`, and relays `/v1/` to the API
(`API_URL`, default the deployed one, which accepts only the site's origin).

The server side (Go 1.22 or later):

```sh
cd middleware && go test ./...
ALLOWED_ORIGINS=http://localhost:3001 ENGINES=toulouse=http://localhost:8091 LISTEN_ADDR=:8090 FEEDBACK_DIR=/tmp/feedback go run .
```

The home-made routing engine (Rust, walk and transit for the middleware, deployed since 2026-12-13: `docs/engine.md`):

```sh
cd engine && cargo test
cargo run --release --bin measure -- stats <unzipped-gtfs-dir> 20261215 17:00 19:10
cargo run --release --bin measure -- walks <extract.osm.pbf> <unzipped-gtfs-dir> ../data/pois-toulouse.json
cargo run --release --bin measure -- route <extract.osm.pbf> <unzipped-gtfs-dir> 20261215 18:00 43.5799,1.4420 43.5979,1.4310
cargo run --release --bin measure -- profile <extract.osm.pbf> <unzipped-gtfs-dir> ../data/pois-toulouse.json 20261215 19:00 43.5799,1.4420 amenity=bar
cargo run --release -- serve ../cities/toulouse.toml <data-folder>   # HTTP API on 127.0.0.1:8091
curl -s localhost:8091/v1/health
```

The city's data folder is prepared by `engine update`: it downloads the timetables, and the region's OpenStreetMap extract
(15 min for 360 MB at Geofabrik's speed) to make the streets and the places from:

```sh
cargo run --release -- update ../cities/toulouse.toml <data-folder>              # once; or
cargo run --release -- update ../cities/toulouse.toml <data-folder> --every 3d   # again and again (12h, 3d…)
```

The timetables are updated each time, the streets and places when those served are 30 days old, when the city's area, extract
or stations change in its file, or with `--places`. They are refused, and those served kept, if there are less than 80 % of
the bars, cafés, restaurants, stations or streets there were.

A new timetable is refused, and the one served kept, if its files are broken, if it goes less than 14 days ahead or if,
on one of the next 10 days, a mode is gone or fewer than 20 % of the trips are left; `--force` takes either when
it really changed. Each success makes `versions/<date>` and points `current` to it (the one before is kept); the running
engine looks at `current` every minute and takes the new version without a restart. With `NOTIFY_URL` in the environment, that
address is called after each update, `<address>/fail` with the reason when something is wrong
([healthchecks.io](https://healthchecks.io)'s convention).

Tests (not deployed; the site itself still has no dependency and no build step):

```sh
npm ci                                        # ESLint, Playwright and marked, development only
npx playwright install firefox                # with: chromium --only-shell, for the phone tests
npm test                                      # lint, unit tests (tests/unit), browser tests (tests/e2e)
```

They make no API call: the browser tests replay a recorded answer of the API. On GitHub
(`.github/workflows/ci.yml`) every push runs them, on a phone-sized Safari too; Vercel's Deployment Checks hold
production until they pass (jobs `lint-and-unit` and `browser-tests`). The browsers run in parallel, and only if something other than the
engine, the middleware or the docs changed since the last green commit of `main` (`scripts/page-changed.sh`).

Development scripts (not deployed):

- `scripts/location-fixture.js shot`: replays a recorded answer in headless Firefox, without any API call, and
  screenshots the results (`scripts/firefox-bidi.js` drives Firefox).
- `scripts/replay-feedback.js list [dir]`, `show <file>`: the visitors' feedback (files fetched from the server), listed,
  and one replayed in the page as the visitor saw it: the dev server with `REPLAY=<file>` on port 3002, without any API call.
- `scripts/geocode-compare.js ["text"…]`: types reference addresses and places letter by letter into the two IGN
  Géoplateforme endpoints that can complete them (`/completion`, and `/search`, which the page uses since this comparison), and shows at which
  letters the expected suggestion appears; with texts, both endpoints' suggestions for them.
- `scripts/search-queries.js [query…]`: rankings of the local address search for reference queries.
- `data/pois-toulouse.json`, a copy of Toulouse's places for the tests and the scripts, has no script: copy the `current/places.json` of a data
  folder `engine update` has made.
- `scripts/eval/`: the measures of `docs/evaluation.md`, on fixed test groups (needs MOTIS; `baseline.js` asks a local
  middleware).
- `scripts/build-site-images.mjs`: the image shown by shared links and the icons, drawn from `favicon.svg` (Playwright's Chromium).
- `scripts/build-explainer.mjs`: after editing `docs/kesako.md` or its figures, rebuilds `comment-ca-marche.html` (marked);
  a unit test fails while the page is not current. The figures' own scripts write WebP straight to
  `assets/img/comment-ca-marche/` (ImageMagick, `scripts/webp.js`): `docs/evaluation.md`.

## Layout

```
index.html, legal.html   the tool, and its legal notice and privacy page
comment-ca-marche.html   how it works: generated from docs/kesako.md (images in assets/img/comment-ca-marche)
middleware/              the server side (Go): validation, limits, feedback, one call to the city's engine, local times; not deployed by Vercel
engine/                  the home-made routing engine (Rust): GTFS, street graphs (OSM), Connection Scan, the method, HTTP API; not deployed by Vercel
js/                      api.js, answer.js (the API: calls, question and answer), city.js (which city), search.js, geocode.js, autocomplete.js
                         (address search), main.js, participants.js, map.js, results.js, slots.js, steps.js (phones:
                         one screen at a time), feedback.js (the feedback's dialog), cancel.js, labels.js
css/                     base.css (shared), rendez-vous.css, article.css (legal notice, how it works), fonts.css
cities/                  one configuration per city, read by the engine (README.md: every field)
data/                    pois-toulouse.json (places, for the tests and scripts), README.md (sources); not deployed
docs/                    kesako.md (how it works, the page's source), pipeline.md (a computation, end to end),
                         evaluation.md (measures),
                         architecture.md (the self-hosted target and its decisions)
scripts/                 dev server, recorded computation, feedback replay, eval/ (measures)
tests/                   unit/ (Node's test runner), e2e/ (Playwright)
```

## Privacy

No account, no cookies, no analytics. The browser sends the participants' positions to the author's server only,
which keeps neither them nor IP addresses in its logs, and what is typed in an address field to the IGN Géoplateforme.
A feedback is kept 6 months, with the positions only if the visitor ticks the box; details in [legal.html](legal.html).

## Licences

- Code: [MIT](LICENSE).
- `data/pois-toulouse.json`: [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/), derived from
  © OpenStreetMap contributors and © Tisséo data, with addresses from the Base Adresse Nationale
  (see [data/README.md](data/README.md)).
- Font Atkinson Hyperlegible Next: SIL Open Font License (`assets/fonts/`); Leaflet: BSD 2-Clause
  (`assets/vendor/leaflet/LICENSE`).
