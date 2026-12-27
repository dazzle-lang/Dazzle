//! Places: a root and every step to the memory, with nothing on the way looked through.
//!
//! A [`Place`] is a number, one for each path there is, so that two are the same where their
//! numbers are. No path goes through a reference: `ops.rs` puts what the reference refers to in
//! its place (`resolve`). So the steps are fields, parts, elements, payloads, and the two that go
//! into memory that dies apart from what holds it ([`Hop::Owned`], [`Hop::Inline`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dz_check::TypeTable;
use dz_hir::ty::Ty;
use dz_resolve::{Resolution, SymbolId};

use crate::steps::{types, Element, End, NameId, NameKind, Step, Steps};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Place(pub u32);

/// Where a path starts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Root {
    /// A name of the body: its own storage.
    Name(NameId),
    Static(SymbolId),
    /// The value that handles of one type keep, by its number in the walk: any of them.
    Shared(u32),
    /// What the caller put in this slot, before the body ran.
    Caller(Place),
    /// A value of a type as a signature writes it, its parameters no type yet: no value of the
    /// body's, only what a clause's path is followed through beside the one it names.
    Declared(u32),
    /// What nothing ends: a literal's text, a constant, no view at all.
    Forever,
    /// Where nothing says it is, and code that is `unsafe` or C's answers for it.
    Vouched,
    /// Where the check cannot say. A use of it is refused.
    Lost,
}

/// One step of a path.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Hop {
    Field(Rc<str>),
    /// A member of a C union: it shares its memory with the others.
    Overlaid(Rc<str>),
    AnyField,
    Part(usize),
    Parts(End, End),
    AnyPart,
    Element(Element),
    /// The element a value keeps for one type, by the type's number (§22.8), and whether that is
    /// one type here and not a parameter, which may be any.
    Key(u32, bool),
    /// Some run of a sequence's elements.
    Range,
    Payload(usize),
    Some,
    Ok,
    Error,
    /// Into the memory an `own` pointer owns.
    Owned,
    /// Into the bytes a tie names where they are: a `String`'s text, which is in the `String`
    /// or behind it. They go when it moves, and when it is written over too.
    Inline,
    /// Somewhere under the place before it, or there. One with a number is the same place each
    /// time it is met, until what gave it runs again; 0 is any place at all.
    Under(u32),
    /// The same, and in the place's own bytes: past no payload and no memory of its own.
    Within(u32),
}

impl Hop {
    /// Whether what is past it dies when what it is a step of is written over.
    pub fn is_let_go(&self) -> bool {
        matches!(
            self,
            Hop::Owned
                | Hop::Inline
                | Hop::Key(..)
                | Hop::Payload(_)
                | Hop::Overlaid(_)
                | Hop::Some
                | Hop::Ok
                | Hop::Error
        )
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self, Hop::Under(_) | Hop::Within(_))
    }
}

struct Node {
    parent: Option<(Place, Hop)>,
    root: Root,
    ty: Ty,
    /// Whether it is a sequence itself, rather than where a view of one is kept.
    memory: bool,
    depth: u32,
}

/// Every place met in one body.
pub struct Places<'a> {
    pub table: &'a TypeTable,
    pub res: &'a Resolution,
    pub steps: &'a Steps,
    nodes: RefCell<Vec<Node>>,
    hops: RefCell<HashMap<(Place, Hop), Place>>,
    /// Those a step that names none leads to, each of a type of its own: two that are somewhere under
    /// one place are the same place only if they are of one type.
    unnamed: RefCell<HashMap<(Place, Hop), Vec<Place>>>,
    roots: RefCell<HashMap<Root, Place>>,
    /// Each [`Hop::Under`]'s number, by what gave it.
    unknown: RefCell<HashMap<(Site, u32, Place), u32>>,
    /// Which instruction gave each.
    given: RefCell<Vec<Site>>,
    types: RefCell<Vec<Ty>>,
}

/// An instruction: its block, and its place there.
pub type Site = (u32, u32);

/// How long a path may be. A longer one is cut to [`KEPT`] steps, and is somewhere under that:
/// every event that ended the long one ends it too.
const LONGEST: u32 = 28;
const KEPT: u32 = 12;

impl<'a> Places<'a> {
    pub fn new(steps: &'a Steps, table: &'a TypeTable, res: &'a Resolution) -> Self {
        Places {
            table,
            res,
            steps,
            nodes: RefCell::default(),
            hops: RefCell::default(),
            unnamed: RefCell::default(),
            roots: RefCell::default(),
            unknown: RefCell::default(),
            given: RefCell::new(vec![(u32::MAX, u32::MAX)]),
            types: RefCell::default(),
        }
    }

    fn push(&self, node: Node) -> Place {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(node);
        Place(nodes.len() as u32 - 1)
    }

    /// The place `root` is, of type `ty`; `memory` as [`types::step_type`] has it.
    pub fn root(&self, root: Root, ty: &Ty, memory: bool) -> Place {
        if let Some(p) = self.roots.borrow().get(&root) {
            return *p;
        }
        let p = self.push(Node { parent: None, root, ty: ty.clone(), memory, depth: 0 });
        self.roots.borrow_mut().insert(root, p);
        p
    }

    pub fn forever(&self) -> Place {
        self.root(Root::Forever, &Ty::Error, false)
    }

    pub fn vouched(&self) -> Place {
        self.root(Root::Vouched, &Ty::Error, false)
    }

    pub fn lost(&self) -> Place {
        self.root(Root::Lost, &Ty::Error, false)
    }

    /// The storage of the name `n`.
    pub fn name(&self, n: NameId) -> Place {
        let name = &self.steps.names[n.index()];
        match name.kind {
            NameKind::Static(sym) => self.root(Root::Static(sym), &name.ty, false),
            NameKind::Const(_) => self.root(Root::Name(n), &name.ty, false),
            NameKind::Local(_) | NameKind::Param(_) | NameKind::Literal(_) | NameKind::Temp => {
                self.root(Root::Name(n), &name.ty, false)
            }
        }
    }

    pub fn root_of(&self, p: Place) -> Root {
        self.nodes.borrow()[p.0 as usize].root
    }

    pub fn ty(&self, p: Place) -> Ty {
        self.nodes.borrow()[p.0 as usize].ty.clone()
    }

    pub fn memory(&self, p: Place) -> bool {
        self.nodes.borrow()[p.0 as usize].memory
    }

    pub fn parent(&self, p: Place) -> Option<(Place, Hop)> {
        self.nodes.borrow()[p.0 as usize].parent.clone()
    }

    fn depth(&self, p: Place) -> u32 {
        self.nodes.borrow()[p.0 as usize].depth
    }

    /// The steps from the root, and the root.
    pub fn path(&self, p: Place) -> (Root, Vec<Hop>) {
        let nodes = self.nodes.borrow();
        let mut out = Vec::new();
        let mut at = &nodes[p.0 as usize];
        while let Some((up, hop)) = &at.parent {
            out.push(hop.clone());
            at = &nodes[up.0 as usize];
        }
        out.reverse();
        (at.root, out)
    }

    /// `p` and each place it is in, the outermost first.
    pub fn above(&self, p: Place) -> Vec<Place> {
        let mut out = vec![p];
        let mut at = p;
        while let Some((up, _)) = self.parent(at) {
            out.push(up);
            at = up;
        }
        out.reverse();
        out
    }

    /// Whether nothing under this root can end, and nothing in it is the body's to follow.
    pub fn is_outside(&self, p: Place) -> bool {
        matches!(self.root_of(p), Root::Forever | Root::Vouched | Root::Lost)
    }

    /// The type's number: the same for the same type.
    pub fn type_number(&self, ty: &Ty) -> u32 {
        let mut types = self.types.borrow_mut();
        if let Some(i) = types.iter().position(|t| t == ty) {
            return i as u32;
        }
        types.push(ty.clone());
        types.len() as u32 - 1
    }

    /// A value of the type `ty`, as a signature has it.
    pub fn declared(&self, ty: &Ty) -> Place {
        self.root(Root::Declared(self.type_number(ty)), ty, false)
    }

    /// The step `hop` from `p`. `hint` is the type of what it leads to, where the place's own
    /// type does not say.
    pub fn child(&self, p: Place, hop: Hop, hint: Option<(&Ty, bool)>) -> Place {
        if self.is_outside(p) {
            return p;
        }
        let up = self.parent(p);
        match (&up, &hop) {
            // One of a run's elements is any of those the run is of.
            (Some((of, Hop::Range)), Hop::Element(_)) => {
                return self.child(*of, Hop::Element(Element::Any), hint);
            }
            (Some((_, Hop::Range)), Hop::Range) | (Some((_, Hop::Inline)), Hop::Inline) => {
                return p
            }
            // What an owning pointer owns, `p^`, is the first of a run there may be more of: a
            // path to the memory itself ends at `Owned`, and says so by having no element.
            (Some((_, Hop::Owned)), h)
                if !matches!(h, Hop::Element(_) | Hop::Range | Hop::Key(..)) && !h.is_unknown() =>
            {
                let first = self.child(p, Hop::Element(Element::Literal(0)), None);
                return self.child(first, hop, hint);
            }
            _ => {}
        }
        if hop.is_unknown() {
            let (ty, memory) = hint.map_or((&Ty::Error, false), |h| h);
            let of_type = |c: &&Place| {
                let node = &self.nodes.borrow()[c.0 as usize];
                node.memory == memory && node.ty == *ty
            };
            let known = self.unnamed.borrow().get(&(p, hop.clone())).cloned().unwrap_or_default();
            if let Some(c) = known.iter().find(of_type) {
                return *c;
            }
        } else if let Some(c) = self.hops.borrow().get(&(p, hop.clone())) {
            return *c;
        }
        if let (Some((base, last)), Hop::Under(n)) = (&up, &hop) {
            if last.is_unknown() {
                return self.child(*base, Hop::Under(*n), hint);
            }
        }
        // Somewhere under what is itself under two places no one knows is somewhere under the
        // first: a loop would find another each time it went round.
        if hop.is_unknown() {
            let above = self.above(p);
            let is_unknown = |a: &Place| self.parent(*a).is_some_and(|(_, h)| h.is_unknown());
            let mut unknown = above.iter().copied().filter(|a| is_unknown(a));
            if let (Some(first), Some(_)) = (unknown.next(), unknown.next()) {
                let (base, _) = self.parent(first).expect("a step leads to it");
                let n = match hop {
                    Hop::Under(n) | Hop::Within(n) => n,
                    _ => 0,
                };
                return self.child(base, Hop::Under(n), hint);
            }
        }
        if self.depth(p) >= LONGEST {
            let kept = self.above(p)[KEPT as usize];
            let (ty, memory) = hint.map_or((Ty::Error, false), |(t, m)| (t.clone(), m));
            return self.child(kept, Hop::Under(0), Some((&ty, memory)));
        }
        let (ty, memory) = self.type_after(p, &hop, hint);
        // A node in a node in a node is somewhere under the first: a walk down one has no end.
        if matches!(ty, Ty::Named { .. }) && !hop.is_unknown() {
            let above = self.above(p);
            let mut same = above.iter().filter(|a| self.is_a(**a, &ty));
            if let (Some(first), Some(_)) = (same.next(), same.next()) {
                return self.child(*first, Hop::Under(0), Some((&ty, memory)));
            }
        }
        let depth = self.depth(p) + 1;
        let root = self.root_of(p);
        let c = self.push(Node { parent: Some((p, hop.clone())), root, ty, memory, depth });
        if hop.is_unknown() {
            self.unnamed.borrow_mut().entry((p, hop)).or_default().push(c);
            return c;
        }
        self.hops.borrow_mut().insert((p, hop.clone()), c);
        // A field whose tie is its own bytes is those bytes to whoever views them.
        if let Hop::Field(name) = &hop {
            if self.is_text_like(p, name) {
                let (ty, memory) = (self.ty(c), self.memory(c));
                let bytes = self.child(c, Hop::Inline, Some((&ty, memory)));
                self.hops.borrow_mut().insert((p, hop.clone()), bytes);
                return bytes;
            }
        }
        c
    }

    fn is_a(&self, p: Place, ty: &Ty) -> bool {
        let node = &self.nodes.borrow()[p.0 as usize];
        !node.memory && node.ty == *ty
    }

    fn type_after(&self, p: Place, hop: &Hop, hint: Option<(&Ty, bool)>) -> (Ty, bool) {
        let given = hint.map(|(t, m)| (t.clone(), m));
        let (ty, memory) = (self.ty(p), self.memory(p));
        let step = match hop {
            Hop::Field(n) => Step::Field(n.clone()),
            Hop::Overlaid(n) => Step::Overlaid(n.clone()),
            Hop::AnyField => return given.unwrap_or((Ty::Error, false)),
            Hop::Part(i) => Step::Part(*i),
            Hop::Parts(a, b) => Step::Parts(*a, *b),
            Hop::AnyPart => Step::AnyPart,
            Hop::Element(e) => Step::Element(*e),
            Hop::Range => Step::Range,
            Hop::Payload(i) => Step::Payload(*i),
            Hop::Some => Step::Some,
            Hop::Ok => Step::Ok,
            Hop::Error => Step::Error,
            Hop::Owned => {
                // The memory is a sequence, whatever its length.
                return match ty {
                    Ty::OwnPtr { inner, .. } | Ty::Ptr { inner, .. } => {
                        (Ty::Slice { mutable: true, elem: inner }, true)
                    }
                    _ => given.unwrap_or((Ty::Error, false)),
                };
            }
            Hop::Inline | Hop::Key(..) | Hop::Under(_) | Hop::Within(_) => {
                return given.unwrap_or((Ty::Error, false));
            }
        };
        match types::step_type(self.table, &ty, memory, &step) {
            Ok((t, m)) if !matches!(t, Ty::Error) => (t, m),
            _ => given.unwrap_or((Ty::Error, false)),
        }
    }

    /// Whether field `name` of what is at `p` is plain bytes a tie names, `tie @text = m_store`.
    fn is_text_like(&self, p: Place, name: &str) -> bool {
        let Ty::Named { sym, args } = self.ty(p) else { return false };
        let named = |s: &dz_check::TieSig| {
            s.name.is_some() && s.paths.iter().any(|t| t.root.name == name && t.steps.is_empty())
        };
        if !dz_check::ties::tie_decls(self.table, sym).iter().any(|t| named(t)) {
            return false;
        }
        let Some(s) = self.table.struct_sig(sym) else { return false };
        let Some(at) = s.fields.iter().position(|f| f.name == name) else { return false };
        let tys = self.table.field_types(sym, &args, &s.fields);
        tys.get(at).is_some_and(plain_bytes)
    }

    /// A step of a lowered path that is not one through a reference.
    pub fn hop_of(&self, step: &Step) -> Hop {
        match step {
            Step::Field(n) => Hop::Field(n.clone()),
            Step::Overlaid(n) => Hop::Overlaid(n.clone()),
            Step::AnyField(_) => Hop::AnyField,
            Step::Part(i) => Hop::Part(*i),
            Step::Parts(a, b) => Hop::Parts(*a, *b),
            Step::AnyPart => Hop::AnyPart,
            Step::Element(e) => Hop::Element(*e),
            Step::Range => Hop::Range,
            Step::Payload(i) => Hop::Payload(*i),
            Step::Some => Hop::Some,
            Step::Ok => Hop::Ok,
            Step::Error => Hop::Error,
            Step::Owned => Hop::Owned,
            Step::Deref | Step::Raw | Step::Unknown => Hop::Under(0),
        }
    }

    /// Somewhere under `p`, in its own bytes where `within`: the place that the instruction at
    /// `site` gives in part `part` of its result.
    pub fn somewhere(
        &self,
        p: Place,
        site: Site,
        part: u32,
        within: bool,
        ty: &Ty,
        memory: bool,
    ) -> Place {
        // Of what is itself no one knows where under a place, that place is all that is said.
        let p = match self.parent(p) {
            Some((base, hop)) if hop.is_unknown() => base,
            _ => p,
        };
        let key = (site, part, p);
        let known = self.unknown.borrow().get(&key).copied();
        let n = known.unwrap_or_else(|| {
            let mut given = self.given.borrow_mut();
            given.push(site);
            let n = given.len() as u32 - 1;
            self.unknown.borrow_mut().insert(key, n);
            n
        });
        let hop = if within { Hop::Within(n) } else { Hop::Under(n) };
        self.child(p, hop, Some((ty, memory)))
    }

    /// Each slot that is somewhere under `p` and no one knows where, one for each type.
    pub fn slots_somewhere(&self, p: Place) -> Vec<Place> {
        self.unnamed.borrow().get(&(p, Hop::Under(0))).cloned().unwrap_or_default()
    }

    /// Whether the instruction at `site` gave any number, and whether it gave `n`.
    pub fn gives(&self, site: Site) -> bool {
        self.given.borrow().contains(&site)
    }

    pub fn is_of(&self, n: u32, site: Site) -> bool {
        self.given.borrow()[n as usize] == site
    }

    /// `p` with each step mapped by `f`; the steps are taken again where one changes.
    pub fn map(&self, p: Place, f: &dyn Fn(&Hop) -> Option<Hop>) -> Place {
        let Some((up, hop)) = self.parent(p) else { return p };
        let new_up = self.map(up, f);
        let new_hop = f(&hop);
        if new_up == up && new_hop.is_none() {
            return p;
        }
        let (ty, memory) = (self.ty(p), self.memory(p));
        self.child(new_up, new_hop.unwrap_or(hop), Some((&ty, memory)))
    }

    /// The slot that keeps what is kept at `p`: elements share one, and so do the places a
    /// number stands for.
    pub fn slot(&self, p: Place) -> Place {
        self.map(p, &|h| match h {
            Hop::Element(Element::Any) => None,
            Hop::Element(_) | Hop::Range => Some(Hop::Element(Element::Any)),
            Hop::Under(0) => None,
            Hop::Under(_) | Hop::Within(_) => Some(Hop::Under(0)),
            _ => None,
        })
    }

    /// Whether `p` is one place, whichever way the body went: a write of it leaves nothing of
    /// what it held.
    pub fn is_one(&self, p: Place) -> bool {
        self.path(p).1.iter().all(|h| match h {
            Hop::Field(_) | Hop::Part(_) | Hop::Some | Hop::Payload(_) | Hop::Ok => true,
            Hop::Overlaid(_)
            | Hop::AnyField
            | Hop::Parts(..)
            | Hop::AnyPart
            | Hop::Element(_)
            | Hop::Key(..)
            | Hop::Range
            | Hop::Error
            | Hop::Owned
            | Hop::Inline
            | Hop::Under(_)
            | Hop::Within(_) => false,
        })
    }

    /// `p` as a person reads it.
    pub fn show(&self, p: Place) -> String {
        let (root, hops) = self.path(p);
        let mut out = match root {
            Root::Name(n) => self.name_text(n),
            Root::Shared(n) => format!("(Rc {n})*"),
            Root::Static(s) => self.res.symbol(s).name.clone(),
            Root::Caller(s) => format!("({})*", self.show(s)),
            Root::Declared(_) => "declared".into(),
            Root::Forever => "forever".into(),
            Root::Vouched => "vouched".into(),
            Root::Lost => "lost".into(),
        };
        for h in hops {
            match h {
                Hop::Field(n) | Hop::Overlaid(n) => out += &format!(".{n}"),
                Hop::AnyField => out += ".?",
                Hop::Part(i) => out += &format!(".{i}"),
                Hop::Parts(..) | Hop::AnyPart => out += "._",
                Hop::Element(Element::Literal(v)) => out += &format!("[{v}]"),
                Hop::Element(Element::Name { name, plus }) => {
                    out += &format!("[{}+{plus}]", self.name_text(name));
                }
                Hop::Element(Element::Any) => out += "[_]",
                Hop::Key(k, _) => out += &format!("[type {k}]"),
                Hop::Range => out += "[..]",
                Hop::Payload(i) => out += &format!("<{i}>"),
                Hop::Some => out += "<some>",
                Hop::Ok => out += "<ok>",
                Hop::Error => out += "<error>",
                Hop::Owned => out += "^",
                Hop::Inline => out += "~",
                Hop::Under(n) => out += &format!("/?{n}"),
                Hop::Within(n) => out += &format!("/.{n}"),
            }
        }
        out
    }

    fn name_text(&self, n: NameId) -> String {
        format!("%{}", n.0)
    }
}

/// Numbers, or an array of them.
pub fn plain_bytes(ty: &Ty) -> bool {
    match ty {
        Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => true,
        Ty::Array { elem, .. } => plain_bytes(elem),
        _ => false,
    }
}
