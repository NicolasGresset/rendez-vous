# Cities

One [TOML](https://toml.io) file per city the engine can serve, read by the engine only (`engine/src/city.rs`). It
describes the territory and where its data comes from; nothing about how a page shows it. A field unknown, missing or of
the wrong type stops the engine at its start, with the line.

| Field | Meaning |
|---|---|
| `id` | short name for addresses and folders: lower-case letters, digits and hyphens |
| `name` | the name shown |
| `timezone` | the [tz database](https://en.wikipedia.org/wiki/List_of_tz_database_time_zones) name of the timetables' local time |
| `osm` | address of the OpenStreetMap extract (`.osm.pbf`) holding the whole area, such as a [Geofabrik](https://download.geofabrik.de) region |
| `stations` | the stops proposed as meeting places: `metro`, `bus`, or both |
| `[area]` | `min_lat`, `max_lat`, `min_lon`, `max_lon` in degrees: where places are looked for. Streets are read, and people may start, up to 0.1 degree further (8 to 11 km in France) |
| `[[gtfs]]` | one block per timetable ([GTFS](https://gtfs.org) zip). The first is the city's network, always needed, whose days are the ones served; the next ones add to it, cut to the area of its stops |
| `gtfs.id` | short name, as `id`: the feed's folder in the city's data |
| `gtfs.credit` | whom to credit, and the licence, as the page shows them: `Tisséo (ODbL)`; most open licences ask for it |
| `gtfs.url` | address of the zip, lasting from one timetable to the next (on [transport.data.gouv.fr](https://transport.data.gouv.fr), the resource's stable link) |

`engine update` makes the city's data from it (`docs/engine.md` § The update of the data). Addresses come from the IGN's service, which knows France only:
elsewhere, places would keep the addresses OpenStreetMap has.
