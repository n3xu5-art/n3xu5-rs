//! Maps (`docs/design/MAP-GAMES.md` §1): named nodes, edges between them, and nodes grouped into
//! regions. A grid is the special case [`Graph::grid`], so grid games keep using
//! [`Shape::offset`]; a real place is a [`Graph`] read from a plain text map with
//! [`Graph::parse`].
//!
//! A map is hostile input: [`Graph::parse`] refuses anything over the caps below and never
//! panics.
//!
//! ```text
//! # a comment
//! node hall
//! node kitchen
//! edge hall kitchen
//! region ground hall kitchen
//! ```
//!
//! Nodes are declared before an edge or a region names them. A node may sit in several regions;
//! [`Graph::region_of`] gives the first region (in file order) that holds it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::Shape;

/// The most nodes a parsed map may have.
pub const MAX_NODES: usize = 512;
/// The most edges a parsed map may have.
pub const MAX_EDGES: usize = 4_096;
/// The most regions a parsed map may have.
pub const MAX_REGIONS: usize = 64;
/// The longest name a node or region may have (the shortest is 1).
pub const MAX_NAME: usize = 32;
/// The longest map text [`Graph::parse`] reads, in bytes.
pub const MAX_TEXT: usize = 2 * 1024 * 1024;

/// A place on a map: an index into the graph's nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Node(pub u32);

/// A map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    /// Node names in order; empty for a grid, whose nodes are named by cell number.
    names: Vec<String>,
    /// How many nodes there are.
    count: usize,
    /// Each node's neighbours, sorted, no repeats; empty for a grid.
    adjacent: Vec<Vec<Node>>,
    /// Region names with their nodes, in file order.
    regions: Vec<(String, Vec<Node>)>,
    shape: Option<Shape>,
}

/// Why a map was refused. Line numbers count from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphError {
    TooLong,
    TooManyNodes,
    TooManyEdges,
    TooManyRegions,
    /// The line's first word isn't `node`, `edge` or `region`.
    UnknownDirective(usize),
    /// The line has the wrong number of words for its directive.
    WrongArguments(usize),
    /// A name that isn't 1-32 of `A-Za-z0-9_-`.
    BadName(usize),
    /// An edge or region names a node that hasn't been declared.
    UnknownNode(usize),
    /// A node, edge or region declared twice, or a node repeated in a region.
    Duplicate(usize),
    /// An edge from a node to itself.
    SelfEdge(usize),
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GraphError::TooLong => write!(f, "the map is over {MAX_TEXT} bytes"),
            GraphError::TooManyNodes => write!(f, "the map has more than {MAX_NODES} nodes"),
            GraphError::TooManyEdges => write!(f, "the map has more than {MAX_EDGES} edges"),
            GraphError::TooManyRegions => write!(f, "the map has more than {MAX_REGIONS} regions"),
            GraphError::UnknownDirective(n) => write!(f, "line {n}: not node, edge or region"),
            GraphError::WrongArguments(n) => write!(f, "line {n}: wrong number of words"),
            GraphError::BadName(n) => write!(f, "line {n}: names are 1-{MAX_NAME} of A-Za-z0-9_-"),
            GraphError::UnknownNode(n) => write!(f, "line {n}: that node isn't declared"),
            GraphError::Duplicate(n) => write!(f, "line {n}: already declared"),
            GraphError::SelfEdge(n) => write!(f, "line {n}: an edge needs two different nodes"),
        }
    }
}

impl std::error::Error for GraphError {}

fn good_name(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl Graph {
    /// The map of a grid: one node per cell, in cell order, named by cell number. It has no edges:
    /// grid games find neighbours with [`Shape::offset`].
    pub fn grid(shape: Shape) -> Graph {
        Graph {
            names: Vec::new(),
            count: shape.cells(),
            adjacent: Vec::new(),
            regions: Vec::new(),
            shape: Some(shape),
        }
    }

    /// Read a plain text map. See the module docs for the format and the caps.
    pub fn parse(text: &str) -> Result<Graph, GraphError> {
        if text.len() > MAX_TEXT {
            return Err(GraphError::TooLong);
        }
        let mut names: Vec<String> = Vec::new();
        let mut index: BTreeMap<String, u32> = BTreeMap::new();
        let mut edges: BTreeSet<(u32, u32)> = BTreeSet::new();
        let mut regions: Vec<(String, Vec<Node>)> = Vec::new();
        let mut region_names: BTreeSet<String> = BTreeSet::new();

        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let content = raw.split('#').next().unwrap_or("");
            let mut words = content.split_whitespace();
            let Some(directive) = words.next() else {
                continue;
            };
            let args: Vec<&str> = words.collect();
            match directive {
                "node" => {
                    let [name] = args[..] else {
                        return Err(GraphError::WrongArguments(line));
                    };
                    if !good_name(name) {
                        return Err(GraphError::BadName(line));
                    }
                    if names.len() >= MAX_NODES {
                        return Err(GraphError::TooManyNodes);
                    }
                    let id = u32::try_from(names.len()).map_err(|_| GraphError::TooManyNodes)?;
                    if index.insert(name.to_string(), id).is_some() {
                        return Err(GraphError::Duplicate(line));
                    }
                    names.push(name.to_string());
                }
                "edge" => {
                    let [a, b] = args[..] else {
                        return Err(GraphError::WrongArguments(line));
                    };
                    if !good_name(a) || !good_name(b) {
                        return Err(GraphError::BadName(line));
                    }
                    let (Some(&a), Some(&b)) = (index.get(a), index.get(b)) else {
                        return Err(GraphError::UnknownNode(line));
                    };
                    if a == b {
                        return Err(GraphError::SelfEdge(line));
                    }
                    if edges.len() >= MAX_EDGES {
                        return Err(GraphError::TooManyEdges);
                    }
                    if !edges.insert((a.min(b), a.max(b))) {
                        return Err(GraphError::Duplicate(line));
                    }
                }
                "region" => {
                    let Some((&name, members)) = args.split_first() else {
                        return Err(GraphError::WrongArguments(line));
                    };
                    if members.is_empty() {
                        return Err(GraphError::WrongArguments(line));
                    }
                    if !good_name(name) {
                        return Err(GraphError::BadName(line));
                    }
                    if regions.len() >= MAX_REGIONS {
                        return Err(GraphError::TooManyRegions);
                    }
                    if !region_names.insert(name.to_string()) {
                        return Err(GraphError::Duplicate(line));
                    }
                    let mut nodes: Vec<Node> = Vec::new();
                    for member in members {
                        if !good_name(member) {
                            return Err(GraphError::BadName(line));
                        }
                        let Some(&id) = index.get(*member) else {
                            return Err(GraphError::UnknownNode(line));
                        };
                        if nodes.contains(&Node(id)) {
                            return Err(GraphError::Duplicate(line));
                        }
                        nodes.push(Node(id));
                    }
                    regions.push((name.to_string(), nodes));
                }
                _ => return Err(GraphError::UnknownDirective(line)),
            }
        }

        let mut adjacent: Vec<Vec<Node>> = vec![Vec::new(); names.len()];
        for &(a, b) in &edges {
            if let Some(list) = adjacent.get_mut(a as usize) {
                list.push(Node(b));
            }
            if let Some(list) = adjacent.get_mut(b as usize) {
                list.push(Node(a));
            }
        }
        for list in &mut adjacent {
            list.sort();
        }
        Ok(Graph {
            count: names.len(),
            names,
            adjacent,
            regions,
            shape: None,
        })
    }

    /// Every node, in order.
    pub fn nodes(&self) -> impl Iterator<Item = Node> {
        (0..self.count).filter_map(|i| u32::try_from(i).ok().map(Node))
    }

    /// How many nodes there are.
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The nodes that share an edge with `node`, sorted; none for a node that isn't on the map.
    pub fn neighbours(&self, node: Node) -> &[Node] {
        self.adjacent
            .get(node.0 as usize)
            .map_or(&[], Vec::as_slice)
    }

    /// The node's name: its declared name, or its cell number on a grid.
    pub fn name(&self, node: Node) -> Option<String> {
        let i = node.0 as usize;
        if i >= self.count {
            return None;
        }
        match self.names.get(i) {
            Some(name) => Some(name.clone()),
            None if self.shape.is_some() => Some(i.to_string()),
            None => None,
        }
    }

    /// The node declared with this name (a parsed map only).
    pub fn node(&self, name: &str) -> Option<Node> {
        let i = self.names.iter().position(|n| n == name)?;
        u32::try_from(i).ok().map(Node)
    }

    /// The first region, in file order, that holds `node`.
    pub fn region_of(&self, node: Node) -> Option<&str> {
        self.regions
            .iter()
            .find(|(_, nodes)| nodes.contains(&node))
            .map(|(name, _)| name.as_str())
    }

    /// The nodes of the region called `name`.
    pub fn region(&self, name: &str) -> Option<&[Node]> {
        self.regions
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, nodes)| nodes.as_slice())
    }

    /// The grid this map came from, if it is one.
    pub fn shape(&self) -> Option<&Shape> {
        self.shape.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "\
# a small house
node hall
node kitchen   # eats here
node garden-1
edge hall kitchen
edge kitchen garden-1
edge garden-1 hall
region ground hall kitchen
region outside garden-1
";

    #[test]
    fn a_good_map_reads() {
        let g = Graph::parse(GOOD).unwrap();
        assert_eq!(g.len(), 3);
        let hall = g.node("hall").unwrap();
        let kitchen = g.node("kitchen").unwrap();
        let garden = g.node("garden-1").unwrap();
        assert_eq!(g.neighbours(hall), &[kitchen, garden]);
        assert_eq!(g.neighbours(kitchen), &[hall, garden]);
        assert_eq!(g.name(garden).as_deref(), Some("garden-1"));
        assert_eq!(g.region_of(kitchen), Some("ground"));
        assert_eq!(g.region_of(garden), Some("outside"));
        assert_eq!(g.region("ground"), Some(&[hall, kitchen][..]));
        assert_eq!(g.nodes().count(), 3);
        assert!(g.shape().is_none());
        assert_eq!(g.neighbours(Node(99)), &[] as &[Node]);
        assert_eq!(g.name(Node(99)), None);
    }

    #[test]
    fn an_empty_map_is_fine() {
        let g = Graph::parse("\n# nothing\n").unwrap();
        assert!(g.is_empty());
    }

    #[test]
    fn a_grid_has_a_node_per_cell() {
        let shape = Shape::new(&[3, 2]);
        let g = Graph::grid(shape.clone());
        assert_eq!(g.len(), 6);
        assert_eq!(g.nodes().count(), 6);
        assert_eq!(g.name(Node(4)).as_deref(), Some("4"));
        assert_eq!(g.name(Node(6)), None);
        assert!(g.neighbours(Node(0)).is_empty());
        assert_eq!(g.shape(), Some(&shape));
    }

    #[test]
    fn the_caps_hold() {
        let nodes = |n: usize| (0..n).map(|i| format!("node n{i}\n")).collect::<String>();
        assert!(Graph::parse(&nodes(MAX_NODES)).is_ok());
        assert_eq!(
            Graph::parse(&nodes(MAX_NODES + 1)),
            Err(GraphError::TooManyNodes)
        );

        // 4,096 distinct edges among 512 nodes: i -> i+1 .. i+9.
        let mut edges = nodes(MAX_NODES);
        let mut count = 0;
        'outer: for i in 0..MAX_NODES {
            for d in 1..=9 {
                if i + d < MAX_NODES {
                    edges.push_str(&format!("edge n{i} n{}\n", i + d));
                    count += 1;
                    if count == MAX_EDGES {
                        break 'outer;
                    }
                }
            }
        }
        assert_eq!(count, MAX_EDGES);
        assert!(Graph::parse(&edges).is_ok());
        edges.push_str("edge n0 n400\n");
        assert_eq!(Graph::parse(&edges), Err(GraphError::TooManyEdges));

        let regions = |n: usize| {
            let mut s = String::from("node a\n");
            for i in 0..n {
                s.push_str(&format!("region r{i} a\n"));
            }
            s
        };
        assert!(Graph::parse(&regions(MAX_REGIONS)).is_ok());
        assert_eq!(
            Graph::parse(&regions(MAX_REGIONS + 1)),
            Err(GraphError::TooManyRegions)
        );

        assert_eq!(
            Graph::parse(&"#".repeat(MAX_TEXT + 1)),
            Err(GraphError::TooLong)
        );
    }

    #[test]
    fn names_are_checked() {
        assert!(Graph::parse(&format!("node {}\n", "a".repeat(32))).is_ok());
        for bad in [
            format!("node {}", "a".repeat(33)),
            "node a.b".to_string(),
            "node \u{e9}t\u{e9}".to_string(),
            "node a;b".to_string(),
        ] {
            assert_eq!(Graph::parse(&bad), Err(GraphError::BadName(1)), "{bad}");
        }
        assert_eq!(
            Graph::parse("node a\nregion bad/name a"),
            Err(GraphError::BadName(2))
        );
        assert_eq!(Graph::parse("node"), Err(GraphError::WrongArguments(1)));
    }

    #[test]
    fn broken_lines_are_refused_not_panicked_on() {
        let cases: [(&str, GraphError); 9] = [
            ("node a\nedge a b", GraphError::UnknownNode(2)),
            ("edge a b", GraphError::UnknownNode(1)),
            ("node a\nregion r a b", GraphError::UnknownNode(2)),
            ("node a\nnode a", GraphError::Duplicate(2)),
            (
                "node a\nnode b\nedge a b\nedge b a",
                GraphError::Duplicate(4),
            ),
            ("node a\nedge a a", GraphError::SelfEdge(2)),
            ("node a\nregion r a a", GraphError::Duplicate(2)),
            ("node a\nregion r", GraphError::WrongArguments(2)),
            ("wall a b", GraphError::UnknownDirective(1)),
        ];
        for (text, error) in cases {
            assert_eq!(Graph::parse(text), Err(error), "{text}");
        }
        for junk in [
            "\0\0\0",
            "node \u{202e}a",
            "\u{feff}node a",
            "edge",
            "# only",
        ] {
            let _ = Graph::parse(junk);
        }
    }
}
