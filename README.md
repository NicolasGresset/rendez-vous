# On se voit où ?

"Where do we meet?" Give each person's starting point and how they travel, pick a kind of place and a time: the tool
finds the bars, cafés, restaurants or stations that suit the whole group best, without making anyone travel much longer than the others.

**Try it: [onsevoitou.fr](https://onsevoitou.fr)** (in French, Toulouse area)

![Three proposals for a group going to a bar, each person's trip, and the paths on the map](docs/screenshot.jpg)

- **Multimodal**: on foot, by bike, by car or by public transport, each person their own way.
- **Real timetables**: trips are computed on the operators' GTFS feeds, for the time of the meeting, not on averages.
- **Open data**: streets and places from OpenStreetMap, timetables from the transport operators, addresses from the French national address base.
- **Open source**, the routing engine included: no paid API, no key, nothing to sign up for.

Every place of the chosen kind is scored with the exact trips of everyone: the mean time per person, plus half of what the
longest trip has above that mean. The longest trip counts, so that the group does not settle next to its majority.

## Three zones, not three addresses

The three best bars of a city are often on the same street: three times the same answer. Places are therefore grouped
into zones, all within a 5-minute walk of each other, and the tool proposes the best place of three different zones, at
least 500 m apart.

The group gets a real choice between neighbourhoods, which is how people think about going out ("Carmes or Saint-Cyprien?").
And if the bar proposed is full or closed, the others of its zone are listed and are about as easy to reach.

## Architecture

```mermaid
%%{init: {"look": "classic", "theme": "base", "themeVariables": {"lineColor": "#4F7F68", "edgeLabelBackground": "#FFFFFF"}}}%%
flowchart TD
    form["<b>Page</b><br/>form, map, results<br/><i>HTML, CSS, JavaScript</i>"]
    mw["<b>Middleware</b><br/>checks, limits, which city<br/><i>Go</i>"]
    e1["<b>Engine, Toulouse</b><br/>trips, scores, zones<br/><i>Rust</i>"]
    e2["<b>Engine, another city</b><br/>trips, scores, zones<br/><i>Rust</i>"]
    d1[("Toulouse's data<br/>streets, places, timetables")]
    d2[("The other city's data<br/>streets, places, timetables")]
    src["<b>engine update</b>, for each city<br/>from OpenStreetMap, GTFS feeds, IGN addresses"]
    form -- "one question, one answer" --> mw
    mw --> e1
    mw --> e2
    e1 -- reads --> d1
    e2 -- reads --> d2
    src -- prepares --> d1
    src -- prepares --> d2
    classDef service fill:#FFFFFF,stroke:#2F5D4A,stroke-width:2px,color:#1F2933
    classDef data fill:#FFFFFF,stroke:#2F5D4A,color:#1F2933
    class form,mw,e1,e2,src service
    class d1,d2 data
    linkStyle default stroke:#4F7F68,color:#1F2933
```

- The **page** is static, with no framework and no build step. It asks one question and shows the answer.
- The **middleware** is the only part open to the Internet. It validates every question, limits each visitor and passes the
  question to the right city's engine.
- An **engine** serves one city, entirely from memory: Dijkstra on the streets for walking, cycling and driving, the
  Connection Scan Algorithm for public transport. A city that fails does not affect the others.
- **`engine update`** prepares a city's data. New data is refused if it looks broken, and the running engine switches to it
  without a restart.

More detail: [a computation step by step](docs/pipeline.md), [the engine](docs/engine.md), [the decisions and their
reasons](docs/architecture.md), [how the proposals were measured](docs/evaluation.md).

## Run it

You need [Rust](https://rustup.rs) (1.100), [Go](https://go.dev) (1.22 or later) and [Node.js](https://nodejs.org) (only for the local web server).

**1. Prepare the city's data.** The second path is the folder where it goes: streets, places and timetables, ready for the engine.
It is created if needed, and can be anywhere; here, in your home folder. The first time downloads the region's OpenStreetMap
extract: about 360 MB for Toulouse, 10 to 15 minutes.

```sh
cd engine && cargo run --release -- update ../cities/toulouse.toml ~/rendez-vous-data/toulouse
```

**2. Start the engine, the middleware and the page**, each in its own terminal, from the root of the repository:

```sh
cd engine && cargo run --release -- serve ../cities/toulouse.toml ~/rendez-vous-data/toulouse
```

```sh
cd middleware && env ENGINES=toulouse=http://localhost:8091 ALLOWED_ORIGINS=http://localhost:3001 LISTEN_ADDR=:8090 go run .
```

```sh
env API_URL=http://localhost:8090 node scripts/dev-server.js
```

Then open <http://localhost:3001>.

### Your city, your timetables

A city is one file: copy [`cities/toulouse.toml`](cities/toulouse.toml) and change its name, its area, the OpenStreetMap
extract that covers it, and its GTFS feeds.

```toml
[[gtfs]]
id = "tisseo"
credit = "Tisséo (ODbL)"
url = "https://www.data.gouv.fr/api/1/datasets/r/64318177-f5b5-4144-a6be-2d0f22d26c77"
```

Any GTFS zip with an `http` or `https` address works, your own included. Several feeds can be combined: the first is the
city's network, the next ones add to it (Toulouse adds the regional trains). French feeds are on
[transport.data.gouv.fr](https://transport.data.gouv.fr); every field is described in [`cities/README.md`](cities/README.md).

Start one engine per city, each on its own port, and list them all:
`ENGINES=toulouse=http://localhost:8091,lyon=http://localhost:8092`. The page then offers the choice. Addresses are completed by
a French service: outside France, only the places known to OpenStreetMap can be searched.

### Host it

- **Engine and middleware**: each has a Dockerfile, built from the root of the repository
  (`docker build -f engine/Dockerfile .`, `docker build -f middleware/Dockerfile .`). Put the middleware behind a web server that
  handles HTTPS, and keep the engines on a private network: they have no protection of their own.
- **Data**: timetables expire, sometimes within weeks. Run `engine update` every night, or leave it running with
  `--every 1d`. Streets and places are renewed once a month. Set `NOTIFY_URL` to be told when an update fails, by
  [healthchecks.io](https://healthchecks.io) for example.
- **Page**: any static host will do. Put your API's address in [`js/api.js`](js/api.js) and in the Content-Security-Policy of
  [`vercel.json`](vercel.json), which also holds the rewrite rules, and the page's address in `ALLOWED_ORIGINS`. Replace the
  legal notice with your own.

## Performance

onsevoitou.fr runs on a PC with 6 cores and 16 GB of RAM. Load test of 14 December 2026 on
Toulouse's network, where a computation means every place of the chosen kind scored for the whole group, paths included:

| Simultaneous computations | Median time | Computations per minute |
|---:|---:|---:|
| 1 | 55 ms | 1,083 |
| 4 | 84 ms | 2,632 |
| 8 | 159 ms | 2,928 |
| 32 | 625 ms | 3,000 |

The engine peaked at 634 MB of memory. The service runs at most 4 computations at once, to leave room for the rest of the machine.

## Privacy

No account, no cookies, no analytics. The participants' positions are sent only to the server that computes the trips,
which neither logs nor keeps them. What is typed in an address field, and a point placed on the map, go to the IGN's address
service. Feedback is kept for 6 months at most, with positions only if the visitor ticks the box. Details, in French:
[legal notice](https://onsevoitou.fr/legal).

## Licences

- Code: [MIT](LICENSE).
- `data/pois-toulouse.json`: [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/), derived from © OpenStreetMap
  contributors and © Tisséo data, with addresses from the Base Adresse Nationale ([details](data/README.md)).
- Atkinson Hyperlegible Next font: SIL Open Font License (`assets/fonts/`). Leaflet: BSD 2-Clause
  (`assets/vendor/leaflet/LICENSE`).

## AI disclaimer

The code of the middleware, the engine and the page is massively AI-generated, with Claude Opus 5.5, and should be considered
as such. The results, however, have been extensively tested by me, and the decisions on the architecture and the algorithms were driven by my
own intuition and my understanding of software engineering and of the optimal meeting point problem. Particular attention was paid to
the UI and UX, so that the site is easy and intuitive to use.
