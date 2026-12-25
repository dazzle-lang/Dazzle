//! Constants whose value the types need.

use super::*;

/// What `i32::MAX` and `i32::MIN` are, the largest and the smallest value of an integer type
/// (spec §5.1, D-0230): `isize`'s and `usize`'s are the target's. `None` for another name.
pub(crate) fn int_limit(i: IntTy, name: &str, pointer_bits: u32) -> Option<i128> {
    let (min, max) = i.range(pointer_bits);
    match name {
        "MIN" => Some(min),
        "MAX" => Some(max),
        _ => None,
    }
}

impl<'a> Ctx<'a> {
    /// Fold an integer constant expression: literals, unary `-`, the arithmetic and bitwise
    /// operators, and the names of other constants — what an array length needs. `None`
    /// for anything else, for an overflow or a division by zero, and for a cycle between
    /// constants.
    pub(crate) fn const_int(&self, e: &Expr) -> Option<i128> {
        self.fold_int(e, self.module, self.file, 0)
    }

    /// The value of the integer constant `sym`, folded where it is declared.
    pub(crate) fn const_value(&self, sym: SymbolId) -> Option<i128> {
        let (decl, module, file) = self.consts.get(&sym)?;
        self.fold_int(&decl.value, *module, *file, 0)
    }

    fn fold_int(&self, e: &Expr, module: ModuleId, file: FileId, depth: u32) -> Option<i128> {
        // Deep enough for any honest chain of constants; a cycle hits it and yields None.
        if depth > 64 {
            return None;
        }
        let fold = |x: &Expr| self.fold_int(x, module, file, depth + 1);
        match &e.kind {
            ExprKind::Int(text) => parse_int_literal(text),
            ExprKind::Unary { op: UnaryOp::Neg, operand } => fold(operand)?.checked_neg(),
            ExprKind::Binary { op, lhs, rhs } => {
                let (a, b) = (fold(lhs)?, fold(rhs)?);
                match op {
                    BinaryOp::Add => a.checked_add(b),
                    BinaryOp::Sub => a.checked_sub(b),
                    BinaryOp::Mul => a.checked_mul(b),
                    BinaryOp::Div => a.checked_div(b),
                    BinaryOp::Rem => a.checked_rem(b),
                    BinaryOp::Shl => u32::try_from(b).ok().and_then(|s| a.checked_shl(s)),
                    BinaryOp::Shr => u32::try_from(b).ok().and_then(|s| a.checked_shr(s)),
                    BinaryOp::BitAnd => Some(a & b),
                    BinaryOp::BitOr => Some(a | b),
                    BinaryOp::BitXor => Some(a ^ b),
                    _ => None,
                }
            }
            ExprKind::Path(p) => {
                if let Some((_, v)) = self.limit_named(p, module, file) {
                    return Some(v);
                }
                if let Some(v) = self.foreign_const(p, module, file) {
                    return self.table.foreign_ints.get(&v).copied();
                }
                let sym = self.const_symbol(p, module, file)?;
                let (decl, m, f) = self.consts.get(&sym)?;
                self.fold_int(&decl.value, *m, *f, depth + 1)
            }
            _ => None,
        }
    }

    /// The integer type and the value that `i32::MAX` or `u8::MIN` names (spec §5.1, D-0230).
    /// No declaration takes a built-in type's name, so where it is written does not matter; a
    /// header's name for one, `c::GLint::MAX`, is found from the file (D-0239).
    fn limit_named(&self, p: &Path, module: ModuleId, file: FileId) -> Option<(IntTy, i128)> {
        let (limit, ty) = p.segments.split_last()?;
        let named = match ty {
            [ty] => IntTy::from_name(&ty.name.name),
            _ => None,
        };
        let i = named.or_else(|| {
            let names: Vec<&str> = ty.iter().map(|s| s.name.name.as_str()).collect();
            let (sym, used) = self.res.path_item(module, file, &names)?;
            match self.table.get(sym)? {
                ItemSig::TypeAlias(Ty::Int(i)) if used == names.len() => Some(*i),
                _ => None,
            }
        })?;
        Some((i, int_limit(i, &limit.name.name, self.ws.target.pointer_bits())?))
    }

    /// The constant a path names, resolved from the file the path was written in.
    fn const_symbol(&self, p: &Path, module: ModuleId, file: FileId) -> Option<SymbolId> {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (sym, used) = self.res.path_item(module, file, &names)?;
        if used != names.len() {
            return None;
        }
        self.consts.contains_key(&sym).then_some(sym)
    }

    /// The imported constant with no type of its own a path names, as [`Self::const_symbol`]
    /// finds one of Dazzle's: an integer macro or an enumerator, or a float macro (§15.2).
    fn foreign_const(&self, p: &Path, module: ModuleId, file: FileId) -> Option<SymbolId> {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (sym, used) = self.res.path_item(module, file, &names)?;
        let untyped = |t: &Ty| t.is_untyped_literal();
        let named = used == names.len()
            && !self.consts.contains_key(&sym)
            && matches!(self.table.get(sym), Some(ItemSig::Const(t)) if untyped(t));
        named.then_some(sym)
    }

    /// The type of an un-annotated constant's value (spec §2.5): what its literals, its casts
    /// and the constants it names make it, or an error where those do not say. An untyped literal stays untyped here so that `4 * N`
    /// with a `u8` `N` is a `u8`, and is defaulted only at the very end.
    pub(super) fn const_value_type(
        &mut self,
        e: &Expr,
        module: ModuleId,
        file: FileId,
        depth: u32,
    ) -> Ty {
        if depth > 64 {
            return Ty::Error;
        }
        match &e.kind {
            ExprKind::Int(text) => literal_suffix_type(text).unwrap_or(Ty::IntLit),
            ExprKind::Float(text) => literal_suffix_type(text).unwrap_or(Ty::FloatLit),
            ExprKind::Str(_) | ExprKind::RawStr(_) => Ty::Str,
            ExprKind::Char(_) => Ty::Char,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Unary { op: UnaryOp::Neg, operand } => {
                self.const_value_type(operand, module, file, depth + 1)
            }
            ExprKind::Unary { op: UnaryOp::BitNot, operand } => {
                self.const_value_type(operand, module, file, depth + 1)
            }
            ExprKind::Unary { op: UnaryOp::Not, .. } => Ty::Bool,
            // `5 as i64` says its type itself, read where it is written (T-0840).
            ExprKind::Cast { ty, .. } => self.lower_type_in(ty, module, file),
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Gt
                | BinaryOp::Le
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Or => Ty::Bool,
                _ => {
                    let a = self.const_value_type(lhs, module, file, depth + 1);
                    let b = self.const_value_type(rhs, module, file, depth + 1);
                    ty::join(&a, &b).unwrap_or(Ty::Error)
                }
            },
            ExprKind::Path(p) => {
                if let Some((i, _)) = self.limit_named(p, module, file) {
                    return Ty::Int(i);
                }
                if let Some(sym) = self.foreign_const(p, module, file) {
                    let Some(ItemSig::Const(t)) = self.table.get(sym) else { return Ty::Error };
                    return t.clone();
                }
                let Some(sym) = self.const_symbol(p, module, file) else { return Ty::Error };
                let Some((decl, m, f)) = self.consts.get(&sym).cloned() else {
                    return Ty::Error;
                };
                match &decl.ty {
                    // An annotated constant is its annotation, lowered where it was written.
                    Some(t) => self.lower_type_in(t, m, f),
                    None => self.const_value_type(&decl.value, m, f, depth + 1),
                }
            }
            _ => Ty::Error,
        }
    }
}
