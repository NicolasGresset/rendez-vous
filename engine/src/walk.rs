//! The street graphs (walking, cycling) and the walks that do not depend on the time.
//!
//! - A graph: OSM's walkable (or cyclable) segments, only its largest connected part (a fragment
//!   cut from the rest, such as a private courtyard, would trap a stop placed on it).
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

/// How the best way from a search's origin reaches a point: through a node of its segment, or
/// along the segment both share, without reaching either end.
#[derive(Debug, Clone, Copy)]
enum Way {
    Via(u32),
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

/// Where a point sits on the graph: on segment `segment`, `along` millimetres from its first
/// node, `offset` millimetres from the point itself (the straight line to the street).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snap {
    pub segment: u32,
    pub along: u32,
    pub offset: u32,
}

/// The cost of a closed direction.
const CLOSED: u32 = u32::MAX;
/// No node: where a search starts.
const NO_NODE: u32 = u32::MAX;

/// A segment between two points and its speed each way, in millimetres per unit of cost
/// (`None`: closed that way).
#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub a: u32,
    pub b: u32,
    pub forward: Option<f64>,
    pub backward: Option<f64>,
}

/// The cost of a part `part` of a segment of length `length` costing `cost` whole.
fn share(cost: u32, part: u32, length: u32) -> u32 {
    if length == 0 {
        0
    } else {
        (cost as u64 * part as u64 / length as u64) as u32
    }
}

pub struct Graph {
    projection: Projection,
    /// Node positions on the plane, in metres.
    xy: Vec<(f64, f64)>,
    /// The segments (each once), their lengths in millimetres and their costs from their first
    /// node to the second and back (`CLOSED` for a direction not allowed).
    segments: Vec<(u32, u32)>,
    segment_length: Vec<u32>,
    segment_cost: Vec<(u32, u32)>,
    /// Millimetres per unit of cost off the graph (the straight line from a point to its segment).
    connector: f64,
    /// Adjacency in compressed form: the neighbours of node n are `neighbour[first[n]..first[n + 1]]`,
    /// at costs `cost[…]` (one entry per direction allowed).
    first: Vec<u32>,
    neighbour: Vec<u32>,
    cost: Vec<u32>,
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
    /// closed area cannot be entered, nor one into it left); `connector`: the speed off the graph, in millimetres per unit of cost.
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
        // New indices for the nodes kept.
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

        let mut kept_segments = Vec::new();
        let mut segment_length = Vec::new();
        let mut segment_cost = Vec::new();
        for link in links {
            if keep[link.a as usize] && keep[link.b as usize] {
                let (a, b) = (renumber[link.a as usize], renumber[link.b as usize]);
                let length = millimetres(xy[a as usize], xy[b as usize]);
                let cost = |speed: Option<f64>| {
                    speed.map_or(CLOSED, |v| (length as f64 / v).round() as u32)
                };
                kept_segments.push((a, b));
                segment_length.push(length);
                segment_cost.push((cost(link.forward), cost(link.backward)));
            }
        }

        let n = xy.len();
        let mut first = vec![0u32; n + 1];
        let open = |c: u32| c != CLOSED;
        for (&(a, b), &(forward, backward)) in kept_segments.iter().zip(&segment_cost) {
            first[a as usize + 1] += open(forward) as u32;
            first[b as usize + 1] += open(backward) as u32;
        }
        for i in 0..n {
            first[i + 1] += first[i];
        }
        let mut fill = first.clone();
        let mut neighbour = vec![0u32; first[n] as usize];
        let mut cost = vec![0u32; first[n] as usize];
        for (&(a, b), &(forward, backward)) in kept_segments.iter().zip(&segment_cost) {
            for (from, to, c) in [(a, b, forward), (b, a, backward)] {
                if open(c) {
                    let slot = fill[from as usize] as usize;
                    neighbour[slot] = to;
                    cost[slot] = c;
                    fill[from as usize] += 1;
                }
            }
        }

        // Each segment goes in every cell of its bounding box (segments are short).
        let mut grid = Grid::default();
        for (i, &(a, b)) in kept_segments.iter().enumerate() {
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
            segments: kept_segments,
            segment_length,
            segment_cost,
            connector,
            first,
            neighbour,
            cost,
            grid,
        }
    }

    pub fn node_count(&self) -> usize {
        self.xy.len()
    }

    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// The position of a latitude and longitude on the graph's plane, in metres.
    fn project(&self, lat: f64, lon: f64) -> (f64, f64) {
        self.projection.project(lat, lon)
    }

    /// The closest point of the closest segment, if one is within `MAX_SNAP`. The cells are
    /// searched ring by ring around the point's cell; once the best segment found is closer
    /// than the next ring can be, no farther cell can hold a closer one.
    pub fn snap(&self, lat: f64, lon: f64) -> Option<Snap> {
        let p = self.project(lat, lon);
        let centre = Grid::cell(p.0, p.1);
        let mut best: Option<(f64, u32, f64)> = None; // (distance, segment, fraction from its first node)
        for ring in 0..=(MAX_SNAP / CELL).ceil() as i32 + 1 {
            for segment in self.grid.ring(centre, ring) {
                let (a, b) = self.segments[segment as usize];
                let (distance, fraction) = to_segment(p, self.xy[a as usize], self.xy[b as usize]);
                if best.is_none_or(|(d, _, _)| distance < d) {
                    best = Some((distance, segment, fraction));
                }
            }
            if let Some((distance, _, _)) = best {
                if distance <= ring as f64 * CELL {
                    break;
                }
            }
        }
        let (distance, segment, fraction) = best?;
        if distance > MAX_SNAP {
            return None;
        }
        let length = self.segment_length[segment as usize];
        Some(Snap {
            segment,
            along: (fraction * length as f64).round() as u32,
            offset: (distance * 1000.0).round() as u32,
        })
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
        let length = self.segment_length[from.segment as usize];
        let (forward, backward) = self.segment_cost[from.segment as usize];
        let off = self.off_graph(from);
        if backward != CLOSED {
            search.seed(a, off + share(backward, from.along, length), max, NO_NODE);
        }
        if forward != CLOSED {
            search.seed(
                b,
                off + share(forward, length - from.along, length),
                max,
                NO_NODE,
            );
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
            let edges = self.first[node as usize] as usize..self.first[node as usize + 1] as usize;
            for edge in edges {
                let next = distance + self.cost[edge];
                search.seed(self.neighbour[edge], next, max, node);
            }
        }
    }

    /// After `walk(search, from, max)`: the cost from `from` to the point placed at `to`, if
    /// within `max`.
    pub fn distance(&self, search: &Search, from: &Snap, to: &Snap, max: u32) -> Option<u32> {
        self.best(search, from, to, max).map(|(cost, _)| cost)
    }

    /// After `walk(search, from, max)`: the points (latitude, longitude) of the best way from
    /// `from` to `to`, if within `max`: where `from` meets its street, the nodes passed, where
    /// `to` meets its street (the straight lines to the points themselves are the caller's).
    pub fn path(
        &self,
        search: &Search,
        from: &Snap,
        to: &Snap,
        max: u32,
    ) -> Option<Vec<(f64, f64)>> {
        let (_, way) = self.best(search, from, to, max)?;
        let mut xy = vec![self.foot(from)];
        if let Way::Via(last) = way {
            let mut nodes = vec![last];
            let mut node = last;
            while search.previous[node as usize] != NO_NODE {
                node = search.previous[node as usize];
                nodes.push(node);
            }
            xy.extend(nodes.iter().rev().map(|&n| self.xy[n as usize]));
        }
        xy.push(self.foot(to));
        xy.dedup();
        Some(
            xy.into_iter()
                .map(|p| self.projection.unproject(p))
                .collect(),
        )
    }

    /// Where a placed point meets its street, on the plane.
    fn foot(&self, snap: &Snap) -> (f64, f64) {
        let (a, b) = self.segments[snap.segment as usize];
        let ((xa, ya), (xb, yb)) = (self.xy[a as usize], self.xy[b as usize]);
        let length = self.segment_length[snap.segment as usize];
        let f = if length == 0 {
            0.0
        } else {
            snap.along as f64 / length as f64
        };
        (xa + (xb - xa) * f, ya + (yb - ya) * f)
    }

    /// The cost of the best way from the search's origin to `to`, and how it gets there.
    fn best(&self, search: &Search, from: &Snap, to: &Snap, max: u32) -> Option<(u32, Way)> {
        let (a, b) = self.segments[to.segment as usize];
        let length = self.segment_length[to.segment as usize];
        let (forward, backward) = self.segment_cost[to.segment as usize];
        let via = |node: u32, rest: u32| search.distance[node as usize].saturating_add(rest);
        let mut best = (u32::MAX, Way::Along);
        if forward != CLOSED {
            let cost = via(a, share(forward, to.along, length));
            if cost < best.0 {
                best = (cost, Way::Via(a));
            }
        }
        if backward != CLOSED {
            let cost = via(b, share(backward, length - to.along, length));
            if cost < best.0 {
                best = (cost, Way::Via(b));
            }
        }
        if from.segment == to.segment {
            // Along their common segment, without reaching either end.
            let (cost, part) = if to.along >= from.along {
                (forward, to.along - from.along)
            } else {
                (backward, from.along - to.along)
            };
            if cost != CLOSED {
                let cost = self.off_graph(from) + share(cost, part, length);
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
    /// The node each node reached was reached from (`NO_NODE` for the first ones), to draw paths.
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

    /// Records a distance to a node, reached from `previous`, if it is within `max` and shorter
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

/// `work` on every item, the items shared between as many threads as the machine has cores,
/// each thread with its own `Search`; the results in the items' order.
///
/// `std::thread::scope` lets the threads borrow `items` and `work` (they are sure to end
/// before the function returns), so nothing needs to be copied or wrapped in an `Arc`.
pub fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    work: impl Fn(&mut Search, &T) -> R + Sync,
) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let chunk = items.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|part| {
                let work = &work;
                scope.spawn(move || {
                    let mut search = Search::default();
                    part.iter()
                        .map(|item| work(&mut search, item))
                        .collect::<Vec<R>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("a walking thread panicked"))
            .collect()
    })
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
        let graph = square();
        assert_eq!(graph.node_count(), 4);
        assert_eq!(graph.segment_count(), 4);
    }

    #[test]
    fn snapping_to_the_closest_street() {
        let graph = square();
        let (lat, lon) = (43.6, 1.44);
        // 30 m along the top side, 20 m above it.
        let snap = graph.snap(lat + north(20.0), lon + east(30.0)).unwrap();
        let (a, b) = graph.segments[snap.segment as usize];
        assert_eq!((a.min(b), a.max(b)), (0, 1));
        let along_from_0 = if a == 0 {
            snap.along
        } else {
            graph.segment_length[snap.segment as usize] - snap.along
        };
        assert!(along_from_0.abs_diff(30_000) < 600, "{along_from_0}");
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
        let (a, b) = graph.segments[snap.segment as usize];
        assert_eq!((a.min(b), a.max(b)), (2, 3));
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
        let close = |path: Vec<(f64, f64)>, want: &[(f64, f64)]| {
            path.len() == want.len()
                && path
                    .iter()
                    .zip(want)
                    .all(|(a, b)| (a.0 - b.0).abs() < 1e-7 && (a.1 - b.1).abs() < 1e-7)
        };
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
    fn a_search_toward_targets_stops_early_with_the_same_ways() {
        // A street of 2 km eastwards, a point every 10 m; from its start, targets at 95 and 305 m.
        let (lat, lon) = (43.6, 1.44);
        let points: Vec<(f64, f64)> = (0..=200)
            .map(|i| (lat, lon + east(10.0 * i as f64)))
            .collect();
        let segments: Vec<(u32, u32)> = (0..200).map(|i| (i, i + 1)).collect();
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
        assert_eq!(everywhere, 201);
        assert!(search.settled() <= 33, "{} nodes settled", search.settled());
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
        // segment); 2 → 0 back joins it again.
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
        assert_eq!((graph.node_count(), graph.segment_count()), (3, 3));
    }
}
