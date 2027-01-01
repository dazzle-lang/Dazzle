//! What each end does, once every move is known.
//!
//! The lowering ends whatever a scope or a statement holds on each way out of it, and cannot
//! tell whether something took it first: a `move` on one path only, an operand handed over. Here
//! each place that may end on its own is followed, whether it may be there and whether it may be
//! gone, and each end becomes nothing, itself, one that asks (`maybe`), or one for each part left
//! of a value some of which was moved out (spec §6.5, as `dz_c`'s drop flags do).

use dz_check::TypeTable;
use dz_hir::ty::Ty;

use super::types::{self, drop_order, part_of};
use super::{
    Element, Ending, Given, Instr, NameId, NameKind, Old, Op, Path, Step, Steps, Terminator,
};

pub(super) fn settle(steps: &mut Steps, table: &TypeTable) {
    find_kept(steps);
    let places = Places::of(steps, table);
    let states = places.flow(steps);
    for (b, state) in states.into_iter().enumerate() {
        let Some(mut state) = state else { continue };
        let old = std::mem::take(&mut steps.blocks[b].instrs);
        let mut new = Vec::with_capacity(old.len());
        for i in old {
            if matches!(i.op, Op::End { .. } | Op::Write { .. }) {
                places.settled(steps, &state, i.clone(), &mut new);
                places.after(steps, &i.op, &mut state);
            } else {
                places.after(steps, &i.op, &mut state);
                new.push(i);
            }
        }
        steps.blocks[b].instrs = new;
    }
}

/// Marks the names whose storage's end can be told: something borrows it, or an element is
/// named by it.
fn find_kept(steps: &mut Steps) {
    let mut kept = vec![false; steps.names.len()];
    let mut by_place = |p: &Path| {
        for s in &p.steps {
            if let Step::Element(Element::Name { name, .. }) = s {
                kept[name.index()] = true;
            }
        }
    };
    for b in &steps.blocks {
        for i in &b.instrs {
            if let Some(p) = i.op.place() {
                by_place(p);
            }
            if let Some(Element::Name { name, .. }) = i.index {
                by_place(&Path::of(name).then(Step::Element(Element::Name { name, plus: 0 })));
            }
        }
        if let Terminator::Switch { on, .. } = &b.end {
            by_place(on);
        }
    }
    for b in &steps.blocks {
        for i in &b.instrs {
            if let Op::Borrow { place, .. } = &i.op {
                if place.is_own() {
                    kept[place.root.index()] = true;
                }
            }
        }
    }
    for (n, kept) in steps.names.iter_mut().zip(kept) {
        let ends =
            !matches!(n.kind, NameKind::Static(_) | NameKind::Const(_) | NameKind::Literal(_));
        n.kept = ends && kept;
    }
}

/// One place that may end on its own.
struct Node {
    steps: Vec<Step>,
    ty: Ty,
    /// Its parts, in the order its drop drops them; empty where it only ever ends whole.
    parts: Vec<usize>,
    /// Where its state is; of one with parts, that of its storage, which one of them moved
    /// out leaves there.
    leaf: usize,
}

struct Places<'t> {
    table: &'t TypeTable,
    nodes: Vec<Node>,
    /// The node of each name, for one that has one.
    roots: Vec<Option<usize>>,
    leaves: usize,
}

/// Whether each leaf may be there, and may be gone.
#[derive(Clone, PartialEq)]
struct State {
    there: Vec<u64>,
    gone: Vec<u64>,
}

impl State {
    fn get(&self, leaf: usize) -> (bool, bool) {
        let bit = 1 << (leaf % 64);
        (self.there[leaf / 64] & bit != 0, self.gone[leaf / 64] & bit != 0)
    }

    fn set(&mut self, leaf: usize, there: bool) {
        let (at, bit) = (leaf / 64, 1 << (leaf % 64));
        if there {
            self.there[at] |= bit;
            self.gone[at] &= !bit;
        } else {
            self.there[at] &= !bit;
            self.gone[at] |= bit;
        }
    }

    /// Whether `other` adds anything.
    fn join(&mut self, other: &State) -> bool {
        let mut changed = false;
        let mine = self.there.iter_mut().chain(&mut self.gone);
        for (a, b) in mine.zip(other.there.iter().chain(&other.gone)) {
            changed |= *b & !*a != 0;
            *a |= *b;
        }
        changed
    }
}

/// How a place is followed.
enum Found {
    /// It is a node, or all there is in one.
    Node(usize),
    /// It is inside something that ends whole, or behind a pointer.
    Within,
}

impl<'t> Places<'t> {
    fn of(steps: &Steps, table: &'t TypeTable) -> Self {
        let roots = Vec::with_capacity(steps.names.len());
        let mut out = Places { table, nodes: Vec::new(), roots, leaves: 0 };
        for n in &steps.names {
            let root = (n.owns || n.kept).then(|| out.leaf(Vec::new(), n.ty.clone()));
            out.roots.push(root);
        }
        for b in &steps.blocks {
            for i in &b.instrs {
                match &i.op {
                    Op::Read { place, moved: true, .. }
                    | Op::Write { place, .. }
                    | Op::End { place, .. } => out.follow(place),
                    Op::Make { to, parts, .. } => {
                        for (step, given) in parts {
                            if let (Some(step), Given::Later) = (step, given) {
                                out.follow(&Path::of(*to).then(step.clone()));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn leaf(&mut self, steps: Vec<Step>, ty: Ty) -> usize {
        self.nodes.push(Node { steps, ty, parts: Vec::new(), leaf: self.leaves });
        self.leaves += 1;
        self.nodes.len() - 1
    }

    /// Gives the place at `p`, where it may end on its own, a node, and so its neighbours.
    fn follow(&mut self, p: &Path) {
        let Some(root) = self.roots[p.root.index()] else { return };
        let (len, whole) = part_of(self.table, &self.nodes[root].ty, &p.steps);
        if !whole {
            return;
        }
        let mut at = root;
        for step in &p.steps[..len] {
            if self.nodes[at].parts.is_empty() {
                let order = drop_order(self.table, &self.nodes[at].ty).unwrap_or_default();
                let before = self.nodes[at].steps.clone();
                let parts = order.into_iter().map(|(s, t)| {
                    let mut steps = before.clone();
                    steps.push(s);
                    self.leaf(steps, t)
                });
                let parts: Vec<usize> = parts.collect();
                self.nodes[at].parts = parts;
            }
            let next = self.nodes[at].parts.iter().copied();
            match next.into_iter().find(|n| self.nodes[*n].steps.last() == Some(step)) {
                Some(n) => at = n,
                None => return,
            }
        }
    }

    fn find(&self, p: &Path) -> Found {
        let Some(root) = self.roots[p.root.index()] else { return Found::Within };
        let (len, whole) = part_of(self.table, &self.nodes[root].ty, &p.steps);
        if !whole {
            return Found::Within;
        }
        let mut at = root;
        for step in &p.steps[..len] {
            let next = self.nodes[at].parts.iter().copied();
            match next.into_iter().find(|n| self.nodes[*n].steps.last() == Some(step)) {
                Some(n) => at = n,
                None => return Found::Within,
            }
        }
        Found::Node(at)
    }

    /// The leaves of `node`, in the order they are dropped.
    fn leaves_of(&self, node: usize) -> Vec<usize> {
        let n = &self.nodes[node];
        match n.parts.is_empty() {
            true => vec![node],
            false => n.parts.iter().flat_map(|p| self.leaves_of(*p)).collect(),
        }
    }

    fn set(&self, state: &mut State, node: usize, there: bool) {
        state.set(self.nodes[node].leaf, there);
        for p in &self.nodes[node].parts {
            self.set(state, *p, there);
        }
    }

    fn set_name(&self, state: &mut State, n: NameId, there: bool) {
        if let Some(root) = self.roots[n.index()] {
            self.set(state, root, there);
        }
    }

    // --- the flow ----------------------------------------------------------------------

    /// The state each block starts with; none for one nothing reaches.
    fn flow(&self, steps: &Steps) -> Vec<Option<State>> {
        let words = self.leaves.div_ceil(64);
        let mut start = State { there: vec![0; words], gone: vec![u64::MAX; words] };
        for p in &steps.params {
            self.set_name(&mut start, *p, true);
        }
        let mut states: Vec<Option<State>> = vec![None; steps.blocks.len()];
        states[steps.entry.index()] = Some(start);
        let mut work = std::collections::BTreeSet::from([steps.entry]);
        while let Some(b) = work.pop_first() {
            let Some(mut state) = states[b.index()].clone() else { continue };
            for i in &steps.blocks[b.index()].instrs {
                self.after(steps, &i.op, &mut state);
            }
            for to in steps.blocks[b.index()].end.targets() {
                let changed = match &mut states[to.index()] {
                    Some(s) => s.join(&state),
                    none => {
                        *none = Some(state.clone());
                        true
                    }
                };
                if changed {
                    work.insert(to);
                }
            }
        }
        states
    }

    fn after(&self, steps: &Steps, op: &Op, state: &mut State) {
        // An operand that owns is its taker's.
        if !matches!(op, Op::Use { .. }) {
            for n in op.operands() {
                if steps.names[n.index()].owns {
                    self.set_name(state, n, false);
                }
            }
        }
        match op {
            Op::Read { place, moved: true, .. } | Op::End { place, .. } => {
                if let Found::Node(n) = self.find(place) {
                    self.set(state, n, false);
                }
            }
            Op::Write { place, .. } => {
                if let Found::Node(n) = self.find(place) {
                    let root = &self.nodes[self.roots[place.root.index()].expect("it has a node")];
                    // Into what a `return` took: nothing is made there.
                    let is_there = place.steps.is_empty() || state.get(root.leaf).0;
                    if is_there
                        && part_of(self.table, &root.ty, &place.steps).0 == place.steps.len()
                    {
                        self.set(state, n, true);
                    }
                }
            }
            _ => {}
        }
        if let Some(to) = op.to() {
            self.set_name(state, to, true);
        }
        if let Op::Make { to, parts, .. } = op {
            for (step, given) in parts {
                if let (Some(step), Given::Later) = (step, given) {
                    if let Found::Node(n) = self.find(&Path::of(*to).then(step.clone())) {
                        self.set(state, n, false);
                    }
                }
            }
        }
    }

    // --- what each instruction becomes --------------------------------------------------

    fn settled(&self, steps: &Steps, state: &State, i: Instr, out: &mut Vec<Instr>) {
        let Instr { span, from, is_unsafe, index, .. } = i;
        let mut push = |op: Op| out.push(Instr { op, span, from, is_unsafe, index });
        match i.op {
            Op::End { place, how, maybe } => {
                let Found::Node(node) = self.find(&place) else {
                    // A name nothing asks the end of; or storage the program itself looks
                    // after, `destroy(self.data[i])`.
                    if !place.steps.is_empty() {
                        push(Op::End { place, how, maybe });
                    }
                    return;
                };
                self.end(steps, state, node, place, how, &mut push);
            }
            Op::Write { place, value, old: Old::Value } => {
                let Found::Node(node) = self.find(&place) else {
                    push(Op::Write { place, value, old: Old::Value });
                    return;
                };
                let leaves = self.leaves_of(node);
                let storage = state.get(self.nodes[node].leaf);
                let all = leaves.iter().map(|l| state.get(self.nodes[*l].leaf));
                let old = if !storage.0 {
                    Old::None
                } else if !storage.1 && { all }.all(|s| s == (true, false)) {
                    Old::Value
                } else if self.nodes[node].parts.is_empty() {
                    Old::Maybe
                } else {
                    // Some of it was moved out: what is left goes part by part.
                    self.parts(state, node, place.root, &mut push);
                    let maybe = storage.1;
                    push(Op::End { place: place.clone(), how: Ending::Gone, maybe });
                    Old::None
                };
                push(Op::Write { place, value, old });
            }
            op => push(op),
        }
    }

    /// The end of `node`, at `place`.
    fn end(
        &self,
        steps: &Steps,
        state: &State,
        node: usize,
        place: Path,
        how: Ending,
        push: &mut impl FnMut(Op),
    ) {
        let leaves = self.leaves_of(node);
        let storage = state.get(self.nodes[node].leaf);
        if !storage.0 {
            return;
        }
        let owns =
            types::owns(self.table, &self.nodes[node].ty) && steps.names[place.root.index()].owns;
        let how = if owns { how } else { Ending::Gone };
        let whole = leaves.iter().all(|l| !state.get(self.nodes[*l].leaf).1);
        let there = !storage.1 && whole;
        if self.nodes[node].parts.is_empty() || there {
            push(Op::End { place, how, maybe: !there });
            return;
        }
        if owns {
            self.parts(state, node, place.root, push);
        }
        push(Op::End { place, how: Ending::Gone, maybe: storage.1 });
    }

    /// Each part of `node` that may be there and owns, dropped.
    fn parts(&self, state: &State, node: usize, root: NameId, push: &mut impl FnMut(Op)) {
        for l in self.leaves_of(node) {
            let n = &self.nodes[l];
            let (there, gone) = state.get(n.leaf);
            if there && types::owns(self.table, &n.ty) {
                let place = Path { root, steps: n.steps.clone() };
                push(Op::End { place, how: Ending::Drop, maybe: gone });
            }
        }
    }
}
