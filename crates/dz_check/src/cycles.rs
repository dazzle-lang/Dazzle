//! A value that needs itself before it can be made (spec §7.1, T-0843): `const A: i32 = B` with
//! `const B: i32 = A`, and a parameter's or a field's default that asks for that same default.
//!
//! Each of them is worked out where it is used, by a function of its own in the generated C, so a
//! circle of them called itself until the stack ran out. It is asked of the checked bodies, where
//! what each name means and what a call leaves out are known. What a function's body does is not
//! followed: whether it ends is the program's to say, as for any recursion.

use std::collections::HashSet;

use dz_diag::{codes, Diagnostic};
use dz_hir::walk::{block_exprs, subtree};
use dz_hir::{Body, BodyOwner, Callee, ExprId, ExprKind};

use crate::{lift, Ctx, ItemSig};

/// A value worked out where it is used: a constant, a field's default, or, with the parameter it
/// is of, a parameter's default.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Value {
    owner: BodyOwner,
    param: Option<usize>,
}

impl Value {
    fn of(owner: BodyOwner) -> Value {
        Value { owner, param: None }
    }
}

/// A value on the way, what it needs, and how many of those have been followed.
struct Step {
    value: Value,
    needs: Vec<Value>,
    next: usize,
}

impl Ctx<'_> {
    /// Reports each circle among the values of the bodies from the `from`th on.
    pub(crate) fn check_value_cycles(&mut self, from: usize) {
        let mut starts = Vec::new();
        for (_, body) in self.hir.bodies().skip(from) {
            if lift::is_value(&body.owner) && !lift::is_lifted(&body.owner) {
                starts.push(Value::of(body.owner.clone()));
            }
            for (i, d) in body.param_defaults.iter().enumerate() {
                if d.is_some() {
                    starts.push(Value { owner: body.owner.clone(), param: Some(i) });
                }
            }
        }
        let mut done: HashSet<Value> = HashSet::new();
        for start in starts {
            if done.contains(&start) {
                continue;
            }
            let mut path = vec![self.step(start)];
            while let Some(top) = path.last_mut() {
                let Some(need) = top.needs.get(top.next).cloned() else {
                    done.insert(path.pop().expect("a step was there").value);
                    continue;
                };
                top.next += 1;
                if done.contains(&need) {
                    continue;
                }
                match path.iter().position(|s| s.value == need) {
                    Some(at) => {
                        let circle: Vec<Value> =
                            path[at..].iter().map(|s| s.value.clone()).collect();
                        self.report_cycle(&circle);
                        // One circle, one error, whichever of its values is reached next.
                        done.extend(circle);
                    }
                    None => path.push(self.step(need)),
                }
            }
        }
    }

    fn step(&self, value: Value) -> Step {
        let needs = self.needs(&value);
        Step { value, needs, next: 0 }
    }

    fn root(&self, value: &Value) -> Option<(&Body, Vec<ExprId>)> {
        let body = self.hir.find(&value.owner)?;
        let exprs = match value.param {
            Some(i) => subtree(body, body.param_defaults.get(i).copied().flatten()?),
            None => block_exprs(body, body.root),
        };
        Some((body, exprs))
    }

    /// The values that working `value` out works out too.
    fn needs(&self, value: &Value) -> Vec<Value> {
        let Some((body, exprs)) = self.root(value) else { return Vec::new() };
        let mut out = Vec::new();
        for e in exprs {
            match &body.expr(e).kind {
                ExprKind::Const(sym) => out.push(Value::of(BodyOwner::Const(*sym))),
                ExprKind::AssocConst { owner, name } => {
                    out.push(Value::of(BodyOwner::AssocConst {
                        owner: *owner,
                        name: name.clone(),
                    }));
                }
                ExprKind::StructLit { ty, fields } => {
                    let left = fields.iter().enumerate().filter(|(_, f)| f.is_none());
                    out.extend(left.map(|(index, _)| {
                        // An inherited field's default is its base's, at the same place there.
                        let at = self.table.struct_sig(*ty).and_then(|s| s.fields.get(index));
                        let owner = at.and_then(|f| f.declared_in).unwrap_or(*ty);
                        Value::of(BodyOwner::FieldDefault { owner, index })
                    }));
                }
                ExprKind::UnionVariant { owner, index: variant, payload, .. } => {
                    let left = payload.iter().enumerate().filter(|(_, f)| f.is_none());
                    out.extend(left.map(|(index, _)| {
                        Value::of(BodyOwner::PayloadDefault {
                            owner: *owner,
                            variant: *variant,
                            index,
                        })
                    }));
                }
                ExprKind::Call { callee, args } => {
                    out.extend(self.left_out(body, callee, args));
                }
                _ => {}
            }
        }
        out
    }

    /// The defaults a call takes: those of the parameters it gives nothing for.
    fn left_out(&self, caller: &Body, callee: &Callee, args: &[ExprId]) -> Vec<Value> {
        let owner = match callee {
            Callee::Fn { sym, .. } => BodyOwner::Fn(*sym),
            Callee::Method { owner, name, .. }
            | Callee::BaseMethod { owner, name, .. }
            | Callee::Assoc { owner, name, .. }
            | Callee::TraitFn { trait_sym: owner, name, .. } => {
                let method = BodyOwner::Method { owner: *owner, name: name.clone() };
                if self.hir.find(&method).is_some() {
                    method
                } else {
                    BodyOwner::TraitDefaults { owner: *owner, name: name.clone() }
                }
            }
            Callee::Ctor { owner, index } => BodyOwner::Ctor { owner: *owner, index: *index },
            Callee::Value(_) => return Vec::new(),
        };
        let Some(body) = self.hir.find(&owner) else { return Vec::new() };
        let taken = |i: usize| match args.get(i) {
            Some(a) => matches!(caller.expr(*a).kind, ExprKind::DefaultArg(_)),
            None => true,
        };
        (0..body.param_defaults.len())
            .filter(|i| body.param_defaults[*i].is_some() && taken(*i))
            .map(|i| Value { owner: owner.clone(), param: Some(i) })
            .collect()
    }

    fn report_cycle(&mut self, circle: &[Value]) {
        let shown: Vec<String> = circle.iter().filter_map(|v| self.value_name(v)).collect();
        let Some(first) = shown.first().cloned() else { return };
        let Some((body, at)) = self.root(&circle[0]).map(|(body, _)| {
            let at = circle[0].param.and_then(|i| body.param_defaults[i]);
            (body, at.map_or(body.span, |e| body.expr(e).span))
        }) else {
            return;
        };
        let file = body.file;
        // A constant refused for its value already is one mistake, not two (invariant 6).
        let told = self.diags.iter().any(|d| {
            d.primary_span().is_some_and(|(f, s)| f == file && s.start < at.end && at.start < s.end)
        });
        if told {
            return;
        }
        let help = match &shown[1..] {
            [] => "working it out never ends: give it a value of its own (spec §7.1)".to_owned(),
            others => format!(
                "{first} needs {}, which needs {first}: working one out never ends, so give one \
                 of them a value of its own (spec §7.1)",
                others.join(", which needs ")
            ),
        };
        self.diags.push(
            Diagnostic::error(codes::VALUE_NEEDS_ITSELF, format!("{first} needs itself"))
                .at(file, at, "never has a value")
                .with_help(help),
        );
    }

    /// What a message calls `value`, or `None` for one the compiler made.
    fn value_name(&self, value: &Value) -> Option<String> {
        let name = |s: &dz_resolve::SymbolId| self.res.symbol(*s).name.clone();
        let of = |body: &BodyOwner| match body {
            BodyOwner::Fn(sym) => name(sym),
            BodyOwner::Method { owner, name: n } | BodyOwner::TraitDefaults { owner, name: n } => {
                format!("{}::{n}", name(owner))
            }
            BodyOwner::Ctor { owner, .. } => format!("{}'s constructor", name(owner)),
            _ => "it".to_owned(),
        };
        if let Some(i) = value.param {
            let body = self.hir.find(&value.owner)?;
            let first = body.params.len().saturating_sub(body.param_defaults.len());
            let param = body.params.get(first + i).map(|p| body.local(*p).name.clone())?;
            return Some(format!("the default of `{param}` in `{}`", of(&value.owner)));
        }
        Some(match &value.owner {
            BodyOwner::Const(sym) => format!("`{}`", name(sym)),
            BodyOwner::AssocConst { name: n, .. } if lift::is_lifted_name(n) => return None,
            BodyOwner::AssocConst { owner, name: n } => format!("`{}::{n}`", name(owner)),
            BodyOwner::FieldDefault { owner, index } => {
                let field = self.table.struct_sig(*owner)?.fields.get(*index)?;
                format!("the default of `{}::{}`", name(owner), field.name)
            }
            BodyOwner::PayloadDefault { owner, variant, index } => {
                let Some(ItemSig::Union { variants, .. }) = self.table.get(*owner) else {
                    return None;
                };
                let v = variants.get(*variant)?;
                format!(
                    "the default of `{}::{}::{}`",
                    name(owner),
                    v.name,
                    v.fields.get(*index)?.name
                )
            }
            _ => return None,
        })
    }
}
