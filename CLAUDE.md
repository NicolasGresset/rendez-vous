# Notes for Claude Code sessions

"On se voit où ?" (onsevoitou.fr): finds the best meeting place for a group, Toulouse first. The repository, the images and
the code keep the former name `rendez-vous`, and the CSS classes an older one, `location-*`. Public repository: nothing
about the server, the author's plans or private matters here, nor in `docs/`.

## Rules

- The page's text in French; code, names, comments, logs, docs and README in English.
- Never commit keys, never print secret values. The API never trusts a string from the visitor: structured, validated
  input, errors as fixed codes, no IP address nor position in the logs.
- Choices of method (score, candidates, data sources, new external services): list the options and their trade-offs, and ask
  before coding. Measure before deciding.
- Commit often on `main`; **push only when asked**: a push puts the page online. A page that needs a new route goes live after the server: push
  up to the commit before it, deploy, then push the rest.
- A behaviour added or a bug fixed comes with a test; check that it can fail.
- Minimal: as few dependencies and external services as possible. No dead code.
- Every architecture decision goes in `docs/architecture.md`, with its options and reason. Keep `docs/pipeline.md`,
  `docs/engine.md`, `README.md` and `legal.html` true.
- Simple, explainable results over fine modelling: someone who knows the city must find them logical.

## Layout

- `index.html`, `js/`, `css/`: the page, no framework nor build step. `main.js` the computation and its results, `api.js` the
  calls, `answer.js` from the form to the question and from the answer to what is shown, `city.js` which city, `search.js` the
  local search of places, `geocode.js` the IGN's, `results.js` the results' HTML, `steps.js` the phones' three screens.
- `legal.html`: legal notice and privacy. `comment-ca-marche.html`: made from `docs/kesako.md` by `scripts/build-explainer.mjs`;
  it tells the method of its time on purpose.
- `middleware/` (Go): the front door, validation, limits, feedback; one call to the city's engine per question.
- `engine/` (Rust): `engine` (the service, `serve`, `update`, `health`) and `measure` (`src/bin/measure/`, development only).
  `src/method.rs` the proposals, `src/csa.rs` transit, `src/update.rs` and `src/build/` the data.
- `cities/*.toml`: one file per city, every field in `cities/README.md`.
- `data/pois-toulouse.json`: a copy of a `places.json`, for the tests and scripts. `docs/`, `scripts/`, `tests/`, `data/` are not deployed.

## Run and check

- The whole chain locally: `README.md`, "Run it". `node scripts/dev-server.js` alone relays to the deployed API.
- Page: `npm run lint`, `npm run test:unit`, `npx playwright test` (port 3001 taken: `BASE_URL=http://localhost:3002`). No test
  calls the API: `scripts/location-fixture.js` replays a recorded answer (`record` makes it again when the format changes).
- Engine: `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`.
- Middleware: `gofmt -l .`, `go vet ./...`, `go test ./...`; `go test -tags integration -run Integration ./...` needs an engine.
- On GitHub: `ci.yml` for the page (Vercel waits for its jobs `lint-and-unit` and `browser-tests`: renaming them means changing
  Vercel's settings), `engine.yml` and `middleware.yml` build an image per commit of `main`.
- Browser scripts: `scripts/firefox-bidi.js` (`withFirefox`), never Firefox started by hand.

## Easy to forget

- A new external service called by the page: the Content-Security-Policy of `vercel.json`, and `legal.html`.
- A new page: `sitemap.xml`. `package.json` is for development tools only, `dependencies` stays empty.
- After a visible change of the results, retake `docs/screenshot.jpg` (Firefox, 1200 x 908, navigation cropped): bars at 19:00 on
  the local chain, from Ramonville (2 people) and Borderouge by transit, from Arènes by bike, so that no marker hides another. Wait 2 s between filling the form
  and computing, or the map keeps its former zoom.
- A click anywhere on a card folds or unfolds it.
- The zones' 5 minutes and the 500 m between proposals were measured on Toulouse: measure again for another city.
