//! The street graphs (walking, cycling) and the walks that do not depend on the time.
//!
//! - A graph: OSM's walkable (or cyclable) segments, only its largest connected part (a fragment
//!   cut from the rest, such as a private courtyard, would trap a stop placed on it), reduced to
//!   its intersections: a segment of the graph is the chain of OSM segments between two of them.
//! - Each segment has a cost each way, or is closed that way (a one-way street for a bike). The
//!   walking graph's cost is the length in millimetres, both ways; the cycling and driving
//!   graphs', the time in milliseconds (`bike.rs`, `car.rs`).
//! - A point (a stop, a place, a participant) is placed on the closest point of the closest
//!   segment; the straight line to it is walked too.
//! - A bounded Dijkstra from such a point gives the walking distance to every node within reach,
//!   then to any other placed point.
//!
//! Costs are whole numbers (`u32`): integers order exactly in the heap, and a `u32`
//! holds 4,000 km. Positions are projected on a plane (metres east and north of the graph's
//! centre): over the Tisséo area the error stays under 1 %.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Walking speed, 5 km/h (stated by the user 2026-12-09), in millimetres per second.
pub const WALK_SPEED: f64 = 5_000_000.0 / 3600.0;

/// A point farther than this from any walkable segment is not placed.
const MAX_SNAP: f64 = 500.0;

/// A point (latitude, longitude) and where it sits on the graph, `None` when too far from it.
pub type Placed = (f64, f64, Option<Snap>);

/// Side of a cell of the grids that find segments and points near a position, in metres.
const CELL: f64 = 100.0;

/// Metres per degree of latitude (mean Earth radius 6,371,008.8 m).
const METRES_PER_DEGREE: f64 = 6_371_008.8 * std::f64::consts::PI / 180.0;

/// Seconds to walk a distance in millimetres, rounded up.
pub fn seconds(millimetres: u32) -> u32 {
    (millimetres as f64 / WALK_SPEED).ceil() as u32
}

/// Millimetres walked in a number of seconds.
pub fn reach(seconds: u32) -> u32 {
    (seconds as f64 * WALK_SPEED) as u32
}

/// Seconds for a cost in milliseconds (the cycling and driving graphs), rounded up.
pub fn seconds_of(milliseconds: u32) -> u32 {
    milliseconds.div_ceil(1000)
}

/// Milliseconds in a number of seconds.
pub fn milliseconds(seconds: u32) -> u32 {
    seconds * 1000
}

/// A plane around a centre: metres east (x) and north (y).
#[derive(Debug, Clone, Copy)]
struct Projection {
    lat0: f64,
    lon0: f64,
    metres_per_degree_lon: f64,
}

impl Projection {
    fn new(lat0: f64, lon0: f64) -> Projection {
        Projection {
            lat0,
            lon0,
            metres_per_degree_lon: METRES_PER_DEGREE * lat0.to_radians().cos(),
        }
    }

    fn project(&self, lat: f64, lon: f64) -> (f64, f64) {
        (
            (lon - self.lon0) * self.metres_per_degree_lon,
            (lat - self.lat0) * METRES_PER_DEGREE,
        )
    }

    /// Back from the plane to a latitude and longitude.
    fn unproject(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            self.lat0 + y / METRES_PER_DEGREE,
            self.lon0 + x / self.metres_per_degree_lon,
        )
    }
}

/// How the best way from a search's origin reaches a point: through a node of its segment
/// (`true`: its second one), or along the segment both share, without reaching either end.
#[derive(Debug, Clone, Copy)]
enum Way {
    Via(u32, bool),
    Along,
}

/// Ids (of segments or points) by square cell of the plane.
#[derive(Debug, Default)]
struct Grid {
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl Grid {
    fn cell(x: f64, y: f64) -> (i32, i32) {
        ((x / CELL).floor() as i32, (y / CELL).floor() as i32)
    }

    fn insert(&mut self, cell: (i32, i32), id: u32) {
        self.cells.entry(cell).or_default().push(id);
    }

    /// The ids of the cells at Chebyshev distance `ring` from `centre` (the centre itself for 0).
    fn ring(&self, centre: (i32, i32), ring: i32) -> impl Iterator<Item = u32> + '_ {
        let (cx, cy) = centre;
        (-ring..=ring)
            .flat_map(move |dx| (-ring..=ring).map(move |dy| (dx, dy)))
            .filter(move |&(dx, dy)| dx.abs() == ring || dy.abs() == ring)
            .filter_map(move |(dx, dy)| self.cells.get(&(cx + dx, cy + dy)))
            .flatten()
            .copied()
    }
}

/// Where a point sits on the graph: on segment `segment` (a chain of OSM segments between two
/// nodes), `along` millimetres from its first node, `offset` millimetres from the point itself
/// (the straight line to the street).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snap {
    pub segment: u32,
    pub along: u32,
    pub offset: u32,
}

/// The cost of a closed direction.
const CLOSED: u32 = u32::MAX;
/// No node, no arc: a node not reached.
const NO_NODE: u32 = u32::MAX;
/// How a search reached a node straight from its origin, without an arc: back along the origin's
/// segment to its first node, or forward to its second.
const FROM_ORIGIN_BACK: u32 = u32::MAX - 1;
const FROM_ORIGIN_FORWARD: u32 = u32::MAX - 2;

/// A segment between two points and its speed each way, in millimetres per unit of cost
/// (`None`: closed that way).
#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub a: u32,
    pub b: u32,
    pub forward: Option<f64>,
    pub backward: Option<f64>,
}

/// The cost of a part `part` of a piece of length `length` costing `cost` whole.
fn share(cost: u32, part: u32, length: u32) -> u32 {
    if length == 0 {
        0
    } else {
        (cost as u64 * part as u64 / length as u64) as u32
    }
}

/// The graph of a network's largest strongly connected part, reduced to its intersections
/// (2026-12-14): OSM draws a street as a list of points, most of them only shaping its curve, with
/// two neighbours and nothing to choose there. The search only needs the points where ways
/// meet, end, or change speed or direction rules: the *nodes*. Between two nodes, the chain of
/// OSM segments (the *pieces*) is one *segment* of the graph, its cost the sum of its pieces'
/// costs. The pieces stay, for placing points (on the closest piece) and drawing paths (through
/// every point), and a cost part of the way along a segment is counted piece by piece, as when
/// every point was a node: the times are the same, on a graph several times smaller.
pub struct Graph {
    projection: Projection,
    /// The positions of the points kept (nodes and the points between them), on the plane, in metres.
    xy: Vec<(f64, f64)>,
    /// The point of each node.
    node_point: Vec<u32>,
    /// The segments: their nodes, lengths in millimetres, costs from the first node to the second
    /// and back (`CLOSED` for a direction not allowed).
    segments: Vec<(u32, u32)>,
    segment_length: Vec<u32>,
    segment_cost: Vec<(u32, u32)>,
    /// The pieces of segment s, in order from its first node, are `first_piece[s]..first_piece[s + 1]`
    /// of the following, each with its first point, where it starts along the segment, its length,
    /// its costs forward and back, and the costs of the pieces before it forward and back.
    first_piece: Vec<u32>,
    piece_point: Vec<u32>,
    piece_start: Vec<u32>,
    piece_length: Vec<u32>,
    piece_cost: Vec<(u32, u32)>,
    piece_before: Vec<(u32, u32)>,
    /// For each OSM segment kept (`pieces` index the grid): its two points, and its piece.
    osm_segments: Vec<(u32, u32)>,
    osm_piece: Vec<u32>,
    /// Whether the OSM segment runs against its segment's direction.
    osm_reversed: Vec<bool>,
    /// Millimetres per unit of cost off the graph (the straight line from a point to its segment).
    connector: f64,
    /// Adjacency in compressed form: the arcs out of node n are `first[n]..first[n + 1]`, toward
    /// `neighbour[…]` at `cost[…]`, along segment `arc_segment[…] >> 1`, backwards if its last bit is 1.
    first: Vec<u32>,
    neighbour: Vec<u32>,
    cost: Vec<u32>,
    arc_segment: Vec<u32>,
    /// The OSM segments by cell.
    grid: Grid,
}

impl Graph {
    /// The walking graph of points (latitude, longitude) joined by segments, reduced to its
    /// largest connected part: costs in millimetres, both ways.
    pub fn new(points: &[(f64, f64)], segments: &[(u32, u32)]) -> Graph {
        let links: Vec<Link> = segments
            .iter()
            .map(|&(a, b)| Link {
                a,
                b,
                forward: Some(1.0),
                backward: Some(1.0),
            })
            .collect();
        Graph::with_links(points, &links, 1.0)
    }

    /// A graph of points joined by links, reduced to its largest strongly connected part (every
    /// node of it reaches every other, following the directions: a one-way street out of a
    /// closed area cannot be entered, nor one into it left), then to its intersections;
    /// `connector`: the speed off the graph, in millimetres per unit of cost.
    pub fn with_links(points: &[(f64, f64)], links: &[Link], connector: f64) -> Graph {
        let mut arcs = Vec::new();
        for l in links {
            if l.forward.is_some() {
                arcs.push((l.a, l.b));
            }
            if l.backward.is_some() {
                arcs.push((l.b, l.a));
            }
        }
        let keep = largest_component(points.len(), &arcs);
        // New indices for the points kept.
        let mut renumber = vec![u32::MAX; points.len()];
        let mut kept_points = Vec::new();
        for (i, &k) in keep.iter().enumerate() {
            if k {
                renumber[i] = kept_points.len() as u32;
                kept_points.push(points[i]);
            }
        }
        let (lat_min, lat_max, lon_min, lon_max) = kept_points.iter().fold(
            (f64::MAX, f64::MIN, f64::MAX, f64::MIN),
            |(a, b, c, d), &(lat, lon)| (a.min(lat), b.max(lat), c.min(lon), d.max(lon)),
        );
        let projection = Projection::new((lat_min + lat_max) / 2.0, (lon_min + lon_max) / 2.0);
        let xy: Vec<(f64, f64)> = kept_points
            .iter()
            .map(|&(lat, lon)| projection.project(lat, lon))
            .collect();

        // The OSM segments kept, their lengths, speeds and costs.
        let mut osm_segments = Vec::new();
        let mut osm_length = Vec::new();
        let mut osm_speed = Vec::new();
        let mut osm_cost = Vec::new();
        for link in links {
            if keep[link.a as usize] && keep[link.b as usize] {
                let (a, b) = (renumber[link.a as usize], renumber[link.b as usize]);
                let length = millimetres(xy[a as usize], xy[b as usize]);
                let cost = |speed: Option<f64>| {
                    speed.map_or(CLOSED, |v| (length as f64 / v).round() as u32)
                };
                osm_segments.push((a, b));
                osm_length.push(length);
                osm_speed.push((link.forward, link.backward));
                osm_cost.push((cost(link.forward), cost(link.backward)));
            }
        }

        // The OSM segments at each point.
        let n = xy.len();
        let mut at_first = vec![0u32; n + 1];
        for &(a, b) in &osm_segments {
            at_first[a as usize + 1] += 1;
            at_first[b as usize + 1] += 1;
        }
        for i in 0..n {
            at_first[i + 1] += at_first[i];
        }
        let mut fill = at_first.clone();
        let mut at = vec![0u32; at_first[n] as usize];
        for (s, &(a, b)) in osm_segments.iter().enumerate() {
            for p in [a, b] {
                at[fill[p as usize] as usize] = s as u32;
                fill[p as usize] += 1;
            }
        }
        let other = |s: u32, p: u32| {
            let (a, b) = osm_segments[s as usize];
            if a == p {
                b
            } else {
                a
            }
        };
        // Speed along an OSM segment leaving point p, and back to it.
        let leaving = |s: u32, p: u32| {
            let (a, _) = osm_segments[s as usize];
            let (forward, backward) = osm_speed[s as usize];
            if a == p {
                (forward, backward)
            } else {
                (backward, forward)
            }
        };
        // A point is a node unless it only joins two OSM segments to two other points, the way
        // through it at the same speed (or closed) each way.
        let is_node: Vec<bool> = (0..n as u32)
            .map(|p| {
                let here = &at[at_first[p as usize] as usize..at_first[p as usize + 1] as usize];
                let [s, t] = here else { return true };
                let (o, q) = (other(*s, p), other(*t, p));
                if o == p || q == p || o == q {
                    return true;
                }
                // Through p from o to q: in along s (backwards as it leaves p), out along t.
                let (s_out, s_in) = leaving(*s, p);
                let (t_out, t_in) = leaving(*t, p);
                !(s_in == t_out && t_in == s_out)
            })
            .collect();

        // The segments: from each node, along each OSM segment not taken yet, to the next node.
        let mut node_of = vec![u32::MAX; n];
        let mut node_point = Vec::new();
        let add_node = |p: u32, node_of: &mut Vec<u32>, node_point: &mut Vec<u32>| {
            node_of[p as usize] = node_point.len() as u32;
            node_point.push(p);
        };
        for p in 0..n as u32 {
            if is_node[p as usize] {
                add_node(p, &mut node_of, &mut node_point);
            }
        }
        let mut taken = vec![false; osm_segments.len()];
        let mut segments = Vec::new();
        let mut segment_length = Vec::new();
        let mut segment_cost = Vec::new();
        let mut first_piece = vec![0u32];
        let (mut piece_point, mut piece_start, mut piece_length) =
            (Vec::new(), Vec::new(), Vec::new());
        let (mut piece_cost, mut piece_before) = (Vec::new(), Vec::new());
        let mut osm_piece = vec![u32::MAX; osm_segments.len()];
        let mut osm_reversed = vec![false; osm_segments.len()];
        let mut chain = |start: u32, first: u32, node_of: &Vec<u32>, taken: &mut Vec<bool>| {
            let id = segments.len() as u32;
            let (mut point, mut s) = (start, first);
            let (mut length, mut forward, mut backward) = (0u32, 0u32, 0u32);
            loop {
                taken[s as usize] = true;
                let (a, _) = osm_segments[s as usize];
                let reversed = a != point;
                let (f, b) = osm_cost[s as usize];
                let (f, b) = if reversed { (b, f) } else { (f, b) };
                osm_piece[s as usize] = piece_point.len() as u32;
                osm_reversed[s as usize] = reversed;
                piece_point.push(point);
                piece_start.push(length);
                piece_length.push(osm_length[s as usize]);
                piece_cost.push((f, b));
                piece_before.push((forward, backward));
                length += osm_length[s as usize];
                forward = if f == CLOSED || forward == CLOSED {
                    CLOSED
                } else {
                    forward + f
                };
                backward = if b == CLOSED || backward == CLOSED {
                    CLOSED
                } else {
                    backward + b
                };
                point = other(s, point);
                if node_of[point as usize] != u32::MAX {
                    break;
                }
                let here =
                    &at[at_first[point as usize] as usize..at_first[point as usize + 1] as usize];
                s = if here[0] == s { here[1] } else { here[0] };
            }
            segments.push((node_of[start as usize], node_of[point as usize]));
            segment_length.push(length);
            segment_cost.push((forward, backward));
            first_piece.push(piece_point.len() as u32);
            id
        };
        for p in 0..n as u32 {
            if !is_node[p as usize] {
                continue;
            }
            for k in at_first[p as usize]..at_first[p as usize + 1] {
                let s = at[k as usize];
                if !taken[s as usize] {
                    chain(p, s, &node_of, &mut taken);
                }
            }
        }
        // Loops of points none of which is a node (a ring with no way into it): one becomes a node.
        for s in 0..osm_segments.len() as u32 {
            if !taken[s as usize] {
                let p = osm_segments[s as usize].0;
                add_node(p, &mut node_of, &mut node_point);
                chain(p, s, &node_of, &mut taken);
            }
        }

        let nodes = node_point.len();
        let mut first = vec![0u32; nodes + 1];
        let open = |c: u32| c != CLOSED;
        for (&(a, b), &(forward, backward)) in segments.iter().zip(&segment_cost) {
            first[a as usize + 1] += open(forward) as u32;
            first[b as usize + 1] += open(backward) as u32;
        }
        for i in 0..nodes {
            first[i + 1] += first[i];
        }
        let mut fill = first.clone();
        let mut neighbour = vec![0u32; first[nodes] as usize];
        let mut cost = vec![0u32; first[nodes] as usize];
        let mut arc_segment = vec![0u32; first[nodes] as usize];
        for (s, (&(a, b), &(forward, backward))) in segments.iter().zip(&segment_cost).enumerate() {
            for (from, to, c, back) in [(a, b, forward, 0), (b, a, backward, 1)] {
                if open(c) {
                    let slot = fill[from as usize] as usize;
                    neighbour[slot] = to;
                    cost[slot] = c;
                    arc_segment[slot] = (s as u32) << 1 | back;
                    fill[from as usize] += 1;
                }
            }
        }

        // Each OSM segment goes in every cell of its bounding box (they are short).
        let mut grid = Grid::default();
        for (i, &(a, b)) in osm_segments.iter().enumerate() {
            let (ca, cb) = (
                Grid::cell(xy[a as usize].0, xy[a as usize].1),
                Grid::cell(xy[b as usize].0, xy[b as usize].1),
            );
            for cx in ca.0.min(cb.0)..=ca.0.max(cb.0) {
                for cy in ca.1.min(cb.1)..=ca.1.max(cb.1) {
                    grid.insert((cx, cy), i as u32);
                }
            }
        }

        Graph {
            projection,
            xy,
            node_point,
            segments,
            segment_length,
            segment_cost,
            first_piece,
            piece_point,
            piece_start,
            piece_length,
            piece_cost,
            piece_before,
            osm_segments,
            osm_piece,
            osm_reversed,
            connector,
            first,
            neighbour,
            cost,
            arc_segment,
            grid,
        }
    }

    /// The nodes the searches go through (intersections, ends of ways, changes of rules).
    pub fn node_count(&self) -> usize {
        self.node_point.len()
    }

    /// The segments between nodes.
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// The OSM segments kept, which the segments chain.
    pub fn piece_count(&self) -> usize {
        self.osm_segments.len()
    }

    /// The position of a latitude and longitude on the graph's plane, in metres.
    fn project(&self, lat: f64, lon: f64) -> (f64, f64) {
        self.projection.project(lat, lon)
    }

    /// The closest point of the closest OSM segment, if one is within `MAX_SNAP`, as a place
    /// along its segment. The cells are searched ring by ring around the point's cell; once the
    /// best found is closer than the next ring can be, no farther cell can hold a closer one.
    pub fn snap(&self, lat: f64, lon: f64) -> Option<Snap> {
        let p = self.project(lat, lon);
        let centre = Grid::cell(p.0, p.1);
        let mut best: Option<(f64, u32, f64)> = None; // (distance, OSM segment, fraction from its first point)
        for ring in 0..=(MAX_SNAP / CELL).ceil() as i32 + 1 {
            for osm in self.grid.ring(centre, ring) {
                let (a, b) = self.osm_segments[osm as usize];
                let (distance, fraction) = to_segment(p, self.xy[a as usize], self.xy[b as usize]);
                if best.is_none_or(|(d, _, _)| distance < d) {
                    best = Some((distance, osm, fraction));
                }
            }
            if let Some((distance, _, _)) = best {
                if distance <= ring as f64 * CELL {
                    break;
                }
            }
        }
        let (distance, osm, fraction) = best?;
        if distance > MAX_SNAP {
            return None;
        }
        let piece = self.osm_piece[osm as usize] as usize;
        let length = self.piece_length[piece];
        let from_first = (fraction * length as f64).round() as u32;
        let into = if self.osm_reversed[osm as usize] {
            length - from_first
        } else {
            from_first
        };
        Some(Snap {
            segment: self.segment_of(piece),
            along: self.piece_start[piece] + into,
            offset: (distance * 1000.0).round() as u32,
        })
    }

    /// The segment a piece belongs to.
    fn segment_of(&self, piece: usize) -> u32 {
        (self.first_piece.partition_point(|&f| f as usize <= piece) - 1) as u32
    }

    /// The piece of `segment` holding the place `along` millimetres from its first node.
    fn piece_at(&self, segment: u32, along: u32) -> usize {
        let pieces = self.first_piece[segment as usize] as usize
            ..self.first_piece[segment as usize + 1] as usize;
        let starts = &self.piece_start[pieces.clone()];
        pieces.start + starts.partition_point(|&s| s <= along).max(1) - 1
    }

    /// The cost from a place on a segment to its first node (going back) and to its second
    /// (going forward), piece by piece; `CLOSED` where the segment is.
    fn place_to_ends(&self, segment: u32, along: u32) -> (u32, u32) {
        let (forward, backward) = self.segment_cost[segment as usize];
        let i = self.piece_at(segment, along);
        let (f, b) = self.piece_cost[i];
        let (before_f, before_b) = self.piece_before[i];
        let (start, length) = (self.piece_start[i], self.piece_length[i]);
        let back = if backward == CLOSED {
            CLOSED
        } else {
            before_b + share(b, along - start, length)
        };
        let ahead = if forward == CLOSED {
            CLOSED
        } else {
            forward - before_f - f + share(f, start + length - along, length)
        };
        (back, ahead)
    }

    /// The cost from a segment's first node to a place on it (forward), and from its second (back).
    fn ends_to(&self, segment: u32, along: u32) -> (u32, u32) {
        let (forward, backward) = self.segment_cost[segment as usize];
        let i = self.piece_at(segment, along);
        let (f, b) = self.piece_cost[i];
        let (before_f, before_b) = self.piece_before[i];
        let (start, length) = (self.piece_start[i], self.piece_length[i]);
        let from_first = if forward == CLOSED {
            CLOSED
        } else {
            before_f + share(f, along - start, length)
        };
        let from_second = if backward == CLOSED {
            CLOSED
        } else {
            backward - before_b - b + share(b, start + length - along, length)
        };
        (from_first, from_second)
    }

    /// The cost along one segment from one place on it to another, without reaching its ends.
    fn between(&self, segment: u32, from: u32, to: u32) -> u32 {
        let (forward, backward) = self.segment_cost[segment as usize];
        let (i, j) = (self.piece_at(segment, from), self.piece_at(segment, to));
        if to >= from {
            if forward == CLOSED {
                return CLOSED;
            }
            if i == j {
                return share(self.piece_cost[i].0, to - from, self.piece_length[i]);
            }
            let (f_i, f_j) = (self.piece_cost[i].0, self.piece_cost[j].0);
            share(
                f_i,
                self.piece_start[i] + self.piece_length[i] - from,
                self.piece_length[i],
            ) + (self.piece_before[j].0 - self.piece_before[i].0 - f_i)
                + share(f_j, to - self.piece_start[j], self.piece_length[j])
        } else {
            if backward == CLOSED {
                return CLOSED;
            }
            if i == j {
                return share(self.piece_cost[i].1, from - to, self.piece_length[i]);
            }
            let (b_i, b_j) = (self.piece_cost[i].1, self.piece_cost[j].1);
            share(b_i, from - self.piece_start[i], self.piece_length[i])
                + (self.piece_before[i].1 - self.piece_before[j].1 - b_j)
                + share(
                    b_j,
                    self.piece_start[j] + self.piece_length[j] - to,
                    self.piece_length[j],
                )
        }
    }

    /// The cost of the straight line between a point and its segment.
    fn off_graph(&self, snap: &Snap) -> u32 {
        (snap.offset as f64 / self.connector).round() as u32
    }

    /// Fills `search` with the cost from `from` to every node within `max` (the straight line
    /// to the street included): for the walking graph, the distance in millimetres.
    pub fn walk(&self, search: &mut Search, from: &Snap, max: u32) {
        self.search(search, from, max, |_, _| false);
    }

    /// As `walk`, but stops as soon as the best way to each of `targets` is known: `distance` and
    /// `path` then answer for these targets only (other points may be left with a longer way, or
    /// none). For a few targets close to the origin, a fraction of the work.
    pub fn walk_toward(&self, search: &mut Search, from: &Snap, max: u32, targets: &[Snap]) {
        let mut pending: Vec<&Snap> = targets.iter().collect();
        self.search(search, from, max, |search, reached| {
            // A target is settled once its best way known so far costs no more than any way still
            // to come: every such way passes through a node at least `reached` away, then a
            // part of the target's segment and the straight line to it, both never negative.
            pending.retain(|to| {
                self.best(search, from, to, u32::MAX)
                    .is_none_or(|(cost, _)| cost > reached.saturating_add(self.off_graph(to)))
            });
            pending.is_empty()
        });
    }

    /// Dijkstra from `from` within `max`, until the nodes run out or `done(search, distance)`,
    /// asked at each node taken from the heap with its distance, says to stop.
    fn search(
        &self,
        search: &mut Search,
        from: &Snap,
        max: u32,
        mut done: impl FnMut(&Search, u32) -> bool,
    ) {
        search.reset(self.node_count());
        let (a, b) = self.segments[from.segment as usize];
        let (back, ahead) = self.place_to_ends(from.segment, from.along);
        let off = self.off_graph(from);
        if back != CLOSED {
            search.seed(a, off + back, max, FROM_ORIGIN_BACK);
        }
        if ahead != CLOSED {
            search.seed(b, off + ahead, max, FROM_ORIGIN_FORWARD);
        }
        if done(search, 0) {
            return;
        }
        while let Some(Reverse((distance, node))) = search.heap.pop() {
            if distance > search.distance[node as usize] {
                continue; // an older, longer entry for a node reached since by a shorter way
            }
            search.settled += 1;
            if done(search, distance) {
                return;
            }
            for arc in self.first[node as usize]..self.first[node as usize + 1] {
                let next = distance + self.cost[arc as usize];
                search.seed(self.neighbour[arc as usize], next, max, arc);
            }
        }
    }

    /// After `walk(search, from, max)`: the cost from `from` to the point placed at `to`, if
    /// within `max`.
    pub fn distance(&self, search: &Search, from: &Snap, to: &Snap, max: u32) -> Option<u32> {
        self.best(search, from, to, max).map(|(cost, _)| cost)
    }

    /// After `walk(search, from, max)`: the points (latitude, longitude) of the best way from
    /// `from` to `to`, if within `max`: where `from` meets its street, every point of the streets
    /// passed, where `to` meets its street (the straight lines to the points themselves are the
    /// caller's).
    pub fn path(
        &self,
        search: &Search,
        from: &Snap,
        to: &Snap,
        max: u32,
    ) -> Option<Vec<(f64, f64)>> {
        let (_, way) = self.best(search, from, to, max)?;
        let mut points = vec![self.foot(from)];
        match way {
            Way::Along => self.points_between(to.segment, from.along, to.along, &mut points),
            Way::Via(last, entered_by_second) => {
                // The arcs back to the origin, then forward.
                let mut arcs = Vec::new();
                let mut node = last;
                let left_by = loop {
                    let arc = search.previous[node as usize];
                    if arc == FROM_ORIGIN_BACK || arc == FROM_ORIGIN_FORWARD {
                        break arc;
                    }
                    arcs.push(arc);
                    let segment = self.arc_segment[arc as usize];
                    let (a, b) = self.segments[(segment >> 1) as usize];
                    node = if segment & 1 == 0 { a } else { b };
                };
                // From the origin's place to the end of its segment it left by.
                let end = if left_by == FROM_ORIGIN_BACK {
                    0
                } else {
                    self.segment_length[from.segment as usize]
                };
                self.points_between(from.segment, from.along, end, &mut points);
                for &arc in arcs.iter().rev() {
                    let segment = self.arc_segment[arc as usize];
                    let s = segment >> 1;
                    let length = self.segment_length[s as usize];
                    if segment & 1 == 0 {
                        self.points_between(s, 0, length, &mut points);
                    } else {
                        self.points_between(s, length, 0, &mut points);
                    }
                }
                let start = if entered_by_second {
                    self.segment_length[to.segment as usize]
                } else {
                    0
                };
                self.points_between(to.segment, start, to.along, &mut points);
            }
        }
        points.push(self.foot(to));
        points.dedup();
        Some(
            points
                .into_iter()
                .map(|p| self.projection.unproject(p))
                .collect(),
        )
    }

    /// Appends the points of `segment` from the place `from` along it to the place `to`, both
    /// ends included (a place between two points: its position).
    fn points_between(&self, segment: u32, from: u32, to: u32, points: &mut Vec<(f64, f64)>) {
        points.push(self.position(segment, from));
        let pieces = self.first_piece[segment as usize] as usize
            ..self.first_piece[segment as usize + 1] as usize;
        let inner: Vec<usize> = pieces
            .filter(|&i| {
                let s = self.piece_start[i];
                s > from.min(to) && s < from.max(to)
            })
            .collect();
        if to >= from {
            points.extend(inner.iter().map(|&i| self.xy[self.piece_point[i] as usize]));
        } else {
            points.extend(
                inner
                    .iter()
                    .rev()
                    .map(|&i| self.xy[self.piece_point[i] as usize]),
            );
        }
        points.push(self.position(segment, to));
    }

    /// The position on the plane of the place `along` millimetres from a segment's first node.
    fn position(&self, segment: u32, along: u32) -> (f64, f64) {
        let i = self.piece_at(segment, along);
        let (x0, y0) = self.xy[self.piece_point[i] as usize];
        let (x1, y1) = if i + 1 < self.first_piece[segment as usize + 1] as usize {
            self.xy[self.piece_point[i + 1] as usize]
        } else {
            self.xy[self.node_point[self.segments[segment as usize].1 as usize] as usize]
        };
        let length = self.piece_length[i];
        let f = if length == 0 {
            0.0
        } else {
            (along - self.piece_start[i]) as f64 / length as f64
        };
        (x0 + (x1 - x0) * f, y0 + (y1 - y0) * f)
    }

    /// Where a placed point meets its street, on the plane.
    fn foot(&self, snap: &Snap) -> (f64, f64) {
        self.position(snap.segment, snap.along)
    }

    /// The cost of the best way from the search's origin to `to`, and how it gets there.
    fn best(&self, search: &Search, from: &Snap, to: &Snap, max: u32) -> Option<(u32, Way)> {
        let (a, b) = self.segments[to.segment as usize];
        let (from_first, from_second) = self.ends_to(to.segment, to.along);
        let via = |node: u32, rest: u32| search.distance[node as usize].saturating_add(rest);
        let mut best = (u32::MAX, Way::Along);
        if from_first != CLOSED {
            let cost = via(a, from_first);
            if cost < best.0 {
                best = (cost, Way::Via(a, false));
            }
        }
        if from_second != CLOSED {
            let cost = via(b, from_second);
            if cost < best.0 {
                best = (cost, Way::Via(b, true));
            }
        }
        if from.segment == to.segment {
            // Along their common segment, without reaching either end.
            let cost = self.between(to.segment, from.along, to.along);
            if cost != CLOSED {
                let cost = self.off_graph(from) + cost;
                if cost < best.0 {
                    best = (cost, Way::Along);
                }
            }
        }
        let total = best.0.saturating_add(self.off_graph(to));
        (total <= max).then_some((total, best.1))
    }
}

/// The working memory of a Dijkstra: reused from one search to the next, only the nodes reached
/// are reset (one search touches a few thousand nodes of hundreds of thousands).
#[derive(Default)]
pub struct Search {
    distance: Vec<u32>,
    /// The arc each node was reached by (`FROM_ORIGIN_…` for the first ones), to draw paths.
    previous: Vec<u32>,
    touched: Vec<u32>,
    heap: BinaryHeap<Reverse<(u32, u32)>>,
    /// The nodes taken from the heap by the last search: its work.
    settled: usize,
}

impl Search {
    fn reset(&mut self, nodes: usize) {
        if self.distance.len() != nodes {
            self.distance = vec![u32::MAX; nodes];
            self.previous = vec![NO_NODE; nodes];
        } else {
            for &node in &self.touched {
                self.distance[node as usize] = u32::MAX;
            }
        }
        self.touched.clear();
        self.heap.clear();
        self.settled = 0;
    }

    /// The nodes the last search settled (took from its heap): a measure of its work.
    pub fn settled(&self) -> usize {
        self.settled
    }

    /// Records a distance to a node, reached by `previous`, if it is within `max` and shorter
    /// than the one known.
    fn seed(&mut self, node: u32, distance: u32, max: u32, previous: u32) {
        let known = &mut self.distance[node as usize];
        if distance <= max && distance < *known {
            if *known == u32::MAX {
                self.touched.push(node);
            }
            *known = distance;
            self.previous[node as usize] = previous;
            self.heap.push(Reverse((distance, node)));
        }
    }
}

/// The walks within reach between placed points: for each source, the points it reaches in at
/// most `max_seconds`, with the time (itself excluded). Points not placed (`None`) neither
/// reach nor are reached.
pub fn walks_between(
    graph: &Graph,
    sources: &[(f64, f64, Option<Snap>)],
    points: &[(f64, f64, Option<Snap>)],
    max_seconds: u32,
    same_set: bool,
) -> Vec<Vec<(u32, u32)>> {
    let max = reach(max_seconds);
    // The points by cell: a walk is never shorter than the straight line, so only the points
    // within `max` as the crow flies are looked at.
    let mut grid = Grid::default();
    let xy: Vec<(f64, f64)> = points
        .iter()
        .map(|&(lat, lon, _)| graph.project(lat, lon))
        .collect();
    for (i, &(x, y)) in xy.iter().enumerate() {
        if points[i].2.is_some() {
            grid.insert(Grid::cell(x, y), i as u32);
        }
    }
    let rings = (max as f64 / 1000.0 / CELL).ceil() as i32 + 1;
    let indexed: Vec<(usize, &Placed)> = sources.iter().enumerate().collect();
    in_parallel(&indexed, |search, &(s, &(lat, lon, snap))| {
        let mut reached = Vec::new();
        if let Some(from) = snap {
            graph.walk(search, &from, max);
            let p = graph.project(lat, lon);
            let centre = Grid::cell(p.0, p.1);
            for ring in 0..=rings {
                for i in grid.ring(centre, ring) {
                    if same_set && i as usize == s {
                        continue;
                    }
                    let to = points[i as usize]
                        .2
                        .expect("only placed points are in the grid");
                    if let Some(d) = graph.distance(search, &from, &to, max) {
                        reached.push((i, seconds(d)));
                    }
                }
            }
            reached.sort_unstable();
        }
        reached
    })
}

/// `work` on every item, on as many threads as the machine has cores (fewer for fewer items),
/// each thread with its own `Search`; the results in the items' order.
///
/// Each thread takes the next item not taken yet, until none is left: items of unequal work (a
/// bike search takes twice a car's) keep every thread busy until the end, which fixed shares of
/// the items would not. The next item is a counter shared by the threads (`AtomicUsize`:
/// `fetch_add` hands each number out once, without a lock).
///
/// `std::thread::scope` lets the threads borrow `items` and `work` (they are sure to end
/// before the function returns), so nothing needs to be copied or wrapped in an `Arc`.
pub fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    work: impl Fn(&mut Search, &T) -> R + Sync,
) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let next = AtomicUsize::new(0);
    let mut results: Vec<Option<R>> = items.iter().map(|_| None).collect();
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..cores.min(items.len()))
            .map(|_| {
                let (work, next) = (&work, &next);
                scope.spawn(move || {
                    let mut search = Search::default();
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(i) else { break };
                        done.push((i, work(&mut search, item)));
                    }
                    done
                })
            })
            .collect();
        for handle in handles {
            for (i, result) in handle.join().expect("a walking thread panicked") {
                results[i] = Some(result);
            }
        }
    });
    results
        .into_iter()
        .map(|r| r.expect("every item is taken by a thread"))
        .collect()
}

/// Which nodes belong to the largest strongly connected part of the directed graph of `arcs`.
fn largest_component(n: usize, arcs: &[(u32, u32)]) -> Vec<bool> {
    // Kosaraju: a depth-first search orders the nodes by the end of their visit; then, taken in
    // the reverse of that order, the nodes reached backwards and not yet placed form a component.
    let adjacency = |reverse: bool| {
        let mut first = vec![0u32; n + 1];
        for &(a, b) in arcs {
            let from = if reverse { b } else { a };
            first[from as usize + 1] += 1;
        }
        for i in 0..n {
            first[i + 1] += first[i];
        }
        let mut fill = first.clone();
        let mut next = vec![0u32; arcs.len()];
        for &(a, b) in arcs {
            let (from, to) = if reverse { (b, a) } else { (a, b) };
            next[fill[from as usize] as usize] = to;
            fill[from as usize] += 1;
        }
        (first, next)
    };
    let (first, next) = adjacency(false);
    let mut finished = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    // The stack holds a node and the position of its next neighbour to look at (no recursion: a
    // path can be thousands of nodes long).
    let mut stack: Vec<(u32, u32)> = Vec::new();
    for start in 0..n as u32 {
        if seen[start as usize] {
            continue;
        }
        seen[start as usize] = true;
        stack.push((start, first[start as usize]));
        while let Some(top) = stack.last_mut() {
            let (node, position) = *top;
            if position < first[node as usize + 1] {
                top.1 += 1;
                let to = next[position as usize];
                if !seen[to as usize] {
                    seen[to as usize] = true;
                    stack.push((to, first[to as usize]));
                }
            } else {
                finished.push(node);
                stack.pop();
            }
        }
    }
    let (first, next) = adjacency(true);
    let mut component = vec![u32::MAX; n];
    let mut size = Vec::new();
    let mut todo = Vec::new();
    for &root in finished.iter().rev() {
        if component[root as usize] != u32::MAX {
            continue;
        }
        let id = size.len() as u32;
        size.push(0u32);
        component[root as usize] = id;
        todo.push(root);
        while let Some(node) = todo.pop() {
            size[id as usize] += 1;
            for &to in &next[first[node as usize] as usize..first[node as usize + 1] as usize] {
                if component[to as usize] == u32::MAX {
                    component[to as usize] = id;
                    todo.push(to);
                }
            }
        }
    }
    let mut has_arc = vec![false; n];
    for &(a, b) in arcs {
        has_arc[a as usize] = true;
        has_arc[b as usize] = true;
    }
    let largest = (0..n)
        .filter(|&i| has_arc[i])
        .max_by_key(|&i| size[component[i] as usize])
        .map(|i| component[i]);
    (0..n)
        .map(|i| has_arc[i] && Some(component[i]) == largest)
        .collect()
}

fn millimetres(a: (f64, f64), b: (f64, f64)) -> u32 {
    ((a.0 - b.0).hypot(a.1 - b.1) * 1000.0).round() as u32
}

/// The distance in metres from `p` to the segment [a, b], and where its closest point lies
/// (0 at a, 1 at b).
fn to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let squared = dx * dx + dy * dy;
    let t = if squared == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / squared).clamp(0.0, 1.0)
    };
    let closest = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - closest.0).hypot(p.1 - closest.1), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether two lists of points (latitude, longitude) are the same within about a centimetre.
    fn close(path: Vec<(f64, f64)>, want: &[(f64, f64)]) -> bool {
        path.len() == want.len()
            && path
                .iter()
                .zip(want)
                .all(|(a, b)| (a.0 - b.0).abs() < 1e-7 && (a.1 - b.1).abs() < 1e-7)
    }

    #[test]
    fn in_parallel_keeps_the_order() {
        let items: Vec<u32> = (0..1001).collect();
        let doubled = in_parallel(&items, |_, &i| i * 2);
        assert_eq!(doubled, items.iter().map(|i| i * 2).collect::<Vec<_>>());
        assert!(in_parallel(&[] as &[u32], |_, &i| i).is_empty());
    }

    /// Degrees of latitude for a number of metres north, of longitude for metres east (at the
    /// graph's centre, close enough here).
    fn north(metres: f64) -> f64 {
        metres / METRES_PER_DEGREE
    }

    fn east(metres: f64) -> f64 {
        metres / (METRES_PER_DEGREE * 43.6f64.to_radians().cos())
    }

    /// A square of 100 m (0 —— 1 / 3 —— 2, sides 0-1, 1-2, 2-3, 3-0), and an island segment
    /// 4-5 far away, around 43.6° N.
    fn square() -> Graph {
        let (lat, lon) = (43.6, 1.44);
        let points = [
            (lat, lon),
            (lat, lon + east(100.0)),
            (lat - north(100.0), lon + east(100.0)),
            (lat - north(100.0), lon),
            (lat + north(5000.0), lon),
            (lat + north(5000.0), lon + east(10.0)),
        ];
        Graph::new(&points, &[(0, 1), (1, 2), (2, 3), (3, 0), (4, 5)])
    }

    #[test]
    fn largest_part_only() {
        // The island left out; the square, a loop without any crossing, becomes one node (a
        // corner) and one segment round it, through its four sides.
        let graph = square();
        assert_eq!(graph.node_count(), 1);
        assert_eq!(graph.segment_count(), 1);
        assert_eq!(graph.piece_count(), 4);
    }

    #[test]
    fn snapping_to_the_closest_street() {
        let graph = square();
        let (lat, lon) = (43.6, 1.44);
        // 30 m along the top side, 20 m above it.
        let snap = graph.snap(lat + north(20.0), lon + east(30.0)).unwrap();
        let foot = graph.projection.unproject(graph.foot(&snap));
        assert!(close(vec![foot], &[(lat, lon + east(30.0))]), "{foot:?}");
        assert!(snap.offset.abs_diff(20_000) < 400, "{}", snap.offset);
        // Too far from any street.
        assert!(graph.snap(lat + north(800.0), lon).is_none());
    }

    #[test]
    fn the_closest_street_may_be_in_the_next_cell() {
        // Three streets running north–south at x = −95, 4 and 95 m, joined at y = ±200 m, so
        // that the graph's centre is x = 0, a border between two cells. A point at x = −2 m sees
        // the street at −95 m in its own cell, but the one at 4 m, in the next cell, is closer.
        let (lat, lon) = (43.6, 1.44);
        let mut points = Vec::new();
        for x in [-95.0, 4.0, 95.0] {
            points.push((lat + north(200.0), lon + east(x)));
            points.push((lat - north(200.0), lon + east(x)));
        }
        let graph = Graph::new(
            &points,
            &[(0, 1), (2, 3), (4, 5), (0, 2), (2, 4), (1, 3), (3, 5)],
        );
        let snap = graph.snap(lat, lon + east(-2.0)).unwrap();
        let foot = graph.projection.unproject(graph.foot(&snap));
        assert!(close(vec![foot], &[(lat, lon + east(4.0))]), "{foot:?}");
        assert!(snap.offset.abs_diff(6_000) < 100, "{}", snap.offset);
    }

    #[test]
    fn walking_around_the_square() {
        let graph = square();
        let (lat, lon) = (43.6, 1.44);
        let from = graph.snap(lat + north(10.0), lon + east(30.0)).unwrap(); // top, 30 m from 0
        let to = graph.snap(lat - north(100.0), lon + east(80.0)).unwrap(); // bottom, 20 m from 2
        let mut search = Search::default();
        graph.walk(&mut search, &from, 1_000_000);
        // 10 m to the street, then 30 + 100 + 80 (by 0 and 3) or 70 + 100 + 20 (by 1 and 2).
        let d = graph.distance(&search, &from, &to, 1_000_000).unwrap();
        assert!(d.abs_diff(200_000) < 2_000, "{d}");
        // The same search with a smaller bound does not reach it.
        graph.walk(&mut search, &from, 150_000);
        assert_eq!(graph.distance(&search, &from, &to, 150_000), None);
    }

    #[test]
    fn along_one_segment() {
        let graph = square();
        let (lat, lon) = (43.6, 1.44);
        let from = graph.snap(lat, lon + east(40.0)).unwrap();
        let to = graph.snap(lat, lon + east(55.0)).unwrap();
        let mut search = Search::default();
        graph.walk(&mut search, &from, 1_000_000);
        let d = graph.distance(&search, &from, &to, 1_000_000).unwrap();
        assert!(d.abs_diff(15_000) < 500, "{d}");
    }

    #[test]
    fn walks_between_points() {
        let graph = square();
        let (lat, lon) = (43.6, 1.44);
        let place = |dn: f64, de: f64| {
            let (la, lo) = (lat + north(dn), lon + east(de));
            (la, lo, graph.snap(la, lo))
        };
        let points = [
            place(0.0, 0.0),
            place(-100.0, 100.0),
            place(0.0, 50.0),
            place(800.0, 0.0),
        ];
        assert!(points[3].2.is_none());
        // 300 s at 5 km/h: 416 m; 0 to 1 is 200 m (144 s), 0 to 2 50 m (36 s), 2 to 1 150 m (108 s).
        let walks = walks_between(&graph, &points, &points, 300, true);
        let only = |w: &Vec<(u32, u32)>| w.iter().map(|&(i, _)| i).collect::<Vec<_>>();
        assert_eq!(only(&walks[0]), [1, 2]);
        assert_eq!(only(&walks[2]), [0, 1]);
        assert!(walks[3].is_empty());
        let time = |s: usize, t: u32| walks[s].iter().find(|&&(i, _)| i == t).unwrap().1;
        assert!(time(0, 1).abs_diff(144) <= 2, "{}", time(0, 1));
        assert!(time(0, 2).abs_diff(36) <= 1, "{}", time(0, 2));
        // 120 s: 166 m; 0 no longer reaches 1.
        let walks = walks_between(&graph, &points, &points, 120, true);
        assert_eq!(only(&walks[0]), [2]);
    }

    #[test]
    fn seconds_at_five_kilometres_an_hour() {
        assert_eq!(seconds(5_000_000), 3600);
        assert_eq!(seconds(1), 1);
        assert_eq!(reach(3600), 5_000_000);
    }

    #[test]
    fn one_way_segments_and_costs() {
        // 0 —— 1 —— 2 eastwards, 100 m each: 0-1 both ways at 2 mm per unit, 1-2 eastwards only
        // at 1 mm per unit, then back by 3, 300 m south of 1, one way at 1 mm per unit (316 m
        // each way); off the graph at 0.5 mm per unit.
        let (lat, lon) = (43.6, 1.44);
        let points = [
            (lat, lon),
            (lat, lon + east(100.0)),
            (lat, lon + east(200.0)),
            (lat - north(300.0), lon + east(100.0)),
        ];
        let links = [
            Link {
                a: 0,
                b: 1,
                forward: Some(2.0),
                backward: Some(2.0),
            },
            Link {
                a: 1,
                b: 2,
                forward: Some(1.0),
                backward: None,
            },
            Link {
                a: 2,
                b: 3,
                forward: Some(1.0),
                backward: None,
            },
            Link {
                a: 3,
                b: 0,
                forward: Some(1.0),
                backward: None,
            },
        ];
        let graph = Graph::with_links(&points, &links, 0.5);
        let at = |metres: f64, north_m: f64| {
            graph
                .snap(lat + north(north_m), lon + east(metres))
                .unwrap()
        };
        let mut search = Search::default();
        let near = |a: u32, b: u32| a.abs_diff(b) <= 2_000;

        // From 50 m, 10 m off the street: 20,000 units off the graph, 25,000 to node 1, then
        // 100,000 to node 2; along 1-2 eastwards only.
        let from = at(50.0, 10.0);
        graph.walk(&mut search, &from, u32::MAX - 1);
        let to = at(150.0, 0.0);
        let d = graph.distance(&search, &from, &to, u32::MAX - 1).unwrap();
        assert!(near(d, 20_000 + 25_000 + 50_000), "{d}");
        // Back from 150 m: not against the one-way street, the way round by 3 (632,456 units).
        graph.walk(&mut search, &to, u32::MAX - 1);
        let d = graph.distance(&search, &to, &from, u32::MAX - 1).unwrap();
        assert!(near(d, 50_000 + 632_456 + 25_000 + 20_000), "{d}");
        // Along one segment, without reaching its ends: east directly, west the way round.
        let (p, q) = (at(120.0, 0.0), at(180.0, 0.0));
        graph.walk(&mut search, &p, u32::MAX - 1);
        assert!(near(
            graph.distance(&search, &p, &q, u32::MAX - 1).unwrap(),
            60_000
        ));
        graph.walk(&mut search, &q, u32::MAX - 1);
        let d = graph.distance(&search, &q, &p, u32::MAX - 1).unwrap();
        assert!(near(d, 20_000 + 632_456 + 50_000 + 20_000), "{d}");

        // The paths: where the points meet the street, then the nodes passed.
        let at_m = |metres: f64| (lat, lon + east(metres));
        graph.walk(&mut search, &from, u32::MAX - 1);
        let path = graph.path(&search, &from, &to, u32::MAX - 1).unwrap();
        assert!(
            close(path.clone(), &[at_m(50.0), points[1], at_m(150.0)]),
            "{path:?}"
        );
        graph.walk(&mut search, &to, u32::MAX - 1);
        let path = graph.path(&search, &to, &from, u32::MAX - 1).unwrap();
        let round = [at_m(150.0), points[2], points[3], points[0], at_m(50.0)];
        assert!(close(path.clone(), &round), "the way round: {path:?}");
        graph.walk(&mut search, &p, u32::MAX - 1);
        let path = graph.path(&search, &p, &q, u32::MAX - 1).unwrap();
        assert!(close(path.clone(), &[at_m(120.0), at_m(180.0)]), "{path:?}");
        assert_eq!(
            graph.path(&search, &p, &q, 10_000),
            None,
            "beyond the limit"
        );
    }

    #[test]
    fn a_path_through_several_intersections() {
        // A street of 300 m eastwards, a point every 10 m, crossed by dead ends southwards at
        // 0, 100, 150, 200 and 300 m: intersections at 100, 150 and 200 m only, so a way from 50
        // to 250 m starts and ends inside a segment and passes three.
        let (lat, lon) = (43.6, 1.44);
        let on_street = |metres: f64| (lat, lon + east(metres));
        let mut points: Vec<(f64, f64)> = (0..=30).map(|i| on_street(10.0 * i as f64)).collect();
        let crossings = [0, 10, 15, 20, 30];
        points.extend(crossings.map(|i| (lat - north(50.0), lon + east(10.0 * i as f64))));
        let mut segments: Vec<(u32, u32)> = (0..30).map(|i| (i, i + 1)).collect();
        segments.extend((0..5).map(|k| (crossings[k], 31 + k as u32)));
        let graph = Graph::new(&points, &segments);
        assert_eq!(graph.piece_count(), 35);
        let at = |metres: f64| graph.snap(lat + north(3.0), lon + east(metres)).unwrap();
        let (from, to) = (at(50.0), at(250.0));
        let along: Vec<(f64, f64)> = (5..=25).map(|i| on_street(10.0 * i as f64)).collect();
        let mut search = Search::default();
        graph.walk(&mut search, &from, u32::MAX - 1);
        let path = graph.path(&search, &from, &to, u32::MAX - 1).unwrap();
        assert!(close(path.clone(), &along), "{path:?}");
        graph.walk(&mut search, &to, u32::MAX - 1);
        let back = graph.path(&search, &to, &from, u32::MAX - 1).unwrap();
        let reversed: Vec<_> = along.iter().rev().copied().collect();
        assert!(close(back.clone(), &reversed), "{back:?}");
    }

    #[test]
    fn a_search_toward_targets_stops_early_with_the_same_ways() {
        // A street of 2 km eastwards, a dead end of 10 m southwards every 10 m; from its start,
        // targets at 95 and 305 m.
        let (lat, lon) = (43.6, 1.44);
        let mut points: Vec<(f64, f64)> = (0..=200)
            .map(|i| (lat, lon + east(10.0 * i as f64)))
            .collect();
        points.extend((0..=200).map(|i| (lat - north(10.0), lon + east(10.0 * i as f64))));
        let mut segments: Vec<(u32, u32)> = (0..200).map(|i| (i, i + 1)).collect();
        segments.extend((0..=200).map(|i| (i, 201 + i)));
        let graph = Graph::new(&points, &segments);
        let at = |metres: f64| graph.snap(lat + north(3.0), lon + east(metres)).unwrap();
        let (from, targets) = (at(0.0), [at(95.0), at(305.0)]);
        let max = reach(3600);
        let mut search = Search::default();
        graph.walk(&mut search, &from, max);
        let everywhere = search.settled();
        let full: Vec<_> = targets
            .iter()
            .map(|t| {
                (
                    graph.distance(&search, &from, t, max),
                    graph.path(&search, &from, t, max),
                )
            })
            .collect();
        graph.walk_toward(&mut search, &from, max, &targets);
        let toward: Vec<_> = targets
            .iter()
            .map(|t| {
                (
                    graph.distance(&search, &from, t, max),
                    graph.path(&search, &from, t, max),
                )
            })
            .collect();
        assert_eq!(toward, full);
        assert_eq!(everywhere, 400);
        assert!(search.settled() <= 66, "{} nodes settled", search.settled());
        // No target: nothing to search.
        graph.walk_toward(&mut search, &from, max, &[]);
        assert_eq!(search.settled(), 0);
    }

    #[test]
    fn a_search_toward_targets_waits_for_shorter_ways() {
        // 0 —— 2 —— 3 eastwards (200 m, then 100 m); 0-2 slow (0.6 mm per unit: 333,333 units),
        // the detour by 1, 100 m north of the middle, at 1 mm per unit (2 x 141,421). A target at
        // 250 m: reached first through the slow street, best by the detour.
        let (lat, lon) = (43.6, 1.44);
        let points = [
            (lat, lon),
            (lat + north(100.0), lon + east(100.0)),
            (lat, lon + east(200.0)),
            (lat, lon + east(300.0)),
        ];
        let link = |a, b, speed| Link {
            a,
            b,
            forward: Some(speed),
            backward: Some(speed),
        };
        let links = [
            link(0, 2, 0.6),
            link(0, 1, 1.0),
            link(1, 2, 1.0),
            link(2, 3, 1.0),
        ];
        let graph = Graph::with_links(&points, &links, 1.0);
        let from = graph.snap(lat, lon + east(1.0)).unwrap();
        let to = graph.snap(lat + north(3.0), lon + east(250.0)).unwrap();
        let max = u32::MAX - 1;
        let mut search = Search::default();
        graph.walk(&mut search, &from, max);
        let full = graph.distance(&search, &from, &to, max).unwrap();
        assert!(
            full.abs_diff(1_000 + 282_843 + 50_000 + 3_000) <= 3_000,
            "{full}"
        );
        graph.walk_toward(&mut search, &from, max, &[to]);
        assert_eq!(graph.distance(&search, &from, &to, max), Some(full));
    }

    #[test]
    fn a_search_toward_targets_through_one_way_streets() {
        // The loop of `one_way_segments_and_costs`: 0 -> 1 both ways, 1 -> 2 -> 3 -> 0 one way.
        let (lat, lon) = (43.6, 1.44);
        let points = [
            (lat, lon),
            (lat, lon + east(100.0)),
            (lat, lon + east(200.0)),
            (lat - north(300.0), lon + east(100.0)),
        ];
        let link = |a, b, backward| Link {
            a,
            b,
            forward: Some(1.0),
            backward,
        };
        let links = [
            link(0, 1, Some(1.0)),
            link(1, 2, None),
            link(2, 3, None),
            link(3, 0, None),
        ];
        let graph = Graph::with_links(&points, &links, 0.5);
        let places: Vec<Snap> = [
            (0.0, 30.0),
            (0.0, 120.0),
            (0.0, 180.0),
            (-150.0, 150.0),
            (-100.0, 20.0),
        ]
        .iter()
        .map(|&(n, e)| graph.snap(lat + north(n), lon + east(e)).unwrap())
        .collect();
        let max = u32::MAX - 1;
        let mut search = Search::default();
        for from in &places {
            for to in &places {
                graph.walk(&mut search, from, max);
                let full = (
                    graph.distance(&search, from, to, max),
                    graph.path(&search, from, to, max),
                );
                graph.walk_toward(&mut search, from, max, std::slice::from_ref(to));
                let toward = (
                    graph.distance(&search, from, to, max),
                    graph.path(&search, from, to, max),
                );
                assert_eq!(toward, full, "{from:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn one_way_dead_ends_left_out() {
        // 0 —— 1 both ways, then 1 → 2 one way: 2 cannot be left, it is not kept (nor its
        // segment); 2 → 0 back joins it again, a one-way segment 1 → 0 through 2.
        let points = [
            (43.6, 1.44),
            (43.6, 1.44 + east(100.0)),
            (43.6, 1.44 + east(200.0)),
        ];
        let link = |a, b, backward| Link {
            a,
            b,
            forward: Some(1.0),
            backward,
        };
        let graph = Graph::with_links(&points, &[link(0, 1, Some(1.0)), link(1, 2, None)], 1.0);
        assert_eq!((graph.node_count(), graph.segment_count()), (2, 1));
        let links = [link(0, 1, Some(1.0)), link(1, 2, None), link(2, 0, None)];
        let graph = Graph::with_links(&points, &links, 1.0);
        assert_eq!((graph.node_count(), graph.segment_count()), (2, 2));
        assert_eq!(graph.piece_count(), 3);
    }
}
