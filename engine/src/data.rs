//! A city's data folder: the version served, and noticing that another has taken its place.
//!
//! ```text
//! <folder>/
//!   current -> versions/20261215-0500     the version served
//!   versions/20261215-0500/
//!     osm.pbf  places.json  gtfs/<id>/     an unzipped feed for each `[[gtfs]]` of the city
//! ```
//!
//! Whoever prepares a version fills a folder of its own, then replaces the link in one go: the
//! engine only ever sees whole versions. It needs no other sign, so anything may prepare them, as
//! often as wished.

use std::io;
use std::path::{Path, PathBuf};

use crate::city::City;
use crate::engine::Engine;
use crate::{Error, Result};

/// The streets of a version, and its places.
pub const OSM: &str = "osm.pbf";
pub const PLACES: &str = "places.json";

/// Loads the engine of a city on one version of its data.
pub fn load(city: &Path, version: &Path) -> Result<Engine> {
    // First, being read at once: a mistake in it is said without waiting for the rest
    let city = City::load(city)?;
    let feeds: Vec<PathBuf> = city
        .gtfs
        .iter()
        .map(|feed| version.join("gtfs").join(&feed.id))
        .collect();
    let feeds: Vec<&Path> = feeds.iter().map(PathBuf::as_path).collect();
    Engine::load(city, &version.join(OSM), &feeds, &version.join(PLACES))
}

/// The link to the version served, and the version it gave last.
pub struct Current {
    link: PathBuf,
    version: PathBuf,
}

impl Current {
    /// `folder`: the city's data folder.
    pub fn new(folder: &Path) -> Result<Current> {
        let link = folder.join("current");
        let version =
            target(&link).map_err(|e| Error(format!("no data in {}: {e}", link.display())))?;
        Ok(Current { link, version })
    }

    /// The folder of the version itself, not the link: files read one after the other all come
    /// from the same version, even if the link changes meanwhile.
    pub fn version(&self) -> &Path {
        &self.version
    }

    /// Whether the link gives another version than the last time; `version` is then that one. Said
    /// once: a version that does not load is not tried again until the link changes.
    pub fn changed(&mut self) -> io::Result<bool> {
        let version = target(&self.link)?;
        let changed = version != self.version;
        self.version = version;
        Ok(changed)
    }
}

fn target(link: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(link)
}

/// The name of a version, for the logs.
pub fn name(version: &Path) -> String {
    version
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}
