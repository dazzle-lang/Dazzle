//! Every declaration's signature by its symbol, with the inheritance read off them backwards.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use dz_hir::ty::Ty;
use dz_resolve::SymbolId;

use crate::ItemSig;

/// The map, and which structs inherit which.
///
/// `derived_from` is asked of every `virtual` struct each time `Send` or `Share` is (spec
/// §22.2), which the ties check asks for nearly every type it looks at. Answering by reading
/// every signature in the program made that 60% of `dz check` on a program with one abstract
/// base. The index is built when first asked and dropped by any change, and the map is
/// private so that a change cannot go round it.
#[derive(Clone, Default)]
pub(crate) struct Sigs {
    map: HashMap<SymbolId, ItemSig, BuildHasherDefault<SymbolHasher>>,
    derived: OnceLock<HashMap<SymbolId, Vec<SymbolId>>>,
}

/// A symbol is a small number of the compiler's own, asked for at nearly every step, so the
/// map needs no hash that resists chosen keys.
#[derive(Default)]
pub(crate) struct SymbolHasher(u64);

impl Hasher for SymbolHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u32(u32::from(*b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        // The multiplier spreads the number over the high bits, which the map reads too.
        self.0 = (self.0.rotate_left(5) ^ u64::from(n)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Sigs {
    pub fn get(&self, id: &SymbolId) -> Option<&ItemSig> {
        self.map.get(id)
    }

    pub fn get_mut(&mut self, id: &SymbolId) -> Option<&mut ItemSig> {
        self.derived.take();
        self.map.get_mut(id)
    }

    pub fn insert(&mut self, id: SymbolId, sig: ItemSig) {
        self.derived.take();
        self.map.insert(id, sig);
    }

    pub fn iter(&self) -> impl Iterator<Item = (&SymbolId, &ItemSig)> {
        self.map.iter()
    }

    /// Every struct that inherits `base`, directly or through others, in one order however
    /// the table hashes, so an error names the same struct each time.
    pub fn derived(&self, base: SymbolId) -> &[SymbolId] {
        self.derived.get_or_init(|| self.index()).get(&base).map_or(&[], Vec::as_slice)
    }

    fn base_of(&self, sym: SymbolId) -> Option<SymbolId> {
        match self.map.get(&sym)? {
            ItemSig::Struct(s) | ItemSig::Trait(s) => s.base,
            _ => None,
        }
    }

    fn index(&self) -> HashMap<SymbolId, Vec<SymbolId>> {
        let mut out: HashMap<SymbolId, Vec<SymbolId>> = HashMap::new();
        for &d in self.map.keys() {
            // Up the chain, stopping at a cycle, which is reported elsewhere.
            let mut seen = vec![d];
            let mut at = self.base_of(d);
            while let Some(b) = at {
                if seen.contains(&b) {
                    break;
                }
                seen.push(b);
                out.entry(b).or_default().push(d);
                at = self.base_of(b);
            }
        }
        for list in out.values_mut() {
            list.sort_by_cached_key(|d| format!("{d:?}"));
        }
        out
    }
}

/// What `[*]` names in each struct or union asked about ([`crate::ties::elements_in`]),
/// once the table is complete.
///
/// The ties check asks this for every path it normalises, and each answer runs every
/// implementation of the type and their bounds. It is kept only after [`Self::freeze`],
/// which the checker calls on the table it hands on: one still being built answers
/// differently as declarations arrive. A clone starts empty and unfrozen, since what it is
/// cloned for is to have more added.
#[derive(Default)]
pub(crate) struct ElementsCache {
    frozen: bool,
    known: Mutex<HashMap<SymbolId, Vec<Known>>>,
}

/// One instance's type arguments, and its answer.
type Known = (Vec<Ty>, Option<Option<Ty>>);

impl Clone for ElementsCache {
    fn clone(&self) -> Self {
        ElementsCache::default()
    }
}

impl ElementsCache {
    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    /// The answer for `sym<args>`, from `find` the first time.
    pub fn get_or(
        &self,
        sym: SymbolId,
        args: &[Ty],
        find: impl FnOnce() -> Option<Option<Ty>>,
    ) -> Option<Option<Ty>> {
        if !self.frozen {
            return find();
        }
        // Not held while finding, which may ask again.
        let lock = || self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, answer)) = lock().get(&sym).and_then(|l| l.iter().find(|(a, _)| a == args))
        {
            return answer.clone();
        }
        let answer = find();
        lock().entry(sym).or_default().push((args.to_vec(), answer.clone()));
        answer
    }
}

/// What a later phase works out from the finished table and keeps for as long as there is the
/// table, one value of each type asked for ([`crate::TypeTable::kept`]). Each thread has values of
/// its own, so the threads that share a table wait for none of the others. Empty again in a clone,
/// which is cloned to have more added.
#[derive(Default)]
pub(crate) struct Kept {
    /// What says which table a value is of, once it is finished, and that there still is one.
    table: Option<Arc<()>>,
}

/// What this thread keeps of one table.
type OfTable = (Weak<()>, HashMap<TypeId, Rc<dyn Any>>);

thread_local! {
    /// The table asked about last is the last.
    static KEPT: RefCell<Vec<OfTable>> = const { RefCell::new(Vec::new()) };
}

impl Clone for Kept {
    fn clone(&self) -> Self {
        Kept::default()
    }
}

impl Kept {
    pub fn freeze(&mut self) {
        self.table = Some(Arc::new(()));
    }

    pub fn get<T: Any + Default>(&self) -> Option<Rc<T>> {
        let table = self.table.as_ref()?;
        let is_it = |of: &OfTable| std::ptr::eq(of.0.as_ptr(), Arc::as_ptr(table));
        KEPT.with_borrow_mut(|kept| {
            if !kept.last().is_some_and(is_it) {
                // Those of tables there are no more go.
                kept.retain(|of| of.0.strong_count() > 0);
                match kept.iter().position(is_it) {
                    Some(at) => {
                        let of = kept.remove(at);
                        kept.push(of);
                    }
                    None => kept.push((Arc::downgrade(table), HashMap::new())),
                }
            }
            let values = &mut kept.last_mut().expect("it was put there").1;
            let value = values.entry(TypeId::of::<T>()).or_insert_with(|| Rc::new(T::default()));
            value.clone().downcast().ok()
        })
    }
}

/// What `TypeTable::once_of` was asked of each named type, by its type arguments, and the answers.
/// `Ty` has no hash, so a symbol's instances are a short list.
#[derive(Default)]
pub(crate) struct Answers<const ASKED: u8>(pub(crate) RefCell<HashMap<SymbolId, Vec<Answer>>>);

/// What each projection was found to stand for (`TypeTable::project`), by its trait.
#[derive(Default)]
pub(crate) struct Projected(pub(crate) RefCell<HashMap<SymbolId, Vec<(dz_hir::ty::Proj, Ty)>>>);

/// One instance's type arguments, and what was said of it.
pub(crate) type Answer = (Vec<Ty>, bool);

/// The questions, one [`Answers`] each.
pub(crate) mod asked {
    pub const HOLDS_VIEW: u8 = 0;
    /// The same, a type parameter counted as one.
    pub const MAY_HOLD_VIEW: u8 = 1;
    pub const HOLDS_MUTABLE_VIEW: u8 = 2;
    pub const HOLDS_VIEW_FN: u8 = 3;
}
