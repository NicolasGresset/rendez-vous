//! The city served, from its configuration file (`cities/toulouse.toml`; every field in
//! `cities/README.md`): the territory and where its data comes from.
//!
//! `serde` fills the structures from the TOML text: the fields' names and types are the
//! structures' own, `deny_unknown_fields` refuses any other, and the error gives the line. What a
//! type cannot say (a box the right way round, ids not repeated) is checked after.

use std::collections::HashSet;
use std::path::Path;

use serde::Deserialize;

use crate::{Error, Result};

/// How far around the area, in degrees, streets are read and people may start: a trip along the
/// edge may go out of the area and come back.
pub const MARGIN: f64 = 0.1;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct City {
    /// For addresses and folders: `toulouse`.
    pub id: String,
    pub name: String,
    /// Name in the tz database of the timetables' local time. The engine counts in local time and
    /// does not need it; its clients do, to know what time it is there.
    pub timezone: String,
    /// Address of the OpenStreetMap extract.
    pub osm: String,
    pub stations: Vec<Station>,
    /// Where places are looked for.
    pub area: Area,
    /// The timetables, the network's first.
    pub gtfs: Vec<Gtfs>,
}

/// A kind of stop proposed as a meeting place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Station {
    Metro,
    Bus,
}

/// A box, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lon: f64,
    pub max_lon: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gtfs {
    pub id: String,
    /// Whom to credit.
    pub credit: String,
    pub url: String,
}

impl Area {
    /// The area and `MARGIN` around it, to the millionth of a degree (43.42 − 0.1 is not exactly
    /// 43.32 in binary).
    pub fn with_margin(&self) -> Area {
        let round = |degrees: f64| (degrees * 1e6).round() / 1e6;
        Area {
            min_lat: round(self.min_lat - MARGIN),
            max_lat: round(self.max_lat + MARGIN),
            min_lon: round(self.min_lon - MARGIN),
            max_lon: round(self.max_lon + MARGIN),
        }
    }
}

impl City {
    pub fn load(path: &Path) -> Result<City> {
        let error = |e: String| Error(format!("{}: {e}", path.display()));
        let text = std::fs::read_to_string(path).map_err(|e| error(e.to_string()))?;
        City::parse(&text).map_err(|e| error(e.0))
    }

    pub fn parse(text: &str) -> Result<City> {
        let city: City = toml::from_str(text).map_err(|e| Error(e.to_string()))?;
        city.check()?;
        Ok(city)
    }

    fn check(&self) -> Result<()> {
        let refuse = |why: String| Err(Error(why));
        if !is_id(&self.id) {
            return refuse(format!("id {:?}: {ID_RULE}", self.id));
        }
        for (field, text) in [("name", &self.name), ("timezone", &self.timezone)] {
            if text.trim().is_empty() {
                return refuse(format!("{field} is empty"));
            }
        }
        if !is_address(&self.osm) {
            return refuse(format!("osm {:?}: {ADDRESS_RULE}", self.osm));
        }
        if self.stations.is_empty() {
            return refuse("stations is empty".into());
        }
        let Area {
            min_lat,
            max_lat,
            min_lon,
            max_lon,
        } = self.area;
        // Written so that NaN, which TOML allows and which compares false to all, is refused too
        let ordered = -90.0 <= min_lat && min_lat < max_lat && max_lat <= 90.0;
        if !(ordered && -180.0 <= min_lon && min_lon < max_lon && max_lon <= 180.0) {
            return refuse("area: each min must be below its max, in degrees".into());
        }
        if self.gtfs.is_empty() {
            return refuse("gtfs is empty: the network's timetable is needed".into());
        }
        let mut ids = HashSet::new();
        for feed in &self.gtfs {
            if !is_id(&feed.id) {
                return refuse(format!("gtfs id {:?}: {ID_RULE}", feed.id));
            }
            if !ids.insert(&feed.id) {
                return refuse(format!("gtfs id {:?} twice", feed.id));
            }
            if feed.credit.trim().is_empty() {
                return refuse(format!("gtfs {}: credit is empty", feed.id));
            }
            if !is_address(&feed.url) {
                return refuse(format!("gtfs {}: url: {ADDRESS_RULE}", feed.id));
            }
        }
        Ok(())
    }
}

const ID_RULE: &str = "lower-case letters, digits and hyphens only";
const ADDRESS_RULE: &str = "an address starting with https:// or http://";

/// Ids become parts of addresses and folder names: nothing that could mean something there.
fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_address(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository_file(path: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
    }

    fn toulouse() -> String {
        std::fs::read_to_string(repository_file("cities/toulouse.toml")).unwrap()
    }

    #[test]
    fn every_city_of_the_repository_loads() {
        let mut count = 0;
        for entry in std::fs::read_dir(repository_file("cities")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "toml") {
                let city = City::load(&path).unwrap();
                assert_eq!(path.file_stem().unwrap(), city.id.as_str());
                count += 1;
            }
        }
        assert!(count > 0);
    }

    #[test]
    fn toulouse_is_as_the_rest_of_the_code_has_it() {
        let city = City::parse(&toulouse()).unwrap();
        // The positions the middleware accepts (middleware/validate.go)
        let around = city.area.with_margin();
        assert_eq!((around.min_lat, around.max_lat), (43.32, 43.85));
        assert_eq!((around.min_lon, around.max_lon), (1.10, 1.72));
        // The area the places file is built on (scripts/build-places.js)
        let text = std::fs::read_to_string(repository_file("data/tisseo-area.json")).unwrap();
        let built: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(built["minLat"], city.area.min_lat);
        assert_eq!(built["maxLat"], city.area.max_lat);
        assert_eq!(built["minLon"], city.area.min_lon);
        assert_eq!(built["maxLon"], city.area.max_lon);
        assert_eq!(city.gtfs[0].id, "tisseo");
    }

    #[test]
    fn broken_files_are_refused_with_the_reason() {
        let good = toulouse();
        // What to replace, by what, and what the error must say
        let cases = [
            ("name = \"Toulouse\"", "", "missing field `name`"),
            ("timezone = ", "time_zone = ", "unknown field `time_zone`"),
            ("min_lat = 43.42", "min_lat = \"43.42\"", "invalid type"),
            ("min_lat = 43.42", "min_lat = 43.80", "area"),
            ("min_lat = 43.42", "min_lat = nan", "area"),
            ("max_lon = 1.62", "max_lon = 181.0", "area"),
            ("\"metro\", \"bus\"", "\"metro\", \"boat\"", "`boat`"),
            ("\"metro\", \"bus\"", "", "stations is empty"),
            ("id = \"toulouse\"", "id = \"../toulouse\"", "id \"../"),
            ("id = \"sncf\"", "id = \"tisseo\"", "twice"),
            ("credit = \"SNCF\"", "credit = \" \"", "credit is empty"),
            ("osm = \"https://", "osm = \"file://", "osm"),
            ("[area]", "[area", "expected"),
        ];
        for (from, to, reason) in cases {
            assert_eq!(good.matches(from).count(), 1, "{from}");
            let error = City::parse(&good.replace(from, to)).unwrap_err().0;
            assert!(error.contains(reason), "{to:?} gave: {error}");
        }
        // The line of a wrong field is given
        let error = City::parse(&good.replace("min_lat = 43.42", "min_lat = true"));
        assert!(error.unwrap_err().0.contains("min_lat = true"));
        let no_feed = good.split("# The network itself").next().unwrap();
        assert!(City::parse(no_feed).is_err());
    }
}
