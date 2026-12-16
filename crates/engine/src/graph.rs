//! Audio Graph Grundgeruest: Knoten, Kanten, Reihenfolge und ein fertiger Ablaufplan.
//!
//! Zwei Seiten, wie ueberall in der Engine.
//!
//! * **Nicht Echtzeit.** [`Graph`] haelt nur die Topologie: Knoten mit ihren Eingaengen
//!   ([`Ports`]), Kanten ([`Edge`]) und den Ausgangsknoten. Hinzufuegen und Entfernen pruefen
//!   sofort, eine Kante, die einen Kreis schliessen wuerde, wird mit [`GraphError::Cycle`]
//!   abgelehnt und der Graph bleibt unveraendert. [`Graph::compile`] berechnet die Reihenfolge
//!   und weist Puffer zu, das Ergebnis ist ein unveraenderlicher [`Schedule`].
//! * **Echtzeit.** [`GraphProcessor`] besitzt den [`Schedule`], je Knoten eine Instanz von
//!   [`Node`] und alle Puffer, angelegt in [`GraphProcessor::new`]. [`GraphProcessor::process`]
//!   allokiert nicht, sperrt nicht, gibt nichts aus und paniert nicht.
//!
//! Ports: Jeder Knoten hat genau einen Stereo Ausgang. Eingaenge gibt es zwei Arten, den
//! Haupteingang und den Sidechain Eingang, beide stereo und beide optional (eine Quelle hat
//! keinen). Mehrere Kanten in denselben Eingang werden summiert. Der Haupteingang kommt als
//! Puffer an, den der Knoten an Ort und Stelle zu seinem Ausgang macht (wie `Effect::process`),
//! der Sidechain Eingang nur lesend und nur dann, wenn eine Kante in ihn fuehrt.
//!
//! Reihenfolge: Kahn mit einer Vorrangschlange. Sind mehrere Knoten bereit, kommt der mit der
//! kleinsten [`NodeId`] zuerst. Ids werden fortlaufend vergeben und nie wiederverwendet, die
//! Reihenfolge haengt also nur von der Topologie und der Anlegereihenfolge ab, nicht von der
//! Reihenfolge, in der Kanten hinzukamen.
//!
//! Puffer: Ein Knoten bekommt beim Ablauf seinen Ausgangspuffer zugewiesen, bevor die Puffer
//! seiner Eingaenge frei werden. Ein Puffer wird frei nach dem letzten Knoten, der ihn liest.
//! Freie Puffer werden wiederverwendet, kleinster Index zuerst. Eine Kette aus beliebig vielen
//! Effekten braucht so zwei Puffer. Alle Knoten laufen, auch solche, die den Ausgang nicht
//! erreichen, ihr Puffer wird gleich danach wieder frei.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::ops::Range;

/// Kanaele je Port. Alle Ports sind stereo.
pub const CHANNELS: usize = 2;

/// Kennung eines Knotens, fortlaufend vergeben und nie wiederverwendet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(u32);

impl NodeId {
    /// Die Zahl hinter der Kennung, etwa fuer Meldungen.
    pub fn index(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Knoten {}", self.0)
    }
}

/// Art eines Eingangs. Jeder Knoten hat genau einen Stereo Ausgang.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InputPort {
    /// Das Nutzsignal, summiert aus allen Kanten, wird an Ort und Stelle zum Ausgang.
    Main,
    /// Ein Schluesselsignal, summiert aus allen Kanten, nur lesend.
    Sidechain,
}

/// Welche Eingaenge ein Knoten hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ports {
    pub main: bool,
    pub sidechain: bool,
}

impl Ports {
    /// Quelle ohne Eingang, etwa ein Sampler.
    pub const SOURCE: Ports = Ports {
        main: false,
        sidechain: false,
    };
    /// Effekt oder Summe mit Haupteingang.
    pub const EFFECT: Ports = Ports {
        main: true,
        sidechain: false,
    };
    /// Effekt mit Haupt und Sidechain Eingang, etwa ein Kompressor.
    pub const KEYED: Ports = Ports {
        main: true,
        sidechain: true,
    };

    /// Hat der Knoten diesen Eingang.
    pub fn has(self, port: InputPort) -> bool {
        match port {
            InputPort::Main => self.main,
            InputPort::Sidechain => self.sidechain,
        }
    }
}

/// Kante vom Ausgang von `from` in den Eingang `port` von `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Edge {
    pub from: NodeId,
    pub to: NodeId,
    pub port: InputPort,
}

impl Edge {
    /// Kante in den Haupteingang.
    pub fn main(from: NodeId, to: NodeId) -> Self {
        Edge {
            from,
            to,
            port: InputPort::Main,
        }
    }

    /// Kante in den Sidechain Eingang.
    pub fn sidechain(from: NodeId, to: NodeId) -> Self {
        Edge {
            from,
            to,
            port: InputPort::Sidechain,
        }
    }
}

/// Fehler beim Bearbeiten oder Uebersetzen eines Graphen. Der Graph bleibt dabei unveraendert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphError {
    /// Den Knoten gibt es nicht (mehr).
    UnknownNode(NodeId),
    /// Der Zielknoten hat diesen Eingang nicht.
    NoSuchPort { node: NodeId, port: InputPort },
    /// Die Kante gibt es schon.
    DuplicateEdge(Edge),
    /// Die Kante gibt es nicht.
    UnknownEdge(Edge),
    /// Die Kante von `from` nach `to` wuerde einen Kreis schliessen (auch `from == to`).
    Cycle { from: NodeId, to: NodeId },
    /// Es ist kein Ausgangsknoten gesetzt.
    NoOutput,
    /// Die Blockgroesse fuer `compile` ist 0.
    InvalidBlockSize,
    /// Alle Kennungen sind vergeben.
    TooManyNodes,
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GraphError::UnknownNode(n) => write!(f, "{n} gibt es nicht"),
            GraphError::NoSuchPort { node, port } => {
                write!(f, "{node} hat keinen Eingang {port:?}")
            }
            GraphError::DuplicateEdge(e) => {
                write!(f, "Kante von {} nach {} gibt es schon", e.from, e.to)
            }
            GraphError::UnknownEdge(e) => {
                write!(f, "Kante von {} nach {} gibt es nicht", e.from, e.to)
            }
            GraphError::Cycle { from, to } => {
                write!(
                    f,
                    "Kante von {from} nach {to} wuerde einen Kreis schliessen"
                )
            }
            GraphError::NoOutput => f.write_str("Graph hat keinen Ausgangsknoten"),
            GraphError::InvalidBlockSize => f.write_str("Blockgroesse muss mindestens 1 sein"),
            GraphError::TooManyNodes => f.write_str("Alle Knoten Kennungen sind vergeben"),
        }
    }
}

impl std::error::Error for GraphError {}

/// Topologie des Graphen, nur ausserhalb des Audio Threads.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    nodes: BTreeMap<NodeId, Ports>,
    /// Sortiert nach `from`, damit die Nachfolger eines Knotens ein Bereich sind.
    edges: BTreeSet<Edge>,
    next_id: u32,
    output: Option<NodeId>,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Legt einen Knoten mit diesen Eingaengen an.
    pub fn add_node(&mut self, ports: Ports) -> Result<NodeId, GraphError> {
        let id = NodeId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(GraphError::TooManyNodes)?;
        self.nodes.insert(id, ports);
        Ok(id)
    }

    /// Entfernt einen Knoten samt allen Kanten, die ihn beruehren. War er der Ausgang, ist danach
    /// keiner gesetzt.
    pub fn remove_node(&mut self, id: NodeId) -> Result<(), GraphError> {
        if self.nodes.remove(&id).is_none() {
            return Err(GraphError::UnknownNode(id));
        }
        self.edges.retain(|e| e.from != id && e.to != id);
        if self.output == Some(id) {
            self.output = None;
        }
        Ok(())
    }

    /// Fuegt eine Kante hinzu. Abgelehnt werden unbekannte Knoten, ein fehlender Eingang, eine
    /// doppelte Kante und jede Kante, die einen Kreis schliessen wuerde.
    pub fn add_edge(&mut self, edge: Edge) -> Result<(), GraphError> {
        let ports = self
            .ports(edge.to)
            .ok_or(GraphError::UnknownNode(edge.to))?;
        if !self.nodes.contains_key(&edge.from) {
            return Err(GraphError::UnknownNode(edge.from));
        }
        if !ports.has(edge.port) {
            return Err(GraphError::NoSuchPort {
                node: edge.to,
                port: edge.port,
            });
        }
        if self.edges.contains(&edge) {
            return Err(GraphError::DuplicateEdge(edge));
        }
        if self.reaches(edge.to, edge.from) {
            return Err(GraphError::Cycle {
                from: edge.from,
                to: edge.to,
            });
        }
        self.edges.insert(edge);
        Ok(())
    }

    /// Entfernt eine Kante.
    pub fn remove_edge(&mut self, edge: Edge) -> Result<(), GraphError> {
        if self.edges.remove(&edge) {
            Ok(())
        } else {
            Err(GraphError::UnknownEdge(edge))
        }
    }

    /// Setzt den Knoten, dessen Ausgang `GraphProcessor::process` liefert.
    pub fn set_output(&mut self, id: NodeId) -> Result<(), GraphError> {
        if !self.nodes.contains_key(&id) {
            return Err(GraphError::UnknownNode(id));
        }
        self.output = Some(id);
        Ok(())
    }

    pub fn output(&self) -> Option<NodeId> {
        self.output
    }

    pub fn ports(&self, id: NodeId) -> Option<Ports> {
        self.nodes.get(&id).copied()
    }

    pub fn contains_node(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    pub fn contains_edge(&self, edge: Edge) -> bool {
        self.edges.contains(&edge)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// Alle Kanten, sortiert nach Quelle, Ziel und Eingang.
    pub fn edges(&self) -> impl Iterator<Item = Edge> + '_ {
        self.edges.iter().copied()
    }

    /// Kanten, die aus `id` herausgehen.
    fn outgoing(&self, id: NodeId) -> impl Iterator<Item = Edge> + '_ {
        let start = Edge::main(id, NodeId(0));
        self.edges
            .range(start..)
            .take_while(move |e| e.from == id)
            .copied()
    }

    /// Kanten, die in den Eingang `port` von `id` fuehren, nach Quelle sortiert.
    fn incoming(&self, id: NodeId, port: InputPort) -> impl Iterator<Item = Edge> + '_ {
        self.edges
            .iter()
            .filter(move |e| e.to == id && e.port == port)
            .copied()
    }

    /// Fuehrt ein Weg von `from` nach `to` (oder ist es derselbe Knoten).
    fn reaches(&self, from: NodeId, to: NodeId) -> bool {
        let mut stack = vec![from];
        let mut seen = BTreeSet::new();
        while let Some(n) = stack.pop() {
            if n == to {
                return true;
            }
            if seen.insert(n) {
                stack.extend(self.outgoing(n).map(|e| e.to));
            }
        }
        false
    }

    /// Reihenfolge, in der alle Knoten laufen: jede Quelle vor ihren Zielen, bei Gleichstand die
    /// kleinere Kennung zuerst.
    pub fn topological_order(&self) -> Result<Vec<NodeId>, GraphError> {
        let mut indegree: BTreeMap<NodeId, usize> = self.nodes.keys().map(|&n| (n, 0)).collect();
        for e in &self.edges {
            if let Some(d) = indegree.get_mut(&e.to) {
                *d += 1;
            }
        }
        let mut ready: BinaryHeap<Reverse<NodeId>> = indegree
            .iter()
            .filter(|&(_, &d)| d == 0)
            .map(|(&n, _)| Reverse(n))
            .collect();
        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(Reverse(n)) = ready.pop() {
            order.push(n);
            for e in self.outgoing(n) {
                if let Some(d) = indegree.get_mut(&e.to) {
                    *d -= 1;
                    if *d == 0 {
                        ready.push(Reverse(e.to));
                    }
                }
            }
        }
        if order.len() == self.nodes.len() {
            return Ok(order);
        }
        // Kann nicht vorkommen, `add_edge` laesst keinen Kreis zu. Gemeldet wird eine Kante im Kreis.
        let placed: BTreeSet<NodeId> = order.iter().copied().collect();
        let e = self
            .edges
            .iter()
            .find(|e| !placed.contains(&e.from) && !placed.contains(&e.to))
            .copied()
            .unwrap_or(Edge::main(NodeId(0), NodeId(0)));
        Err(GraphError::Cycle {
            from: e.from,
            to: e.to,
        })
    }

    /// Uebersetzt den Graphen in einen Ablaufplan fuer Bloecke bis `max_block` Frames.
    pub fn compile(&self, max_block: usize) -> Result<Schedule, GraphError> {
        if max_block == 0 {
            return Err(GraphError::InvalidBlockSize);
        }
        let output = self.output.ok_or(GraphError::NoOutput)?;
        let order = self.topological_order()?;
        // Position im Ablauf je Knoten. Kanten beruehren nur vorhandene Knoten (Invariante von
        // `add_edge` und `remove_node`), die Abfragen unten finden also immer etwas.
        let pos: BTreeMap<NodeId, usize> = order.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let at = |n: NodeId| pos.get(&n).copied().unwrap_or(0);

        // Letzter Schritt, der den Ausgang eines Knotens liest. Der Ausgangsknoten bleibt belegt.
        let mut last_use: Vec<Option<usize>> = vec![None; order.len()];
        for e in &self.edges {
            let (s, t) = (at(e.from), at(e.to));
            if let Some(l) = last_use.get_mut(s) {
                *l = Some(l.map_or(t, |old| old.max(t)));
            }
        }
        let out_pos = at(output);
        if let Some(l) = last_use.get_mut(out_pos) {
            *l = Some(usize::MAX);
        }

        let mut free = BTreeSet::new();
        let mut buffer_count = 0;
        let mut buffer_of = vec![0; order.len()];
        let mut steps = Vec::with_capacity(order.len());
        let mut inputs = Vec::new();
        for (i, &n) in order.iter().enumerate() {
            let out = free.pop_first().unwrap_or_else(|| {
                buffer_count += 1;
                buffer_count - 1
            });
            buffer_of[i] = out;
            let main_start = inputs.len();
            inputs.extend(
                self.incoming(n, InputPort::Main)
                    .map(|e| buffer_of[at(e.from)]),
            );
            let side_start = inputs.len();
            inputs.extend(
                self.incoming(n, InputPort::Sidechain)
                    .map(|e| buffer_of[at(e.from)]),
            );
            steps.push(Step {
                output: out,
                main: main_start..side_start,
                sidechain: side_start..inputs.len(),
            });
            // Erst nach der Zuweisung des Ausgangs freigeben: der Ausgang ist nie ein Eingang.
            for e in self.edges.iter().filter(|e| e.to == n) {
                let s = at(e.from);
                if last_use[s] == Some(i) {
                    free.insert(buffer_of[s]);
                }
            }
            if last_use[i].is_none() {
                free.insert(out);
            }
        }
        Ok(Schedule {
            order: order.into_boxed_slice(),
            steps: steps.into_boxed_slice(),
            inputs: inputs.into_boxed_slice(),
            buffer_count,
            output: buffer_of.get(out_pos).copied().unwrap_or(0),
            max_block,
        })
    }
}

/// Ein Schritt im Ablauf: welcher Puffer der Ausgang ist und aus welchen Puffern die Eingaenge
/// summiert werden (Bereiche in `Schedule::inputs`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    output: usize,
    main: Range<usize>,
    sidechain: Range<usize>,
}

/// Fertiger, unveraenderlicher Ablaufplan. Schritt `i` bearbeitet den Knoten `order()[i]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    order: Box<[NodeId]>,
    steps: Box<[Step]>,
    inputs: Box<[usize]>,
    buffer_count: usize,
    output: usize,
    max_block: usize,
}

impl Schedule {
    /// Knoten in der Reihenfolge der Bearbeitung.
    pub fn order(&self) -> &[NodeId] {
        &self.order
    }

    /// Anzahl Stereo Puffer, die der Ablauf braucht.
    pub fn buffer_count(&self) -> usize {
        self.buffer_count
    }

    /// Groesster Block, den ein Knoten auf einmal sieht.
    pub fn max_block(&self) -> usize {
        self.max_block
    }

    /// Stereo Puffer, in den `id` schreibt.
    pub fn output_buffer_of(&self, id: NodeId) -> Option<usize> {
        let i = self.order.iter().position(|&n| n == id)?;
        self.steps.get(i).map(|s| s.output)
    }

    /// Stereo Puffer, aus denen die Kanten in den Eingang `port` von `id` gelesen werden.
    pub fn input_buffers_of(&self, id: NodeId, port: InputPort) -> Option<&[usize]> {
        let i = self.order.iter().position(|&n| n == id)?;
        let step = self.steps.get(i)?;
        let range = match port {
            InputPort::Main => step.main.clone(),
            InputPort::Sidechain => step.sidechain.clone(),
        };
        self.inputs.get(range)
    }
}

/// Schluesselsignal fuer einen Knoten, Summe aller Kanten in seinen Sidechain Eingang.
#[derive(Debug, Clone, Copy)]
pub struct Sidechain<'a> {
    pub left: &'a [f32],
    pub right: &'a [f32],
}

/// Bearbeitung eines Knotens im Audio Thread.
///
/// Fuer `process` gelten die Regeln des Audio Threads: keine Allokation, keine Sperre, kein
/// Dateizugriff, keine Ausgabe, keine Panik.
pub trait Node: Send {
    /// `left` und `right` enthalten beim Aufruf die Summe aller Kanten in den Haupteingang (Stille
    /// ohne Kante) und nach dem Aufruf den Ausgang des Knotens. `sidechain` ist die Summe der
    /// Kanten in den Sidechain Eingang, `None` ohne Kante. Alle Slices sind gleich lang, hoechstens
    /// `Schedule::max_block`.
    fn process(&mut self, left: &mut [f32], right: &mut [f32], sidechain: Option<Sidechain<'_>>);
}

/// Fuehrt einen [`Schedule`] im Audio Thread aus.
pub struct GraphProcessor {
    schedule: Schedule,
    /// Instanz je Schritt, gleiche Reihenfolge wie `schedule.order`.
    nodes: Vec<Box<dyn Node>>,
    /// Kanal `2 * b` ist links, `2 * b + 1` rechts von Puffer `b`, je `max_block` lang.
    buffers: Vec<Vec<f32>>,
    side_l: Vec<f32>,
    side_r: Vec<f32>,
}

impl GraphProcessor {
    /// Legt alle Puffer an und holt je Knoten eine Instanz von `make`, ausserhalb des Audio
    /// Threads.
    pub fn new(schedule: Schedule, mut make: impl FnMut(NodeId) -> Box<dyn Node>) -> Self {
        let n = schedule.max_block;
        let nodes = schedule.order.iter().map(|&id| make(id)).collect();
        let buffers = vec![vec![0.0; n]; CHANNELS * schedule.buffer_count];
        GraphProcessor {
            schedule,
            nodes,
            buffers,
            side_l: vec![0.0; n],
            side_r: vec![0.0; n],
        }
    }

    pub fn schedule(&self) -> &Schedule {
        &self.schedule
    }

    /// Fuellt `left` und `right` mit dem Ausgang des Graphen. Laengere Puffer als `max_block`
    /// laufen in Stuecken. Sind die Slices verschieden lang, wird der Ueberhang still.
    /// Allokiert nicht, sperrt nicht, paniert nicht.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let block = self.schedule.max_block.max(1);
        let mut start = 0;
        while start < frames {
            let n = (frames - start).min(block);
            self.process_block(n);
            let end = start + n;
            let (Some(l), Some(r)) = (left.get_mut(start..end), right.get_mut(start..end)) else {
                break; // kann nicht vorkommen, end ist hoechstens frames
            };
            let out = self.schedule.output * CHANNELS;
            copy(l, self.buffers.get(out));
            copy(r, self.buffers.get(out + 1));
            start = end;
        }
        for x in left.iter_mut().skip(frames) {
            *x = 0.0;
        }
        for x in right.iter_mut().skip(frames) {
            *x = 0.0;
        }
    }

    /// Ein Durchlauf ueber alle Schritte fuer `n` Frames, `n` hoechstens `max_block`.
    fn process_block(&mut self, n: usize) {
        let GraphProcessor {
            schedule,
            nodes,
            buffers,
            side_l,
            side_r,
        } = self;
        for (step, node) in schedule.steps.iter().zip(nodes.iter_mut()) {
            let (ol, or) = (step.output * CHANNELS, step.output * CHANNELS + 1);
            for ch in [ol, or] {
                if let Some(b) = buffers.get_mut(ch) {
                    b.iter_mut().take(n).for_each(|x| *x = 0.0);
                }
            }
            for &src in schedule.inputs.get(step.main.clone()).unwrap_or(&[]) {
                let (sl, sr) = (src * CHANNELS, src * CHANNELS + 1);
                // Der Ausgang ist nie einer der Eingaenge (siehe `compile`), der Zugriff klappt.
                if let Ok([dl, dr, sl, sr]) = buffers.get_disjoint_mut([ol, or, sl, sr]) {
                    add(dl, sl, n);
                    add(dr, sr, n);
                }
            }
            let side = schedule.inputs.get(step.sidechain.clone()).unwrap_or(&[]);
            let sidechain = if side.is_empty() {
                None
            } else {
                side_l.iter_mut().take(n).for_each(|x| *x = 0.0);
                side_r.iter_mut().take(n).for_each(|x| *x = 0.0);
                for &src in side {
                    if let (Some(l), Some(r)) =
                        (buffers.get(src * CHANNELS), buffers.get(src * CHANNELS + 1))
                    {
                        add(side_l, l, n);
                        add(side_r, r, n);
                    }
                }
                match (side_l.get(..n), side_r.get(..n)) {
                    (Some(left), Some(right)) => Some(Sidechain { left, right }),
                    _ => None,
                }
            };
            let Ok([dl, dr]) = buffers.get_disjoint_mut([ol, or]) else {
                continue;
            };
            let (Some(dl), Some(dr)) = (dl.get_mut(..n), dr.get_mut(..n)) else {
                continue;
            };
            node.process(dl, dr, sidechain);
        }
    }
}

fn add(dst: &mut [f32], src: &[f32], n: usize) {
    for (d, s) in dst.iter_mut().zip(src).take(n) {
        *d += *s;
    }
}

fn copy(dst: &mut [f32], src: Option<&Vec<f32>>) {
    match src {
        Some(src) => {
            for (d, s) in dst.iter_mut().zip(src.iter()) {
                *d = *s;
            }
        }
        None => dst.iter_mut().for_each(|x| *x = 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Quelle mit festem Wert je Kanal.
    struct Dc(f32, f32);
    impl Node for Dc {
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: Option<Sidechain<'_>>) {
            l.iter_mut().for_each(|x| *x = self.0);
            r.iter_mut().for_each(|x| *x = self.1);
        }
    }

    /// Verstaerkung, an Ort und Stelle.
    struct Gain(f32);
    impl Node for Gain {
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: Option<Sidechain<'_>>) {
            l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= self.0);
        }
    }

    /// Multipliziert mit dem Schluessel, ohne Schluessel mit -1, damit beides erkennbar ist.
    struct Duck;
    impl Node for Duck {
        fn process(&mut self, l: &mut [f32], r: &mut [f32], sc: Option<Sidechain<'_>>) {
            match sc {
                Some(sc) => {
                    l.iter_mut().zip(sc.left).for_each(|(x, k)| *x *= k);
                    r.iter_mut().zip(sc.right).for_each(|(x, k)| *x *= k);
                }
                None => l.iter_mut().chain(r.iter_mut()).for_each(|x| *x = -*x),
            }
        }
    }

    /// Zaehlt die Frames fortlaufend, erkennt so Stuecke und Ruecksetzer.
    struct Ramp(f32);
    impl Node for Ramp {
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: Option<Sidechain<'_>>) {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                *a = self.0;
                *b = -self.0;
                self.0 += 1.0;
            }
        }
    }

    fn run(p: &mut GraphProcessor, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![f32::NAN; frames];
        let mut r = vec![f32::NAN; frames];
        p.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn nodes_and_edges_are_added_and_removed() {
        let mut g = Graph::new();
        let a = g.add_node(Ports::SOURCE).unwrap();
        let b = g.add_node(Ports::EFFECT).unwrap();
        let c = g.add_node(Ports::KEYED).unwrap();
        assert_ne!(a, b);
        assert_eq!(g.node_count(), 3);
        g.add_edge(Edge::main(a, b)).unwrap();
        g.add_edge(Edge::main(b, c)).unwrap();
        g.add_edge(Edge::sidechain(a, c)).unwrap();
        assert_eq!(g.edge_count(), 3);
        assert!(g.contains_edge(Edge::sidechain(a, c)));
        g.remove_edge(Edge::main(b, c)).unwrap();
        assert!(!g.contains_edge(Edge::main(b, c)));
        assert_eq!(
            g.remove_edge(Edge::main(b, c)),
            Err(GraphError::UnknownEdge(Edge::main(b, c)))
        );
        g.set_output(c).unwrap();
        // Ein Knoten nimmt seine Kanten mit, ein entfernter Ausgang ist kein Ausgang mehr.
        g.remove_node(a).unwrap();
        assert_eq!(g.edge_count(), 0);
        assert!(!g.contains_node(a));
        g.remove_node(c).unwrap();
        assert_eq!(g.output(), None);
        assert_eq!(g.remove_node(c), Err(GraphError::UnknownNode(c)));
        // Kennungen werden nie wiederverwendet.
        let d = g.add_node(Ports::SOURCE).unwrap();
        assert!(d > c);
    }

    #[test]
    fn bad_edges_are_rejected_and_change_nothing() {
        let mut g = Graph::new();
        let src = g.add_node(Ports::SOURCE).unwrap();
        let fx = g.add_node(Ports::EFFECT).unwrap();
        let gone = g.add_node(Ports::EFFECT).unwrap();
        g.remove_node(gone).unwrap();
        assert_eq!(
            g.add_edge(Edge::main(src, gone)),
            Err(GraphError::UnknownNode(gone))
        );
        assert_eq!(
            g.add_edge(Edge::main(gone, fx)),
            Err(GraphError::UnknownNode(gone))
        );
        assert_eq!(
            g.add_edge(Edge::main(fx, src)),
            Err(GraphError::NoSuchPort {
                node: src,
                port: InputPort::Main
            })
        );
        assert_eq!(
            g.add_edge(Edge::sidechain(src, fx)),
            Err(GraphError::NoSuchPort {
                node: fx,
                port: InputPort::Sidechain
            })
        );
        g.add_edge(Edge::main(src, fx)).unwrap();
        assert_eq!(
            g.add_edge(Edge::main(src, fx)),
            Err(GraphError::DuplicateEdge(Edge::main(src, fx)))
        );
        assert_eq!(g.edge_count(), 1);
        assert_eq!(g.set_output(gone), Err(GraphError::UnknownNode(gone)));
    }

    #[test]
    fn cycles_are_rejected_on_both_ports() {
        let mut g = Graph::new();
        let a = g.add_node(Ports::KEYED).unwrap();
        let b = g.add_node(Ports::KEYED).unwrap();
        let c = g.add_node(Ports::KEYED).unwrap();
        assert_eq!(
            g.add_edge(Edge::main(a, a)),
            Err(GraphError::Cycle { from: a, to: a })
        );
        assert_eq!(
            g.add_edge(Edge::sidechain(a, a)),
            Err(GraphError::Cycle { from: a, to: a })
        );
        g.add_edge(Edge::main(a, b)).unwrap();
        g.add_edge(Edge::sidechain(b, c)).unwrap();
        assert_eq!(
            g.add_edge(Edge::main(c, a)),
            Err(GraphError::Cycle { from: c, to: a })
        );
        assert_eq!(
            g.add_edge(Edge::sidechain(c, a)),
            Err(GraphError::Cycle { from: c, to: a })
        );
        assert_eq!(g.edge_count(), 2);
        // Parallele Wege sind kein Kreis.
        g.add_edge(Edge::main(a, c)).unwrap();
        g.add_edge(Edge::sidechain(a, b)).unwrap();
        assert_eq!(g.topological_order().unwrap(), vec![a, b, c]);
    }

    #[test]
    fn order_respects_edges_and_breaks_ties_by_id() {
        let mut g = Graph::new();
        let mix = g.add_node(Ports::EFFECT).unwrap();
        let fx = g.add_node(Ports::EFFECT).unwrap();
        let s1 = g.add_node(Ports::SOURCE).unwrap();
        let s2 = g.add_node(Ports::SOURCE).unwrap();
        let lone = g.add_node(Ports::SOURCE).unwrap();
        g.add_edge(Edge::main(s2, fx)).unwrap();
        g.add_edge(Edge::main(fx, mix)).unwrap();
        g.add_edge(Edge::main(s1, mix)).unwrap();
        // Bereit sind s1, s2, lone: kleinste Kennung zuerst, fx wird nach s2 bereit, ist aber
        // kleiner als lone und kommt deshalb davor.
        assert_eq!(g.topological_order().unwrap(), vec![s1, s2, fx, mix, lone]);
    }

    #[test]
    fn order_does_not_depend_on_edge_insertion_order() {
        let build = |edges_reversed: bool| {
            let mut g = Graph::new();
            let ids: Vec<NodeId> = (0..6).map(|_| g.add_node(Ports::KEYED).unwrap()).collect();
            let mut edges = vec![
                Edge::main(ids[5], ids[0]),
                Edge::main(ids[4], ids[0]),
                Edge::sidechain(ids[3], ids[4]),
                Edge::main(ids[2], ids[5]),
                Edge::main(ids[1], ids[2]),
            ];
            if edges_reversed {
                edges.reverse();
            }
            for e in edges {
                g.add_edge(e).unwrap();
            }
            g.topological_order().unwrap()
        };
        let a = build(false);
        assert_eq!(a, build(true));
        let idx = |n: u32| a.iter().position(|id| id.index() == n).unwrap();
        assert!(idx(1) < idx(2) && idx(2) < idx(5) && idx(5) < idx(0));
        assert!(idx(3) < idx(4) && idx(4) < idx(0));
    }

    #[test]
    fn compile_needs_output_and_block_size() {
        let mut g = Graph::new();
        let a = g.add_node(Ports::SOURCE).unwrap();
        assert_eq!(g.compile(64), Err(GraphError::NoOutput));
        g.set_output(a).unwrap();
        assert_eq!(g.compile(0), Err(GraphError::InvalidBlockSize));
        let s = g.compile(64).unwrap();
        assert_eq!(s.order(), &[a]);
        assert_eq!(s.max_block(), 64);
        assert_eq!(s.buffer_count(), 1);
    }

    #[test]
    fn a_long_chain_reuses_two_buffers() {
        let mut g = Graph::new();
        let mut prev = g.add_node(Ports::SOURCE).unwrap();
        for _ in 0..20 {
            let fx = g.add_node(Ports::EFFECT).unwrap();
            g.add_edge(Edge::main(prev, fx)).unwrap();
            prev = fx;
        }
        g.set_output(prev).unwrap();
        let s = g.compile(32).unwrap();
        assert_eq!(s.buffer_count(), 2);
        // Kein Knoten schreibt in den Puffer, aus dem er liest.
        for &n in s.order() {
            let out = s.output_buffer_of(n).unwrap();
            assert!(
                !s.input_buffers_of(n, InputPort::Main)
                    .unwrap()
                    .contains(&out)
            );
        }
    }

    #[test]
    fn live_buffers_are_never_shared() {
        // Fan out und Sidechain: der Ausgang von src lebt bis zum letzten Leser.
        let mut g = Graph::new();
        let src = g.add_node(Ports::SOURCE).unwrap();
        let a = g.add_node(Ports::EFFECT).unwrap();
        let b = g.add_node(Ports::EFFECT).unwrap();
        let key = g.add_node(Ports::SOURCE).unwrap();
        let c = g.add_node(Ports::KEYED).unwrap();
        let mix = g.add_node(Ports::KEYED).unwrap();
        g.add_edge(Edge::main(src, a)).unwrap();
        g.add_edge(Edge::main(src, b)).unwrap();
        g.add_edge(Edge::main(a, c)).unwrap();
        g.add_edge(Edge::sidechain(key, c)).unwrap();
        g.add_edge(Edge::main(c, mix)).unwrap();
        g.add_edge(Edge::main(b, mix)).unwrap();
        g.add_edge(Edge::sidechain(src, mix)).unwrap();
        g.set_output(mix).unwrap();
        let s = g.compile(16).unwrap();
        // Nachrechnen: welcher Knoten haelt welchen Puffer, und kein lebender wird ueberschrieben.
        let order = s.order().to_vec();
        let mut holder: BTreeMap<usize, NodeId> = BTreeMap::new();
        for (i, &n) in order.iter().enumerate() {
            for port in [InputPort::Main, InputPort::Sidechain] {
                for &buf in s.input_buffers_of(n, port).unwrap() {
                    let from = holder[&buf];
                    assert!(
                        g.contains_edge(Edge { from, to: n, port }),
                        "{n} liest falsch"
                    );
                }
            }
            let out = s.output_buffer_of(n).unwrap();
            if let Some(&prev) = holder.get(&out) {
                // Der alte Inhalt darf von keinem spaeteren Knoten mehr gebraucht werden.
                for &later in &order[i..] {
                    for port in [InputPort::Main, InputPort::Sidechain] {
                        assert!(!g.contains_edge(Edge {
                            from: prev,
                            to: later,
                            port
                        }));
                    }
                }
            }
            holder.insert(out, n);
        }
        assert!(s.buffer_count() < order.len());
    }

    #[test]
    fn process_sums_inputs_in_order() {
        // (1 + 2) * 0.5 und daneben 4, summiert im Mix: 5.5 links, (3 + 30) * 0.5 + 40 rechts.
        let mut g = Graph::new();
        let s1 = g.add_node(Ports::SOURCE).unwrap();
        let s2 = g.add_node(Ports::SOURCE).unwrap();
        let s3 = g.add_node(Ports::SOURCE).unwrap();
        let half = g.add_node(Ports::EFFECT).unwrap();
        let mix = g.add_node(Ports::EFFECT).unwrap();
        g.add_edge(Edge::main(s1, half)).unwrap();
        g.add_edge(Edge::main(s2, half)).unwrap();
        g.add_edge(Edge::main(half, mix)).unwrap();
        g.add_edge(Edge::main(s3, mix)).unwrap();
        g.set_output(mix).unwrap();
        let s = g.compile(64).unwrap();
        let mut p = GraphProcessor::new(s, |id| -> Box<dyn Node> {
            match id {
                _ if id == s1 => Box::new(Dc(1.0, 3.0)),
                _ if id == s2 => Box::new(Dc(2.0, 30.0)),
                _ if id == s3 => Box::new(Dc(4.0, 40.0)),
                _ if id == half => Box::new(Gain(0.5)),
                _ => Box::new(Gain(1.0)),
            }
        });
        let (l, r) = run(&mut p, 100);
        assert!(l.iter().all(|&x| x == 5.5), "{l:?}");
        assert!(r.iter().all(|&x| x == 56.5), "{r:?}");
    }

    #[test]
    fn sidechain_arrives_separately_and_only_with_an_edge() {
        let mut g = Graph::new();
        let sig = g.add_node(Ports::SOURCE).unwrap();
        let k1 = g.add_node(Ports::SOURCE).unwrap();
        let k2 = g.add_node(Ports::SOURCE).unwrap();
        let keyed = g.add_node(Ports::KEYED).unwrap();
        let unkeyed = g.add_node(Ports::KEYED).unwrap();
        let mix = g.add_node(Ports::EFFECT).unwrap();
        g.add_edge(Edge::main(sig, keyed)).unwrap();
        g.add_edge(Edge::sidechain(k1, keyed)).unwrap();
        g.add_edge(Edge::sidechain(k2, keyed)).unwrap();
        g.add_edge(Edge::main(sig, unkeyed)).unwrap();
        g.add_edge(Edge::main(keyed, mix)).unwrap();
        g.add_edge(Edge::main(unkeyed, mix)).unwrap();
        g.set_output(mix).unwrap();
        let mut p = GraphProcessor::new(g.compile(8).unwrap(), |id| -> Box<dyn Node> {
            match id {
                _ if id == sig => Box::new(Dc(2.0, 3.0)),
                _ if id == k1 => Box::new(Dc(0.25, 1.0)),
                _ if id == k2 => Box::new(Dc(0.25, 0.0)),
                _ if id == mix => Box::new(Gain(1.0)),
                _ => Box::new(Duck),
            }
        });
        // keyed: 2 * 0.5 = 1 und 3 * 1 = 3, unkeyed: -2 und -3, die Schluessel selbst fehlen im Mix.
        let (l, r) = run(&mut p, 20);
        assert!(l.iter().all(|&x| x == -1.0), "{l:?}");
        assert!(r.iter().all(|&x| x == 0.0), "{r:?}");
    }

    #[test]
    fn long_and_uneven_buffers_run_in_blocks() {
        let mut g = Graph::new();
        let ramp = g.add_node(Ports::SOURCE).unwrap();
        g.set_output(ramp).unwrap();
        let mut p = GraphProcessor::new(g.compile(7).unwrap(), |_| Box::new(Ramp(0.0)));
        let (l, r) = run(&mut p, 50);
        for (i, (&a, &b)) in l.iter().zip(&r).enumerate() {
            assert_eq!(a, i as f32);
            assert_eq!(b, -(i as f32));
        }
        // Ungleich lange Slices: der Ueberhang wird still, die Rampe laeuft nur ueber das Kuerzere.
        let mut l = vec![f32::NAN; 5];
        let mut r = vec![f32::NAN; 9];
        p.process(&mut l, &mut r);
        assert_eq!(l, vec![50.0, 51.0, 52.0, 53.0, 54.0]);
        assert_eq!(&r[5..], &[0.0; 4]);
        p.process(&mut [], &mut []);
        let (l, _) = run(&mut p, 1);
        assert_eq!(l, vec![55.0]);
    }

    #[test]
    fn errors_have_readable_messages() {
        let e = GraphError::Cycle {
            from: NodeId(3),
            to: NodeId(1),
        };
        assert_eq!(
            e.to_string(),
            "Kante von Knoten 3 nach Knoten 1 wuerde einen Kreis schliessen"
        );
        assert!(!GraphError::NoOutput.to_string().is_empty());
    }
}
