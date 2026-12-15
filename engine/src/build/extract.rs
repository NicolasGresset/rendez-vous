//! Reading a region's OpenStreetMap extract for a city: its streets, written as a small file of
//! their own (the one the engine then loads), and its places.
//!
//! Three passes over the file, which lists nodes, then ways, then relations: what is further needed
//! is known only after the elements that name it. The region stays on the disk, only the city's part
//! is held in memory.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use osmpbf::{BlobDecode, BlobReader, Element, ElementReader, RelMemberType};

use super::categories;
use super::pbf::{self, Position, Way};
use crate::city::Area;
use crate::{Error, Result};

/// A feature with a name and a category.
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    /// `node/1`, `way/1` or `relation/1`.
    pub id: String,
    pub category: String,
    pub label: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub tags: HashMap<String, String>,
}

pub struct Extract {
    /// By type (nodes, ways, relations), then in the file's order.
    pub features: Vec<Feature>,
    /// How many streets and paths were written.
    pub ways: usize,
    /// When the data was taken from OpenStreetMap, in seconds since 1970, if the file says so.
    pub timestamp: Option<i64>,
}

/// A building or an area with a name and a category: where it is, is known once its nodes are.
struct Outline {
    id: String,
    tags: HashMap<String, String>,
    /// The ways of its outer border: itself, or the members of a relation.
    ways: Vec<i64>,
}

/// Reads the places of `area` and writes the streets of `area` and its margin into `streets`.
pub fn extract(region: &Path, area: &Area, streets: &Path) -> Result<Extract> {
    let timestamp = timestamp(region)?;

    // First pass: the nodes of the area, and the relations
    let mut nodes = Nodes {
        area: *area,
        around: area.with_margin(),
        inside: HashSet::new(),
        features: Vec::new(),
    };
    let mut relations: Vec<Outline> = Vec::new();
    for_each(region, |element| match element {
        Element::DenseNode(node) => {
            let at = (node.decimicro_lat(), node.decimicro_lon());
            nodes.read(node.id(), at, node.tags());
        }
        Element::Node(node) => {
            let at = (node.decimicro_lat(), node.decimicro_lon());
            nodes.read(node.id(), at, node.tags());
        }
        Element::Relation(relation) => {
            let Some(tags) = place_tags(relation.tags()) else {
                return;
            };
            // The only relations that stand for an area
            let kind = tags.get("type").map(String::as_str);
            if matches!(kind, Some("multipolygon" | "boundary")) {
                let outer = relation.members().filter(|member| {
                    member.member_type == RelMemberType::Way
                        && matches!(member.role(), Ok("outer" | ""))
                });
                relations.push(Outline {
                    id: format!("relation/{}", relation.id()),
                    tags,
                    ways: outer.map(|member| member.member_id).collect(),
                });
            }
        }
        _ => {}
    })?;
    let Nodes {
        inside,
        mut features,
        ..
    } = nodes;

    // Second pass: the streets with a node in the area, whole, and the outlines
    let members: HashSet<i64> = relations.iter().flat_map(|r| &r.ways).copied().collect();
    let mut ways: Vec<Way> = Vec::new();
    let mut outlines: Vec<Outline> = Vec::new();
    let mut borders: HashMap<i64, Vec<i64>> = HashMap::new();
    for_each(region, |element| {
        let Element::Way(way) = element else { return };
        let touches = way.refs().any(|node| inside.contains(&node));
        if touches && way.tags().any(|(key, _)| key == "highway") {
            ways.push(Way {
                id: way.id(),
                refs: way.refs().collect(),
                tags: owned(way.tags()),
            });
        }
        // A closed way is an area unless it says no; its first node is also its last
        let closed = way.refs().len() >= 4 && way.refs().next() == way.refs().last();
        let area = touches && closed && !way.tags().any(|tag| tag == ("area", "no"));
        let place = area.then(|| place_tags(way.tags())).flatten();
        if place.is_some() || members.contains(&way.id()) {
            borders.insert(way.id(), way.refs().collect());
        }
        if let Some(tags) = place {
            outlines.push(Outline {
                id: format!("way/{}", way.id()),
                tags,
                ways: vec![way.id()],
            });
        }
    })?;
    drop(inside);

    // Third pass: the positions of the nodes of both
    let needed = ways.iter().map(|w| &w.refs).chain(borders.values());
    let mut positions: HashMap<i64, Option<Position>> =
        needed.flatten().map(|&node| (node, None)).collect();
    for_each(region, |element| {
        let (id, position) = match element {
            Element::DenseNode(n) => (n.id(), (n.decimicro_lat(), n.decimicro_lon())),
            Element::Node(n) => (n.id(), (n.decimicro_lat(), n.decimicro_lon())),
            _ => return,
        };
        if let Some(known) = positions.get_mut(&id) {
            *known = Some(position);
        }
    })?;

    for outline in outlines.into_iter().chain(relations) {
        let Some(center) = center(&outline.ways, &borders, &positions) else {
            continue;
        };
        if area.contains(center.0, center.1) {
            features.extend(feature(outline.id, outline.tags, center));
        }
    }

    let street_nodes: HashSet<i64> = ways.iter().flat_map(|w| &w.refs).copied().collect();
    let mut nodes: Vec<(i64, Position)> = street_nodes
        .into_iter()
        .filter_map(|id| Some((id, positions[&id]?)))
        .collect();
    nodes.sort_unstable();
    let error = |e: std::io::Error| Error(format!("{}: {e}", streets.display()));
    let mut out = BufWriter::new(File::create(streets).map_err(error)?);
    pbf::write(&mut out, &nodes, &ways, timestamp).map_err(error)?;
    out.get_ref().sync_all().map_err(error)?;
    Ok(Extract {
        features,
        ways: ways.len(),
        timestamp,
    })
}

/// What the first pass keeps of the nodes.
struct Nodes {
    area: Area,
    around: Area,
    /// Those of the area and its margin.
    inside: HashSet<i64>,
    /// The places of the area that are nodes.
    features: Vec<Feature>,
}

impl Nodes {
    fn read<'a>(&mut self, id: i64, at: Position, tags: impl Tags<'a>) {
        let (lat, lon) = (f64::from(at.0) / 1e7, f64::from(at.1) / 1e7);
        if self.around.contains(lat, lon) {
            self.inside.insert(id);
        }
        if self.area.contains(lat, lon) {
            if let Some(tags) = place_tags(tags) {
                let id = format!("node/{id}");
                self.features.extend(feature(id, tags, (lat, lon)));
            }
        }
    }
}

/// The tags of an element, whatever its kind: the crate has an iterator for each.
trait Tags<'a>: Iterator<Item = (&'a str, &'a str)> + Clone {}
impl<'a, T: Iterator<Item = (&'a str, &'a str)> + Clone> Tags<'a> for T {}

/// The mean of an outline's nodes, close enough for a building; `None` if a part is missing from
/// the region's file.
fn center(
    ways: &[i64],
    borders: &HashMap<i64, Vec<i64>>,
    positions: &HashMap<i64, Option<Position>>,
) -> Option<(f64, f64)> {
    // Once each: a closed way repeats its first node, two ways of a border share their ends
    let mut nodes = HashSet::new();
    for way in ways {
        nodes.extend(borders.get(way)?);
    }
    let (mut lat, mut lon) = (0i64, 0i64);
    for node in &nodes {
        let position = positions[node]?;
        lat += i64::from(position.0);
        lon += i64::from(position.1);
    }
    let mean = |sum: i64| sum as f64 / nodes.len() as f64 / 1e7;
    (!nodes.is_empty()).then(|| (mean(lat), mean(lon)))
}

fn feature(id: String, tags: HashMap<String, String>, at: (f64, f64)) -> Option<Feature> {
    let (category, label) = categories::of_tags(|key| tags.get(key).map(String::as_str))?;
    Some(Feature {
        id,
        category,
        label,
        lat: at.0,
        lon: at.1,
        tags,
    })
}

/// The tags of an element with a name and a category, `None` for any other: most of them, so
/// nothing is copied before knowing.
fn place_tags<'a>(tags: impl Tags<'a>) -> Option<HashMap<String, String>> {
    let value = |wanted: &str| tags.clone().find(|t| t.0 == wanted).map(|t| t.1);
    let named = value("name").is_some_and(|name| !name.trim().is_empty());
    (named && categories::of_tags(value).is_some()).then(|| owned(tags.clone()))
}

fn owned<'a, C: FromIterator<(String, String)>>(tags: impl Tags<'a>) -> C {
    tags.map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn for_each(path: &Path, each: impl FnMut(Element)) -> Result<()> {
    let error = |e: osmpbf::Error| Error(format!("{}: {e}", path.display()));
    let reader = ElementReader::from_path(path).map_err(error)?;
    reader.for_each(each).map_err(error)
}

/// The date in the file's header, its first blob.
fn timestamp(path: &Path) -> Result<Option<i64>> {
    let error = |e: osmpbf::Error| Error(format!("{}: {e}", path.display()));
    let mut blobs = BlobReader::from_path(path).map_err(error)?;
    let first = blobs
        .next()
        .ok_or_else(|| Error(format!("{}: empty", path.display())))?;
    match first.and_then(|blob| {
        blob.decode().map(|b| match b {
            BlobDecode::OsmHeader(header) => header.osmosis_replication_timestamp(),
            _ => None,
        })
    }) {
        Ok(timestamp) => Ok(timestamp),
        Err(e) => Err(error(e)),
    }
}
