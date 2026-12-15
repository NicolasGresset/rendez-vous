//! The address of each place: its own in OpenStreetMap when it has a street, completed by the
//! national address base (BAN), otherwise the nearest one of the BAN.

use std::collections::HashMap;

use serde::Deserialize;

use super::text::{capitalize_street, city_key, title_case, without_cedex};
use super::Place;
use crate::{fetch, Error, Result};

/// Further from the place than this, in metres, an address is only near it.
const NEAR_M: f64 = 30.0;
/// The places asked about in one call.
const BATCH: usize = 5000;

const REVERSE_CSV: &str = "https://data.geopf.fr/geocodage/reverse/csv";
const REVERSE: &str = "https://data.geopf.fr/geocodage/reverse";
/// How far a place's city may be looked for: the service's maximum.
const LOCALITY_RADIUS_M: u32 = 500;

#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub street: String,
    pub postcode: String,
    pub city: String,
    /// From the place asked about, in metres.
    pub distance: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Locality {
    pub postcode: String,
    pub city: String,
}

/// Where addresses are asked for: the IGN's service, or a test's.
pub trait Addresses {
    /// The nearest address of each position, `None` for those too far from any.
    fn nearest(&self, positions: &[(f64, f64)]) -> Result<Vec<Option<Address>>>;
    /// The postcode and the city of the nearest address, looked for further.
    fn locality(&self, lat: f64, lon: f64) -> Result<Option<Locality>>;
}

/// Where an address comes from, as an index in this table of the file.
pub const SOURCES: [&str; 2] = ["osm", "ban"];
const FROM_OSM: u32 = 0;
const FROM_BAN: u32 = 1;

/// What the places file says of an address.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub street: Option<String>,
    pub postcode: Option<String>,
    pub city: Option<String>,
    /// Index in `SOURCES`; `None` when nothing is known.
    pub source: Option<u32>,
    pub near: bool,
}

/// The address of each place, in order.
pub fn find(places: &[Place], addresses: &dyn Addresses) -> Result<Vec<Found>> {
    let positions: Vec<(f64, f64)> = places.iter().map(|p| (p.lat, p.lon)).collect();
    let mut nearest = Vec::with_capacity(places.len());
    for batch in positions.chunks(BATCH) {
        let found = addresses.nearest(batch)?;
        if found.len() != batch.len() {
            let (found, asked) = (found.len(), batch.len());
            return Err(Error(format!("{found} addresses for {asked} places")));
        }
        nearest.extend(found);
    }
    // One call each, for the few places the first answers left without any
    let mut localities = HashMap::new();
    for (i, place) in places.iter().enumerate() {
        let complete = place.street.is_some() && place.postcode.is_some() && place.city.is_some();
        if nearest[i].is_none() && !complete {
            if let Some(found) = addresses.locality(place.lat, place.lon)? {
                localities.insert(i, found);
            }
        }
    }
    // The BAN's spelling of each commune met
    let cities = nearest.iter().flatten().map(|a| &a.city);
    let cities = cities.chain(localities.values().map(|l| &l.city));
    let communes: HashMap<String, String> =
        cities.map(|city| (city_key(city), city.clone())).collect();
    Ok(places
        .iter()
        .enumerate()
        .map(|(i, place)| address(place, nearest[i].as_ref(), localities.get(&i), &communes))
        .collect())
}

fn address(
    place: &Place,
    ban: Option<&Address>,
    locality: Option<&Locality>,
    communes: &HashMap<String, String>,
) -> Found {
    let area = ban
        .map(|a| (&a.postcode, &a.city))
        .or(locality.map(|l| (&l.postcode, &l.city)));
    if let Some(street) = &place.street {
        let street = title_case(street);
        let street = match &place.number {
            Some(number) => format!("{number} {street}"),
            None => street,
        };
        // A company's CEDEX postcode is not its commune's
        let cedex = |city: &String| city.to_lowercase().contains("cedex");
        let usable = |code: &&String| code.len() == 5 && code.bytes().all(|b| b.is_ascii_digit());
        let own = place.postcode.as_ref().filter(usable);
        let own = own.filter(|_| !place.city.as_ref().is_some_and(cedex));
        return Found {
            street: Some(capitalize_street(&street)),
            postcode: own.or(area.map(|a| a.0)).cloned(),
            city: match &place.city {
                Some(city) => Some(commune(city, area.map(|a| a.1), communes)),
                None => area.map(|a| a.1.clone()),
            },
            source: Some(FROM_OSM),
            near: false,
        };
    }
    Found {
        // A street 500 m away would mislead: only the city then
        street: ban.map(|a| capitalize_street(&a.street)),
        postcode: area.map(|a| a.0.clone()),
        city: area.map(|a| a.1.clone()),
        source: area.map(|_| FROM_BAN),
        near: ban.is_some_and(|a| a.distance > NEAR_M),
    }
}

/// A city of OpenStreetMap in the BAN's spelling. It is sometimes a district ("Purpan"): then the
/// commune where the place is.
fn commune(city: &str, here: Option<&String>, communes: &HashMap<String, String>) -> String {
    let plain = without_cedex(city);
    match communes.get(&city_key(plain)).or(here) {
        Some(commune) => commune.clone(),
        None => title_case(plain),
    }
}

/// The IGN's geocoding service (Géoplateforme), on the BAN: France only, no key.
pub struct Ign;

impl Addresses for Ign {
    fn nearest(&self, positions: &[(f64, f64)]) -> Result<Vec<Option<Address>>> {
        let mut csv = String::from("lat,lon");
        for (lat, lon) in positions {
            csv += &format!("\n{lat},{lon}");
        }
        // A form with a file and which of its columns are the position
        let mut form = String::new();
        let mut part = |header: &str, value: &str| {
            form += &format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; {header}\r\n\r\n{value}\r\n"
            );
        };
        part(
            "name=\"data\"; filename=\"places.csv\"\r\nContent-Type: text/csv",
            &csv,
        );
        part("name=\"columns\"", "lat");
        part("name=\"columns\"", "lon");
        form += &format!("--{BOUNDARY}--\r\n");
        let kind = format!("multipart/form-data; boundary={BOUNDARY}");
        let answer =
            fetch::post(REVERSE_CSV, &kind, &form).map_err(|e| Error(format!("addresses: {e}")))?;
        read_csv(&answer).map_err(|e| Error(format!("addresses: {e}")))
    }

    fn locality(&self, lat: f64, lon: f64) -> Result<Option<Locality>> {
        let circle = format!(
            r#"{{"type":"Circle","coordinates":[{lon},{lat}],"radius":{LOCALITY_RADIUS_M}}}"#
        );
        let (lat, lon) = (lat.to_string(), lon.to_string());
        let query = [
            ("lat", &*lat),
            ("lon", &lon),
            ("limit", "1"),
            ("searchgeom", &circle),
        ];
        let answer = fetch::get(REVERSE, &query).map_err(|e| Error(format!("addresses: {e}")))?;
        read_locality(&answer).map_err(|e| Error(format!("addresses: {e}")))
    }
}

/// Between the parts of the form: any text its content, figures and commas, cannot hold.
const BOUNDARY: &str = "----places";

/// The service answers the file sent, each row followed by what it found.
fn read_csv(text: &str) -> std::result::Result<Vec<Option<Address>>, csv::Error> {
    #[derive(Deserialize)]
    struct Row {
        result_name: String,
        result_postcode: String,
        result_city: String,
        result_distance: Option<f64>,
    }
    csv::Reader::from_reader(text.as_bytes())
        .deserialize()
        .map(|row| {
            let row: Row = row?;
            Ok((!row.result_city.is_empty()).then_some(Address {
                street: row.result_name,
                postcode: row.result_postcode,
                city: row.result_city,
                distance: row.result_distance.unwrap_or(0.0),
            }))
        })
        .collect()
}

/// The first result of a GeoJSON answer.
fn read_locality(text: &str) -> serde_json::Result<Option<Locality>> {
    #[derive(Deserialize)]
    struct Answer {
        features: Vec<Feature>,
    }
    #[derive(Deserialize)]
    struct Feature {
        properties: Locality,
    }
    let answer: Answer = serde_json::from_str(text)?;
    Ok(answer.features.into_iter().next().map(|f| f.properties))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(street: &str, number: &str, postcode: &str, city: &str) -> Place {
        let text = |t: &str| (!t.is_empty()).then(|| t.to_string());
        Place {
            street: text(street),
            number: text(number),
            postcode: text(postcode),
            city: text(city),
            ..Place::default()
        }
    }

    /// The nearest address of every place, or none with a city around.
    struct Fixed(Option<Address>, Option<Locality>);

    impl Addresses for Fixed {
        fn nearest(&self, positions: &[(f64, f64)]) -> Result<Vec<Option<Address>>> {
            Ok(vec![self.0.clone(); positions.len()])
        }
        fn locality(&self, _: f64, _: f64) -> Result<Option<Locality>> {
            Ok(self.1.clone())
        }
    }

    fn ban(distance: f64) -> Option<Address> {
        Some(Address {
            street: "8 rue des Arts".into(),
            postcode: "31000".into(),
            city: "L'Union".into(),
            distance,
        })
    }

    fn find_one(place: Place, addresses: &Fixed) -> Found {
        find(&[place], addresses).unwrap().remove(0)
    }

    fn found(street: &str, postcode: &str, city: &str, source: u32, near: bool) -> Found {
        Found {
            street: Some(street.into()),
            postcode: Some(postcode.into()),
            city: Some(city.into()),
            source: Some(source),
            near,
        }
    }

    #[test]
    fn its_own_street_comes_first() {
        let addresses = Fixed(ban(5.0), None);
        // Complete: kept, in the BAN's spelling
        assert_eq!(
            find_one(place("rue X", "3", "31240", "L UNION"), &addresses),
            found("3 Rue X", "31240", "L'Union", FROM_OSM, false)
        );
        // A CEDEX postcode, and a district for a city: both the BAN's
        assert_eq!(
            find_one(
                place("RUE DU BAC", "", "31059", "Purpan CEDEX 9"),
                &addresses
            ),
            found("Rue du Bac", "31000", "L'Union", FROM_OSM, false)
        );
        // Nothing around: as it is
        assert_eq!(
            find_one(
                place("rue X", "", "31240", "SAINT-JEAN"),
                &Fixed(None, None)
            ),
            found("Rue X", "31240", "Saint-Jean", FROM_OSM, false)
        );
    }

    #[test]
    fn otherwise_the_nearest_one() {
        let nowhere = || place("", "", "", "");
        let arts = |near| found("8 Rue des Arts", "31000", "L'Union", FROM_BAN, near);
        assert_eq!(find_one(nowhere(), &Fixed(ban(30.0), None)), arts(false));
        assert_eq!(find_one(nowhere(), &Fixed(ban(30.1), None)), arts(true));
        let city = Locality {
            postcode: "31700".into(),
            city: "Blagnac".into(),
        };
        let only_city = find_one(nowhere(), &Fixed(None, Some(city)));
        assert_eq!((only_city.street, only_city.source), (None, Some(FROM_BAN)));
        assert_eq!(only_city.city.as_deref(), Some("Blagnac"));
        assert_eq!(find_one(nowhere(), &Fixed(None, None)), Found::default());
    }

    #[test]
    fn the_service_s_answers() {
        let csv = "lat,lon,result_name,result_postcode,result_city,result_distance\n\
                   43.6,1.4,\"8 Rue X, bât. A\",31000,Toulouse,12\n43.7,1.5,,,,\n";
        let read = read_csv(csv).unwrap();
        assert_eq!(read[0].as_ref().unwrap().street, "8 Rue X, bât. A");
        assert_eq!(read[0].as_ref().unwrap().distance, 12.0);
        assert_eq!(read[1], None);
        assert!(read_csv("<html>").is_ok_and(|rows| rows.is_empty()));
        assert!(read_csv("lat,lon\n43.6,1.4\n").is_err());
        let json = r#"{"features":[{"properties":{"postcode":"31700","city":"Blagnac","x":1}}]}"#;
        assert_eq!(read_locality(json).unwrap().unwrap().city, "Blagnac");
        assert_eq!(read_locality(r#"{"features":[]}"#).unwrap(), None);
    }
}
