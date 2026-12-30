//! `Reload` and what an `Rc` shares (spec §17.6, T-1582). New code runs each value's `reload` from
//! what holds the value, one after another, so one that ended what holds it would go on in memory
//! that is freed. A static's is said by no clause (`DZ0415`); what an `Rc` shares is in no signature,
//! and is asked here.

use std::collections::BTreeSet;

use dz_check::TypeTable;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner};
use dz_resolve::Resolution;

use crate::rc_writes::{behind_handle, holds_any, RcWrites};

pub(crate) fn check(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    writes: &RcWrites,
    diags: &mut Diagnostics,
) {
    let BodyOwner::ImplMethod { imp, .. } = &body.owner else { return };
    let of = &table.impls()[*imp as usize];
    if table.prelude_names_of(of.trait_ref.trait_sym) != Some("Reload") {
        return;
    }
    let Some(owner) = of.self_ty.named() else { return };
    let Some(ends) = writes.of_body(&body.owner).and_then(|w| w.ends()) else { return };
    // A value may be held as any type it inherits.
    let as_types: BTreeSet<_> = table.with_bases(owner).into_iter().collect();
    let may_hold = |shared: &Ty| {
        holds_any(table, shared, &as_types)
            || as_types.iter().any(|s| {
                behind_handle(table, res, shared, &Ty::Named { sym: *s, args: Vec::new() })
            })
    };
    let shared = |rc: &Ty| match rc {
        Ty::Named { args, .. } => args.iter().any(may_hold),
        _ => false,
    };
    for rc in ends.filter(|rc| shared(rc)).take(1) {
        let (name, rc) = (&res.symbol(owner).name, dz_check::type_name(res, rc));
        diags.push(
            Diagnostic::error(
                codes::RELOAD_ENDS_HOLDER,
                format!("the `reload` of `{name}` ends what an `{rc}` shares, which may hold it"),
            )
            .at(body.file, body.span, format!("may end the `{name}` it is run for"))
            .with_help(format!(
                "it runs for each value where that is kept, so what keeps it has to stay: leave a \
                 note of what to change in the `{rc}`, and change it in `on tick`, or implement \
                 `Reload` for the type that holds them (spec §17.6)"
            )),
        );
    }
}
