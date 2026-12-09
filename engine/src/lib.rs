//! The home-made routing engine of Rendez-vous (`docs/engine.md`): for now, loading a GTFS
//! feed, the walking graph of OpenStreetMap, the candidate places, and the walks that do not
//! depend on the time (between stops, between places and stops).

use std::fmt;

pub mod csa;
pub mod date;
pub mod gtfs;
pub mod osm;
pub mod places;
pub mod walk;

/// An error for a person to read: which file, which line, what is wrong.
#[derive(Debug)]
pub struct Error(pub(crate) String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
