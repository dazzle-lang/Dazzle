//! Which structs of a header TCC hands to functions otherwise than x86-64 Linux says (T-1612).
//!
//! The system's rules take a struct of 16 bytes or less eight bytes at a time: a half with only
//! floats in it goes in a float's register, any other in an integer's, and one with a field off its
//! alignment goes in memory whole. TCC decides once for the whole struct, integers where there is
//! one or an array of anything, and does not look at the alignment (`classify_x86_64_arg` in its
//! `x86_64-gen.c`). Between functions it compiled itself that is no matter.
//! A library another compiler built reads its arguments where they are not.

use crate::{CType, DeclKind, Header};

/// A number or a pointer in a struct.
struct Scalar {
    at: u64,
    size: u64,
    float: bool,
    /// An element of an array.
    element: bool,
}

impl Header {
    /// The first function here that takes or gives such a struct, itself or by a function it is
    /// handed, and the struct: `("lib_find", "Found")`.
    pub fn passed_otherwise_by_tcc(&self) -> Option<(&str, &str)> {
        self.decls.iter().find_map(|d| {
            let of = match &d.kind {
                DeclKind::Fn { params, ret, .. } => {
                    let params = params.iter().map(|p| &p.ty);
                    params.chain([ret]).find_map(|t| self.by_value(t, true))
                }
                // What a library calls through one is as wrong as what it is called with.
                DeclKind::Struct { fields, .. } => {
                    fields.iter().find_map(|f| self.by_value(&f.ty, false))
                }
                DeclKind::TypeName { ty } | DeclKind::Static { ty } => self.by_value(ty, false),
                _ => None,
            };
            of.map(|s| (&*d.name, s))
        })
    }

    /// The struct that is passed otherwise where `t` is a parameter, `passed`, or only in the
    /// functions `t` is a pointer to.
    fn by_value<'a>(&'a self, t: &'a CType, passed: bool) -> Option<&'a str> {
        match t {
            CType::Fn { params, ret } => {
                params.iter().chain([&**ret]).find_map(|t| self.by_value(t, true))
            }
            CType::Ptr { pointee: t, .. } | CType::Array { elem: t, .. } => self.by_value(t, false),
            CType::Named(name) if passed => {
                let cpp = self.behind(name);
                let mut scalars = Vec::new();
                let size = self.layouts.get(cpp)?.size;
                if size > 16 {
                    return None;
                }
                self.scalars(cpp, 0, &mut scalars);
                let integers = scalars.iter().any(|s| !s.float || s.element);
                let floats = |n: u64| {
                    let mut half = scalars.iter().filter(|s| s.at / 8 == n).peekable();
                    half.peek().is_some() && half.all(|s| s.float)
                };
                let differ = integers && (floats(0) || floats(1));
                let off = scalars.iter().any(|s| s.size > 0 && s.at % s.size != 0);
                (differ || off).then(|| name.rsplit("::").next().unwrap_or(name))
            }
            _ => None,
        }
    }

    /// What the type `name` is another name of, or itself.
    fn behind<'a>(&'a self, name: &'a str) -> &'a str {
        let target = |of: &str| {
            self.decls.iter().find_map(|d| match &d.kind {
                DeclKind::Alias { target } if d.cpp == of && target != of => Some(&**target),
                _ => None,
            })
        };
        std::iter::successors(Some(name), |of| target(of)).take(8).last().unwrap_or(name)
    }

    /// Everything in the struct `cpp`, which starts at `at`.
    fn scalars(&self, cpp: &str, at: u64, out: &mut Vec<Scalar>) {
        let Some(layout) = self.layouts.get(cpp) else { return };
        let Some(d) = self.decls.iter().find(|d| d.cpp == cpp) else { return };
        let DeclKind::Struct { fields, .. } = &d.kind else { return };
        for f in fields {
            let name = f.c_name.as_ref().unwrap_or(&f.name);
            let Some(place) = layout.fields.iter().find(|l| l.name == *name) else { continue };
            let from = at + place.offset_bits / 8;
            if f.bitfield {
                // An integer's, and never off an alignment of its own.
                out.push(Scalar { at: from, size: 0, float: false, element: false });
                continue;
            }
            self.scalars_of(&f.ty, from, place.size, out);
        }
    }

    fn scalars_of(&self, t: &CType, at: u64, size: u64, out: &mut Vec<Scalar>) {
        match t {
            CType::Array { len, elem } => {
                let each = size.checked_div(*len).unwrap_or(0);
                // The struct is of 16 bytes at most, so more elements are of none.
                let first = out.len();
                for i in 0..(*len).min(16) {
                    self.scalars_of(elem, at + i * each, each, out);
                }
                out[first..].iter_mut().for_each(|s| s.element = true);
            }
            CType::Named(name) if self.layouts.contains_key(self.behind(name)) => {
                self.scalars(self.behind(name), at, out);
            }
            _ => out.push(Scalar {
                at,
                size,
                float: matches!(t, CType::Float { .. }),
                element: false,
            }),
        }
    }
}
