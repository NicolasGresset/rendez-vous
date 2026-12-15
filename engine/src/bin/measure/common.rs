//! What the measures share: reading the arguments, loading the data, showing times.

use std::path::Path;
use std::time::Instant;

use engine::csa::Changes;
use engine::engine::MAX_TRANSFER;
use engine::gtfs::{Feed, Time};
use engine::osm;
use engine::walk::{self, Graph, Snap};

pub fn clock(text: &str) -> Option<Time> {
    let (h, m) = text.split_once(':')?;
    let (h, m): (Time, Time) = (h.parse().ok()?, m.parse().ok()?);
    (h >= 0 && (0..60).contains(&m)).then_some(h * 3600 + m * 60)
}

pub fn hhmm(time: Time) -> String {
    format!("{:02}:{:02}", time / 3600, time % 3600 / 60)
}

pub fn position(text: &str) -> Option<(f64, f64)> {
    let (lat, lon) = text.split_once(',')?;
    Some((lat.trim().parse().ok()?, lon.trim().parse().ok()?))
}

pub fn minutes(seconds: Time) -> String {
    format!("{} min {:02} s", seconds / 60, seconds % 60)
}

pub fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// `<gtfs-dirs>`: unzipped feeds separated by commas, the network's first (`Feed::load_all`).
fn feed_dirs(list: &str) -> Vec<&Path> {
    list.split(',').map(Path::new).collect()
}

pub fn load_feed(dirs: &str) -> Result<Feed, String> {
    let start = Instant::now();
    let feed = Feed::load_all(&feed_dirs(dirs)).map_err(|e| e.to_string())?;
    println!(
        "feed loaded in {:.2} s: {} stops, {} trips, {} stop times",
        start.elapsed().as_secs_f64(),
        feed.stops.len(),
        feed.trips.len(),
        feed.stop_times.len()
    );
    Ok(feed)
}

/// The walking graph, the feed, the stops placed on the graph, the walks between them, and how
/// long changes take (Tisséo's `transfers.txt` over the walks).
pub struct Network {
    pub graph: Graph,
    pub feed: Feed,
    pub stops: Vec<(f64, f64, Option<Snap>)>,
    pub changes: Changes,
}

pub fn load_network(osm_path: &str, gtfs: &str) -> Result<Network, String> {
    let start = Instant::now();
    let read = osm::read(Path::new(osm_path)).map_err(|e| e.to_string())?;
    let graph = Graph::new(&read.points, &read.segments);
    drop(read);
    let feed = Feed::load_all(&feed_dirs(gtfs)).map_err(|e| e.to_string())?;
    let stops: Vec<_> = feed
        .stops
        .iter()
        .map(|s| (s.lat, s.lon, graph.snap(s.lat, s.lon)))
        .collect();
    let walks = walk::walks_between(&graph, &stops, &stops, MAX_TRANSFER, true);
    let changes = Changes::new(&feed.train_stops(), &walks, &feed.transfers);
    println!(
        "graph, feed, walks between stops and changes ready in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    Ok(Network {
        graph,
        feed,
        stops,
        changes,
    })
}
