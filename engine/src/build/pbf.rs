//! Writing streets as an OpenStreetMap file (`.osm.pbf`), which the crate `osmpbf` only reads: the
//! few parts of the format that nodes without tags and ways need
//! (<https://wiki.openstreetmap.org/wiki/PBF_Format>).
//!
//! The format is protobuf: a message is a list of fields, each a number and a wire type, then its
//! value, either an integer as a *varint* (7 bits a byte, the lowest first, the high bit set on all
//! bytes but the last) or bytes after their length (a text, an inner message, a packed list).
//! Integers that may be negative are first *zigzagged* (0, −1, 1, −2… become 0, 1, 2, 3…), and
//! sorted lists hold the differences between neighbours, which are small: hence few bytes.
//!
//! The file is a list of blobs, each compressed apart: a header, then blocks of nodes, then of ways.

use std::collections::HashMap;
use std::io::{self, Write};

use flate2::write::ZlibEncoder;
use flate2::Compression;

/// Nodes or ways per block, as osmium and others do: a block is read whole.
const PER_BLOCK: usize = 8000;

/// A way as read and written: its nodes' ids, its tags.
pub struct Way {
    pub id: i64,
    pub refs: Vec<i64>,
    pub tags: Vec<(String, String)>,
}

/// A position in ten-millionths of a degree, the precision of OpenStreetMap: whole numbers, so that
/// what is written is what was read.
pub type Position = (i32, i32);

/// Writes nodes (by increasing id) and ways. `timestamp`: the date of the data, in seconds since 1970.
pub fn write(
    out: &mut impl Write,
    nodes: &[(i64, Position)],
    ways: &[Way],
    timestamp: Option<i64>,
) -> io::Result<()> {
    let mut header = Message::default();
    header.bytes(4, b"OsmSchema-V0.6"); // required_features
    header.bytes(4, b"DenseNodes");
    header.bytes(16, b"rendez-vous engine"); // writingprogram
    if let Some(timestamp) = timestamp {
        header.int(32, timestamp as u64); // osmosis_replication_timestamp
    }
    blob(out, "OSMHeader", &header)?;
    for nodes in nodes.chunks(PER_BLOCK) {
        blob(out, "OSMData", &block(&[], 2, &[dense(nodes)]))?;
    }
    for ways in ways.chunks(PER_BLOCK) {
        let mut strings = Strings::default();
        let ways: Vec<Message> = ways.iter().map(|way| strings.way(way)).collect();
        blob(out, "OSMData", &block(&strings.all, 3, &ways))?;
    }
    out.flush()
}

/// A `PrimitiveBlock` of one group, its elements in the group's field `kind`.
fn block(strings: &[&str], kind: u32, elements: &[Message]) -> Message {
    let mut table = Message::default();
    table.bytes(1, b""); // index 0 is reserved
    for string in strings {
        table.bytes(1, string.as_bytes());
    }
    let mut group = Message::default();
    for element in elements {
        group.bytes(kind, &element.0);
    }
    let mut block = Message::default();
    block.bytes(1, &table.0);
    block.bytes(2, &group.0);
    block
}

/// Nodes as three lists: the ids, the latitudes, the longitudes.
fn dense(nodes: &[(i64, Position)]) -> Message {
    let mut dense = Message::default();
    dense.deltas(1, nodes.iter().map(|n| n.0));
    dense.deltas(8, nodes.iter().map(|n| i64::from(n.1 .0)));
    dense.deltas(9, nodes.iter().map(|n| i64::from(n.1 .1)));
    dense
}

/// The strings of a block, written once each: the tags are indices in them, from 1.
#[derive(Default)]
struct Strings<'a> {
    all: Vec<&'a str>,
    index: HashMap<&'a str, u64>,
}

impl<'a> Strings<'a> {
    fn index_of(&mut self, string: &'a str) -> u64 {
        *self.index.entry(string).or_insert_with(|| {
            self.all.push(string);
            self.all.len() as u64
        })
    }

    fn way(&mut self, way: &'a Way) -> Message {
        let mut message = Message::default();
        message.int(1, way.id as u64);
        let keys: Vec<u64> = way.tags.iter().map(|t| self.index_of(&t.0)).collect();
        let values: Vec<u64> = way.tags.iter().map(|t| self.index_of(&t.1)).collect();
        message.packed(2, keys);
        message.packed(3, values);
        message.deltas(8, way.refs.iter().copied());
        message
    }
}

/// A compressed blob after its header, itself after its length on 4 bytes.
fn blob(out: &mut impl Write, kind: &str, content: &Message) -> io::Result<()> {
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
    zlib.write_all(&content.0)?;
    let mut blob = Message::default();
    blob.int(2, content.0.len() as u64); // raw_size
    blob.bytes(3, &zlib.finish()?); // zlib_data
    let mut header = Message::default();
    header.bytes(1, kind.as_bytes());
    header.int(3, blob.0.len() as u64); // datasize
    out.write_all(&(header.0.len() as u32).to_be_bytes())?;
    out.write_all(&header.0)?;
    out.write_all(&blob.0)
}

/// A protobuf message being written.
#[derive(Default)]
struct Message(Vec<u8>);

impl Message {
    fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    fn int(&mut self, field: u32, value: u64) {
        self.varint(u64::from(field) << 3);
        self.varint(value);
    }

    fn bytes(&mut self, field: u32, bytes: &[u8]) {
        self.varint(u64::from(field) << 3 | 2);
        self.varint(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
    }

    fn packed(&mut self, field: u32, values: impl IntoIterator<Item = u64>) {
        let mut list = Message::default();
        for value in values {
            list.varint(value);
        }
        self.bytes(field, &list.0);
    }

    /// A list as the differences between neighbours, zigzagged.
    fn deltas(&mut self, field: u32, values: impl IntoIterator<Item = i64>) {
        let mut previous = 0;
        self.packed(
            field,
            values.into_iter().map(|value| {
                let delta = value - previous;
                previous = value;
                ((delta << 1) ^ (delta >> 63)) as u64
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osmpbf::{Element, ElementReader};

    #[test]
    fn what_is_written_is_read_back() {
        // More than a block of each, ids and positions going down as well as up
        let nodes: Vec<(i64, Position)> = (0..20_000)
            .map(|i| {
                (
                    i * 7 + 1,
                    (436_000_000 - i as i32 * 3, -14_400_000 + i as i32),
                )
            })
            .collect();
        let ways: Vec<Way> = (0..9_000)
            .map(|i| Way {
                id: 5_000_000_000 + i,
                refs: vec![i * 7 + 1, 1, i * 14 + 8],
                tags: vec![
                    ("highway".into(), "footway".into()),
                    ("name".into(), format!("Allée n° {i}")),
                ],
            })
            .collect();
        let mut file = Vec::new();
        write(&mut file, &nodes, &ways, Some(1_793_222_462)).unwrap();

        let (mut read_nodes, mut read_ways) = (Vec::new(), 0);
        ElementReader::new(file.as_slice())
            .for_each(|element| match element {
                Element::DenseNode(n) => {
                    read_nodes.push((n.id(), (n.decimicro_lat(), n.decimicro_lon())))
                }
                Element::Way(way) => {
                    let wrote = &ways[read_ways];
                    read_ways += 1;
                    assert_eq!(way.id(), wrote.id);
                    assert_eq!(way.refs().collect::<Vec<_>>(), wrote.refs);
                    let tags = way.tags().map(|(k, v)| (k.to_string(), v.to_string()));
                    assert_eq!(tags.collect::<Vec<_>>(), wrote.tags);
                }
                _ => panic!("neither a node nor a way"),
            })
            .unwrap();
        assert_eq!(read_nodes, nodes);
        assert_eq!(read_ways, ways.len());
    }
}
