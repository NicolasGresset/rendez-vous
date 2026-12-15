//! The home-made routing engine of Rendez-vous (`docs/engine.md`): the city's configuration (`city`); a GTFS feed, the walking
//! cycling and driving graphs of OpenStreetMap, the candidate places and the walks that do not
//! depend on the time (`gtfs`, `osm`, `walk`, `bike`, `car`, `places`); Connection Scan (`csa`); the answers to a meeting
//! (`engine`), the proposals made from them (`method`) and their HTTP API (`api`), served (`server`) from a folder watched
//! for new data (`data`), taken without a restart (`live`), and asked its health (`client`); the
//! preparation of that new data (`update`), downloaded (`fetch`); the time of each stage of a
//! request (`stages`).

use std::fmt;

pub mod api;
pub mod bike;
pub mod build;
pub mod car;
pub mod city;
pub mod client;
pub mod csa;
pub mod data;
pub mod date;
pub mod engine;
pub mod fetch;
pub mod gtfs;
pub mod live;
pub mod method;
pub mod osm;
pub mod places;
pub mod server;
pub mod stages;
pub mod update;
pub mod walk;

/// An error for a person to read: which file, which line, what is wrong.
#[derive(Debug)]
pub struct Error(pub(crate) String);

impl Error {
    pub fn new(message: impl Into<String>) -> Error {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
