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
    next_id: u32,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Legt einen Knoten mit diesen Eingaengen an.
    pub fn add_node(&mut self, _ports: Ports) -> Result<NodeId, GraphError> {
        let id = NodeId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(GraphError::TooManyNodes)?;
        Ok(id)
    }

    /// Entfernt einen Knoten samt allen Kanten, die ihn beruehren.
    pub fn remove_node(&mut self, id: NodeId) -> Result<(), GraphError> {
        Err(GraphError::UnknownNode(id))
    }

    /// Fuegt eine Kante hinzu.
    pub fn add_edge(&mut self, edge: Edge) -> Result<(), GraphError> {
        Err(GraphError::UnknownNode(edge.to))
    }

    /// Entfernt eine Kante.
    pub fn remove_edge(&mut self, edge: Edge) -> Result<(), GraphError> {
        Err(GraphError::UnknownEdge(edge))
    }

    /// Setzt den Knoten, dessen Ausgang `GraphProcessor::process` liefert.
    pub fn set_output(&mut self, id: NodeId) -> Result<(), GraphError> {
        Err(GraphError::UnknownNode(id))
    }

    pub fn output(&self) -> Option<NodeId> {
        None
    }

    pub fn ports(&self, _id: NodeId) -> Option<Ports> {
        None
    }

    pub fn contains_node(&self, _id: NodeId) -> bool {
        false
    }

    pub fn contains_edge(&self, _edge: Edge) -> bool {
        false
    }

    pub fn node_count(&self) -> usize {
        0
    }

    pub fn edge_count(&self) -> usize {
        0
    }

    /// Alle Kanten, sortiert nach Quelle, Ziel und Eingang.
    pub fn edges(&self) -> impl Iterator<Item = Edge> + '_ {
        std::iter::empty()
    }

    /// Reihenfolge, in der alle Knoten laufen.
    pub fn topological_order(&self) -> Result<Vec<NodeId>, GraphError> {
        Ok(Vec::new())
    }

    /// Uebersetzt den Graphen in einen Ablaufplan fuer Bloecke bis `max_block` Frames.
    pub fn compile(&self, _max_block: usize) -> Result<Schedule, GraphError> {
        Err(GraphError::NoOutput)
    }
}

/// Fertiger, unveraenderlicher Ablaufplan. Schritt `i` bearbeitet den Knoten `order()[i]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    order: Box<[NodeId]>,
    max_block: usize,
}

impl Schedule {
    /// Knoten in der Reihenfolge der Bearbeitung.
    pub fn order(&self) -> &[NodeId] {
        &self.order
    }

    /// Anzahl Stereo Puffer, die der Ablauf braucht.
    pub fn buffer_count(&self) -> usize {
        0
    }

    /// Groesster Block, den ein Knoten auf einmal sieht.
    pub fn max_block(&self) -> usize {
        self.max_block
    }

    /// Stereo Puffer, in den `id` schreibt.
    pub fn output_buffer_of(&self, _id: NodeId) -> Option<usize> {
        None
    }

    /// Stereo Puffer, aus denen die Kanten in den Eingang `port` von `id` gelesen werden.
    pub fn input_buffers_of(&self, _id: NodeId, _port: InputPort) -> Option<&[usize]> {
        None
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
}

impl GraphProcessor {
    /// Legt alle Puffer an und holt je Knoten eine Instanz von `make`.
    pub fn new(schedule: Schedule, _make: impl FnMut(NodeId) -> Box<dyn Node>) -> Self {
        GraphProcessor { schedule }
    }

    pub fn schedule(&self) -> &Schedule {
        &self.schedule
    }

    /// Fuellt `left` und `right` mit dem Ausgang des Graphen.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        left.iter_mut()
            .chain(right.iter_mut())
            .for_each(|x| *x = 0.0);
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
