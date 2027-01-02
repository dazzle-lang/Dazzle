//! Stable diagnostic codes.
//!
//! Codes never change meaning once assigned, and never get reused. Tests refer to errors
//! by code rather than by message text, so message wording stays free to improve.
//!
//! | Range | Phase |
//! |-------|-------|
//! | DZ01xx | lexer |
//! | DZ02xx | parser |
//! | DZ03xx | name resolution and visibility |
//! | DZ04xx | ownership and flow analysis |
//! | DZ05xx | type checking |
//! | DZ06xx | macros |
//! | DZ07xx | C++ interop |
//! | DZ08xx | code generation |
//! | DZ09xx | type checking, continued: DZ05xx is full |

// --- DZ01xx: lexer -------------------------------------------------------------

/// The file is UTF-16, or otherwise not valid UTF-8 (spec §2.1).
pub const BAD_ENCODING: &str = "DZ0101";
/// A character that cannot begin any token.
pub const UNEXPECTED_CHARACTER: &str = "DZ0102";
/// A zero-width or otherwise invisible character in the source.
pub const INVISIBLE_CHARACTER: &str = "DZ0103";
/// A string literal that hits a newline or end of file before its closing quote.
pub const UNTERMINATED_STRING: &str = "DZ0104";
/// A `` ` ``-delimited raw string with no closing backtick.
pub const UNTERMINATED_RAW_STRING: &str = "DZ0105";
/// A `/*` block comment with no matching `*/`.
pub const UNTERMINATED_BLOCK_COMMENT: &str = "DZ0106";
/// An escape sequence that is not one of those listed in spec §2.5, or `\x80` and up
/// (T-0759).
pub const UNKNOWN_ESCAPE: &str = "DZ0107";
/// A malformed numeric literal: bad prefix, stray letters, or more than one `.`.
pub const INVALID_NUMBER: &str = "DZ0108";
/// A digit that does not belong to the literal's radix, e.g. `0b102`.
pub const INVALID_DIGIT: &str = "DZ0109";
/// A type suffix that is not one of the integer or float suffixes.
pub const INVALID_SUFFIX: &str = "DZ0110";
/// A character literal that is empty, unterminated, or holds more than one character.
pub const INVALID_CHAR_LITERAL: &str = "DZ0111";
/// A `_` separator at the end of a numeric literal.
pub const TRAILING_UNDERSCORE: &str = "DZ0112";
/// A warning: an identifier not in NFC form, which names compare by exact code points
/// (spec §2.4, T-0631). Its fix writes it in NFC.
pub const IDENT_NOT_NFC: &str = "DZ0113";

// --- DZ02xx: parser ------------------------------------------------------------

/// A specific token was required here and something else was found.
pub const EXPECTED_TOKEN: &str = "DZ0201";
/// Expected the start of a declaration at file or block scope.
pub const EXPECTED_ITEM: &str = "DZ0202";
/// Expected an expression.
pub const EXPECTED_EXPR: &str = "DZ0203";
/// Expected a type.
pub const EXPECTED_TYPE: &str = "DZ0204";
/// `a < b < c` — comparison is non-associative (spec §11.1).
pub const CHAINED_COMPARISON: &str = "DZ0205";
/// A word reserved for future use was used as an identifier (spec §2.7).
pub const RESERVED_KEYWORD: &str = "DZ0206";
/// Expected a binding pattern in a `let` or `for`.
pub const EXPECTED_PATTERN: &str = "DZ0207";
/// A bracket or brace was opened and never closed.
pub const UNCLOSED_DELIMITER: &str = "DZ0208";
/// Assignment is a statement, not an expression (spec §11.1).
pub const ASSIGN_IN_EXPRESSION: &str = "DZ0209";
/// A struct literal in a position where `{` starts a block instead.
pub const AMBIGUOUS_STRUCT_LITERAL: &str = "DZ0210";
/// An `or` after one that has given a value already, `a or 0 or 1` (spec §9.4). The checker
/// reports it: until D-0215 every second `or` was one, and the parser did.
pub const CHAINED_OR: &str = "DZ0211";
/// `break` followed by a value. A loop is a statement and has no result to give, so the
/// language has no such form (spec §10.2, §18.28).
pub const BREAK_WITH_VALUE: &str = "DZ0212";
/// `drop()` or `clone(&self)` written as a member. They are implementations of the `Drop` and
/// `Clone` traits (spec §6.1).
pub const SPECIAL_MEMBER_IS_A_TRAIT: &str = "DZ0213";
/// `mut fn`, removed in r15: the receiver alone says whether a method mutates, so
/// `fn f(&mut self)` is the one spelling (spec §7.3, §18.34).
pub const MUT_FN_REMOVED: &str = "DZ0214";
// DZ0215 was `name!(…)`, removed in r63 when every macro was invoked `#name`. r65 made
// `name!` the spelling of an `expr` macro again, so the code can no longer occur; codes are
// not reused, so the number is retired rather than reassigned. DZ0217 and DZ0610 replace it.
/// Something in a union's body that is neither a variant nor a method (spec §7.5).
pub const BAD_UNION_MEMBER: &str = "DZ0216";
/// An intrinsic in the other spelling: `#println(…)` for `println!(…)`, or `location!()`
/// for `#location` (spec §12.7, §12.9).
pub const INTRINSIC_SPELLING: &str = "DZ0217";
/// `kills` or `in` with no tie path after it, or a path that breaks off: `kills {`,
/// `self@`, `xs[1]` (spec §6.7).
pub const EXPECTED_TIE_PATH: &str = "DZ0218";
/// `in @items` after a field's type: since r84 a struct declares its ties itself, `tie
/// @items = m_data` (spec §6.7).
pub const TIE_ON_FIELD: &str = "DZ0219";
/// A pair of a `sends` clause with no `to`: `sends from[*] to store` names what one input
/// owns, then the input it is handed to (D-0097).
pub const SENDS_NEEDS_TO: &str = "DZ0220";
/// A warning: a method named `drop` in a struct's body. It is a method like any other, and
/// never runs as the value's drop, which is written `impl Drop for T` (spec §6.1, T-0435).
pub const METHOD_NAMED_DROP: &str = "DZ0221";
/// `a & b == c`: a bitwise `&`, `|` or `^^` as a comparison's operand, unparenthesised.
/// Dazzle and C group it differently (spec §11.1, T-0599).
pub const BITWISE_IN_COMPARISON: &str = "DZ0222";
/// `f@(i32)(7)`: §15.3's choice of a C++ overload by its signature, which is not built. The
/// signature is stepped over, so nothing after it is out of step (T-0632).
pub const OVERLOAD_SIGNATURE_NOT_BUILT: &str = "DZ0223";
/// `f(scale = 2)`: an argument passed by name written with `=`, the spelling before r294. It
/// is `scale: 2`, as a struct literal writes a field (spec §7.2, D-0177); the fix writes it.
pub const NAMED_ARG_EQUALS: &str = "DZ0224";
/// Brackets, blocks, types or prefix operators nested past what the compiler reads: every
/// phase walks the tree by calling itself, so its stack is the limit (spec §20, T-0973).
pub const NESTED_TOO_DEEPLY: &str = "DZ0225";

// --- DZ00xx: projects and manifests --------------------------------------------

/// A `dazzle.toml` that could not be read.
pub const MANIFEST_MISSING: &str = "DZ0001";
/// A syntax error inside a `dazzle.toml`.
pub const MANIFEST_SYNTAX: &str = "DZ0002";
/// A required manifest table or key is absent.
pub const MANIFEST_MISSING_FIELD: &str = "DZ0003";
/// A manifest key has the wrong type, or a value outside its allowed set; or a table or key
/// is one a manifest does not have, or is written twice (T-0848).
pub const MANIFEST_BAD_VALUE: &str = "DZ0004";
/// A module's source patterns matched nothing.
pub const MANIFEST_NO_SOURCES: &str = "DZ0005";
/// Modules depend on one another in a cycle (spec §3.2).
pub const MODULE_CYCLE: &str = "DZ0006";
/// A git source that could not be fetched: no `git`, no such repository, version or
/// commit, or the lockfile could not be written (spec §3.2, §15.1).
pub const GIT_FETCH_FAILED: &str = "DZ0007";
/// A git source the editor finds neither pinned nor in the cache: the editor never
/// fetches, and a `dz build` or `dz check` does (spec §3.2).
pub const GIT_NOT_FETCHED: &str = "DZ0008";
/// A `[cpp.instantiate]` key naming a template of C++'s standard library, which does not
/// cross into Dazzle (D-0147, spec §15.4).
pub const INSTANTIATE_STD: &str = "DZ0009";
/// Two modules of one program have the same name (spec §3.2, D-0188).
pub const MODULE_NAME_TAKEN: &str = "DZ0010";
/// A module whose `dazzle` key does not take the version of Dazzle this is (spec §3.1, D-0195).
pub const OTHER_DAZZLE: &str = "DZ0011";
/// A note above the errors of a module written for an older Dazzle than this one, or of a fetched
/// one that does not say which it was written for (spec §3.1, D-0196).
pub const OLDER_MODULE: &str = "DZ0012";
/// A warning where code means something else than it did in the Dazzle its module is for (spec §3.1,
/// D-0196).
pub const OTHER_MEANING: &str = "DZ0013";

// --- DZ03xx: name resolution and visibility ------------------------------------

/// A name that does not resolve to anything.
pub const UNRESOLVED_NAME: &str = "DZ0301";
/// Two declarations with the same name in one module, or two of a type's variants, constants
/// and functions.
pub const DUPLICATE_DEFINITION: &str = "DZ0302";
/// An `import` naming a module that is not a dependency.
pub const UNKNOWN_MODULE: &str = "DZ0303";
/// A name that exists but is not visible from here (spec §4).
pub const PRIVATE_ITEM: &str = "DZ0304";
/// A member that does not exist on the named type or module.
pub const NO_SUCH_MEMBER: &str = "DZ0305";
/// A local binding that shadows another in the same scope (spec §7.1).
pub const SHADOWED_BINDING: &str = "DZ0306";
/// A build flag in an `#if`, a dependency's `flags = [...]` or a `--flag` that no package
/// registers: a flag is declared under `[flags]` or built in (spec §12.10).
pub const UNKNOWN_FLAG: &str = "DZ0309";
/// An `import` that is never used.
pub const UNUSED_IMPORT: &str = "DZ0307";
/// Two imports bringing the same name into scope.
pub const AMBIGUOUS_IMPORT: &str = "DZ0308";
/// A bare name that more than one opened dependency exports (spec §3.2).
pub const AMBIGUOUS_NAME: &str = "DZ0310";
/// A `pub` declaration whose signature names a type from a private dependency (spec §3.2).
pub const PRIVATE_DEPENDENCY_IN_PUBLIC: &str = "DZ0311";
/// `import m` with no alias or list, or `import cpp`: what dazzle.toml now declares
/// (spec §3.2, §15.1).
pub const IMPORT_FORM_REMOVED: &str = "DZ0312";
/// A `[dependencies]` entry nothing in the module names (spec §3.2).
pub const UNUSED_DEPENDENCY: &str = "DZ0313";
/// An attribute the language does not have (spec §12.8).
pub const UNKNOWN_ATTRIBUTE: &str = "DZ0314";
/// A known attribute on a declaration it does not apply to, with arguments it does not take,
/// or written twice (spec §12.8).
pub const MISPLACED_ATTRIBUTE: &str = "DZ0315";
/// An attribute the specification describes that the compiler does not implement yet
/// (spec §12.8).
pub const ATTRIBUTE_NOT_IMPLEMENTED: &str = "DZ0316";
/// An `extern fn` outside the standard library, or inside a body: its body is C++ only the
/// compiler supplies (spec §7.2, 18.65).
pub const EXTERN_OUTSIDE_STD: &str = "DZ0317";
/// A C++ namespace a dependency's `namespaces` names bare whose name the module already
/// uses: a dependency key, a declaration of its own, a `[names]` choice or another
/// namespace named so (spec §15.2).
pub const NAMESPACE_NAME_TAKEN: &str = "DZ0318";
/// A hint: `imgui::ImGui::Begin` where the manifest's `namespaces` names `ImGui` bare, so
/// `ImGui::Begin` says the same. The full path stays valid; `dz fix` drops the key (spec
/// §15.2).
pub const NAMESPACE_WRITTEN_IN_FULL: &str = "DZ0319";
/// `impl World { … }` naming no struct its module declares: another module's type, or one
/// not declared anywhere. Another module adds methods through a trait (spec §7.3, D-0139).
pub const IMPL_BLOCK_OTHER_MODULE: &str = "DZ0320";
/// `impl Shape { … }` naming the module's union or trait: only a struct's and an enum's methods
/// are written outside its body (spec §7.3, §7.4).
pub const IMPL_BLOCK_NOT_A_STRUCT: &str = "DZ0321";
/// A field, tie, constructor, constant, associated type, or `virtual` or `override`
/// method in an `impl World { … }` block, which holds plain methods only (spec §7.3,
/// D-0139).
pub const IMPL_BLOCK_MEMBER: &str = "DZ0322";
/// `impl<U> Grid<U> { … }` for `struct Grid<T>`: the block repeats the struct's type
/// parameters, by name and in order, with no bounds of its own (spec §7.3, D-0139).
pub const IMPL_BLOCK_PARAMETERS: &str = "DZ0323";
/// A line of `parallel { … }` naming what another line's `let` binds: every call starts
/// before any has finished, so a result is there only after the block (spec §22.3, T-0267).
pub const PARALLEL_RESULT_USED: &str = "DZ0324";
/// A declaration a function body may not hold: a `trait`, `static`, `macro` or `extern`
/// function, which are about the module; a visibility, since nothing outside the block can
/// name it; or an `impl` for a type not declared in the same block (D-0172).
pub const LOCAL_DECL_KIND: &str = "DZ0325";
/// A local declaration doing what D-0172 allows and the compiler does not build yet: a local
/// function using a local of the function around it (T-0675), `Self` of the method around,
/// or a local function or `const` using that function's type parameters as well as its own
/// (T-0677).
pub const LOCAL_DECL_NOT_BUILT: &str = "DZ0326";
/// A function under `#[review("…")]` used from another module: what makes it safe is not
/// decided yet, so a program cannot call it until a person has (D-0173).
pub const UNREVIEWED: &str = "DZ0327";
/// The warning, in the module that declares it, that a function awaits review: one for each,
/// so the list is the review still to do (D-0173).
pub const AWAITING_REVIEW: &str = "DZ0328";

// --- DZ04xx: ownership and flow analysis (spec §6) -----------------------------

/// A value read after it was moved out of (spec §6.4).
pub const USE_AFTER_MOVE: &str = "DZ0401";
/// `move` applied to a place the function does not own: behind a `&`, a `^`, or an
/// array element, where the compiler cannot reset the source to its defaults (spec §6.4).
pub const MOVE_OUT_OF_BORROW: &str = "DZ0402";
/// A move-only value used where a copy would be needed (spec §6.3).
pub const IMPLICIT_COPY: &str = "DZ0403";
/// A struct read as a whole after one of its fields was moved out (spec §6.4).
pub const USE_OF_PARTIAL_MOVE: &str = "DZ0404";
/// A function with a return type whose body can reach the end without returning.
pub const MISSING_RETURN: &str = "DZ0405";
/// A warning: a local or parameter nothing reads. A leading `_` in the name says it is
/// unused on purpose.
pub const UNUSED_VARIABLE: &str = "DZ0406";
/// A view — a `str`, `cstr`, slice, reference or pointer — kept by a `let`, an assignment
/// or a `return` from a temporary that owns what it views, which is dropped at the end of
/// the statement: `let c = String::from(name).as_cstr()` (spec §6.5).
pub const VIEW_OF_TEMPORARY: &str = "DZ0407";
/// A second `copy` or `drop` on one struct (spec §6.1).
pub const DUPLICATE_SPECIAL_MEMBER: &str = "DZ0411";
/// A struct with an `own` field and no `drop` (spec §6.5, §18.4).
pub const OWN_FIELD_WITHOUT_DROP: &str = "DZ0412";
/// A reference, pointer or view used after a call, write, move or drop killed the tie it
/// points into: `n` from `counts.get_or_insert(…)`, used after `counts.insert(…)` (spec §6.7).
pub const USE_AFTER_KILL: &str = "DZ0413";
/// A returned reference that points somewhere other than its signature says: `-> ^T in
/// self@items` returning a view of something else (spec §6.7).
pub const RETURN_OUTSIDE_TIE: &str = "DZ0414";
/// A body that kills what its `kills` clause leaves out, at the kill: `xs.push(1)` in a
/// function with no `kills xs@items` (spec §6.7).
pub const KILL_NOT_DECLARED: &str = "DZ0415";
// DZ0416 was a `kills` path the body never kills, and DZ0417 one wider than what the body
// kills. r174 (D-0135) made a clause the most a function may kill, as a trait method's
// already was, so neither can occur; codes are not reused, so the numbers are retired
// rather than reassigned.
/// `p or …` turning a pointer with no tie into a reference outside `unsafe`: a pointer
/// parameter, a field with no tie, a cast or C's (spec 5.2, 6.7).
pub const UNTIED_POINTER_CONVERTED: &str = "DZ0418";
/// A pointer whose tie is unknown returned under one, outside `unsafe`: the caller would
/// trust it as tied (spec 6.7).
pub const UNTIED_POINTER_RETURNED: &str = "DZ0419";
/// A call that kills memory through one argument while another reaches it, pointing at
/// what owns it or naming the same kill: `append_copy(&mut ys, &ys)` (spec 6.7).
pub const ALIASED_KILL: &str = "DZ0420";
/// A body that hands what one input owns to another, or returns it, where its signature
/// does not say so: a caller places what it lends by `sends` and `in x@home`, so a value
/// that went elsewhere could outlive its memory (D-0097).
pub const SEND_NOT_DECLARED: &str = "DZ0421";
/// A `sends` pair, or an owned result's `in x@home`, that the body never does: it would make
/// callers place memory further out than it goes (D-0097).
pub const SEND_NEVER_HAPPENS: &str = "DZ0422";
/// `move(x)`, which the language no longer has: a value that is not plain data moves
/// whenever it is used by value (D-0106). `move` stays a reserved word so old code gets this,
/// with the fix that unwraps it, rather than an unknown name.
pub const MOVE_REMOVED: &str = "DZ0423";
/// Two calls in one `parallel { … }` that reach the same place, one of them writing it:
/// lent as `&mut`, or moved, while the other reads or writes it (spec §22.3).
pub const PARALLEL_CONFLICT: &str = "DZ0424";
/// A body that gives what a parameter reaches to a call in a `parallel` block, or to a
/// function that `lends` it, where its signature has no `lends` for that parameter: a
/// caller would place it where two threads could grow it at once (spec §22.12). `dz fix`
/// writes it.
pub const LENDS_NOT_DECLARED: &str = "DZ0425";
/// A `lends` the body never does: callers would place memory on the heap for nothing (spec
/// §22.12).
pub const LENDS_NEVER_HAPPENS: &str = "DZ0426";
/// A `lends` naming something other than a parameter the function can change: a static, a
/// part of a parameter, `&self`, or a parameter taken by `&` or by value (spec §22.12).
pub const LENDS_WHAT_IT_CANNOT_CHANGE: &str = "DZ0427";
/// A function that `lends` a parameter, stored where the function type does not say so: a
/// caller through the value could not place what it gives (spec §22.12, D-0129).
pub const LENDING_FN_AS_VALUE: &str = "DZ0428";
/// An implementation of a trait method, or an override, that `lends` a parameter the method
/// it implements does not: a call through the trait or the base would not place it on the
/// heap (spec §22.12).
pub const LENDS_NOT_IN_TRAIT: &str = "DZ0429";
/// A pass of a `parallel for` that writes a place from outside the loop, or lends it on as
/// `&mut`: every pass shares it, and they run at the same time (spec §22.3).
pub const PARALLEL_LOOP_WRITES: &str = "DZ0430";
/// A `break` or `return`, or a `continue` to a loop further out, that would leave a pass of a
/// `parallel for`: no pass can stop the others (spec §22.3).
pub const PARALLEL_LOOP_LEAVES: &str = "DZ0431";
/// A `parallel for` over something it cannot split between threads: not a range, an array,
/// a slice, or an iterator that implements `ParallelIterate` (spec §22.3).
pub const PARALLEL_LOOP_SUBJECT: &str = "DZ0432";
/// A pass of a `parallel for` that reaches the container whose elements the passes write,
/// other than through the element it is given: another pass may be writing what it reads
/// (spec §22.3).
pub const PARALLEL_LOOP_READS_WRITTEN: &str = "DZ0433";
/// A call to a function that `lends` a parameter, where another of its arguments reaches what
/// that argument does: another thread writes it while the function may read it through the
/// other (spec §22.12, T-0268).
pub const LENT_ARGUMENT_REACHED: &str = "DZ0434";
// DZ0435 was an `Error`'s `message` set to text that is not static, while messages were
// kept in four static slots. Since r273 (T-0617) an error owns its message, a `String`, so
// it cannot occur; codes are not reused, so the number is retired rather than reassigned.
/// Safe code the ownership check cannot follow: where a view points, or what a call kills,
/// is unknown, so a use of freed memory could pass unseen (spec §6.7, T-0275). `unsafe` and
/// a C or C++ call are left to what vouches for them.
pub const UNFOLLOWED: &str = "DZ0436";
/// A `#[no_heap]` function allocates on the heap, itself or in something it calls (spec
/// §14.6, D-0144).
pub const NO_HEAP_ALLOCATES: &str = "DZ0437";
/// A closure that kills what it captured: pushing onto a captured list, say. The closure is
/// a view of what it captured, so the kill would end the closure itself (spec §7.8).
pub const CLOSURE_KILLS_CAPTURE: &str = "DZ0438";
/// A result that is a reference, a view or a view struct, with no `in` saying where it
/// points. `dz fix` writes the narrowest place the body returns, and `@*` for a method with
/// no body (spec §6.7, D-0155).
pub const RESULT_IN_MISSING: &str = "DZ0439";
/// A field moved out of a value whose type has a `drop` of its own, which would run on a
/// value missing a part: `take(&mut h.f)` or `replace(&mut h.f, …)` leaves the field in place
/// (spec §6.4, T-0618).
pub const MOVE_OUT_OF_DROP: &str = "DZ0440";
/// A reference to a `#[thread_local]` static, or into one, given to code that runs on another
/// thread: it reaches this thread's copy, which this thread goes on writing by name (spec
/// §22.3, D-0187).
pub const THREAD_LOCAL_LENT: &str = "DZ0441";
/// A default that kills what a static owns: a field's, a payload's or a parameter's, or a
/// constructor that can be called with no arguments, which is its type's default. A default
/// runs where no signature says so (spec §6.7, D-0270).
pub const DEFAULT_KILLS_STATIC: &str = "DZ0442";

// --- DZ05xx: type checking -----------------------------------------------------

/// A value of one type used where another was required.
pub const TYPE_MISMATCH: &str = "DZ0501";
/// A literal that does not fit the type the context gives it (spec §2.5).
pub const LITERAL_OUT_OF_RANGE: &str = "DZ0502";
/// A call on something that is not a function.
pub const NOT_CALLABLE: &str = "DZ0503";
/// Too many or too few arguments.
pub const WRONG_ARG_COUNT: &str = "DZ0504";
/// A field that does not exist on the receiver's type.
pub const NO_SUCH_FIELD: &str = "DZ0505";
/// A field or method that exists but is not visible here (spec §4).
pub const PRIVATE_FIELD: &str = "DZ0506";
/// An assignment to, or `&mut` of, something immutable.
pub const NOT_MUTABLE: &str = "DZ0507";
/// A condition that is not `bool` — there is no truthiness (spec §10.1).
pub const CONDITION_NOT_BOOL: &str = "DZ0508";
/// A `!T` whose result is neither handled nor propagated (spec §9.7).
pub const UNUSED_RESULT: &str = "DZ0510";
/// An `as` conversion between types that cannot convert.
pub const INVALID_CAST: &str = "DZ0511";
/// A struct literal leaving out a field that has no default: neither its own `= …` nor its
/// type's where the literal is written (spec §6.2, D-0132).
pub const MISSING_FIELD: &str = "DZ0512";
/// A `switch` that does not cover every variant and has no `default` (spec §10.3).
pub const NON_EXHAUSTIVE_SWITCH: &str = "DZ0513";
/// An operator applied to operands it does not accept.
pub const INVALID_OPERANDS: &str = "DZ0514";
/// Indexing or slicing something that is not a sequence.
pub const NOT_INDEXABLE: &str = "DZ0515";
/// An `or return` whose failure has nowhere to go: the enclosing signature cannot carry
/// it (spec §9.5). Named for `try` in v0.4, which is what this code originally reported.
pub const TRY_OUTSIDE_FALLIBLE: &str = "DZ0516";
/// A `&T` stored in a struct field, or a view where only a reference may go: a `view struct`
/// or a `view` parameter's value in a field, a container or a plain type argument (spec
/// §5.2, §6.7, §18.3).
pub const REF_IN_FIELD: &str = "DZ0517";
/// `^` applied to something that is not a pointer.
pub const NOT_DEREFERENCEABLE: &str = "DZ0518";
/// The same field declared or initialised twice.
pub const DUPLICATE_FIELD: &str = "DZ0519";
/// A method that does not exist on the receiver's type.
pub const NO_SUCH_METHOD: &str = "DZ0520";
/// `none` or `error(...)` where no optional or fallible type is expected (spec §9.1).
pub const NO_CONTEXT_FOR_LITERAL: &str = "DZ0521";
/// A `^T` used where a `&T` is required. The conversion is not implicit, because a
/// pointer may be null and a reference may not — it goes through an `or` clause (§5.2).
pub const POINTER_NEEDS_CHECK: &str = "DZ0522";
/// An `or` clause that neither produces the success type nor diverges (spec §9.4).
pub const OR_CLAUSE_TYPE: &str = "DZ0523";
/// `or ignore` in expression position: it produces no value to bind (spec §9.4).
pub const IGNORE_PRODUCES_NO_VALUE: &str = "DZ0524";
/// An `or` clause on something that cannot fail (spec §9.4).
pub const NOT_FALLIBLE: &str = "DZ0525";
/// A formatting call whose format string does not fit its arguments: not a string literal,
/// a `{}` count that differs from the argument count, an unknown `{:spec}` or one that does
/// not suit its argument, an unbalanced brace, or a `{name}` (spec §12.9).
pub const BAD_FORMAT_STRING: &str = "DZ0526";
/// A formatting argument whose type has no way to be written (spec §12.9).
pub const NOT_FORMATTABLE: &str = "DZ0527";
/// A raw-memory operation outside `unsafe`: reading or writing through a `^T`, indexing
/// one, a pointer cast, `construct`/`destroy`/`move_out`/`memcpy`/`memmove`/`free`,
/// `static_slice`, `#placement`, or a call to an `unsafe fn` (spec §5.2, §5.3, §14.6). Forming, copying, storing
/// and comparing a pointer are all safe.
pub const UNSAFE_OPERATION: &str = "DZ0528";
/// `if let` on a fallible call. Its `else` has no `Error` to hand over, so the failure
/// would be silently dropped; that is `or`'s job (spec §9.4, §9.5).
pub const IF_LET_FALLIBLE: &str = "DZ0529";

// --- DZ053x: generics and traits (spec §8, §7.6) -------------------------------
//
// Still type checking, so still DZ05xx; a block of their own only so they are easy to
// find. DZ06xx is spoken for by macros.

/// A generic bound, or a `struct S : X`, naming something that is not a trait (§8.1).
pub const NOT_A_TRAIT: &str = "DZ0530";
/// Something done with a generic parameter that its bounds do not permit (spec §8.1).
/// The whole point of definition-site generics: this is reported inside the generic body,
/// at the offending line, and never at an instantiation (§8.6, principle 4).
pub const UNSATISFIED_BOUND: &str = "DZ0531";
/// A type declaring `: Trait` that does not implement one of the trait's methods (§7.6).
pub const MISSING_TRAIT_MEMBER: &str = "DZ0532";
/// A trait method implemented with a signature that does not match the trait's (§7.6).
pub const TRAIT_MEMBER_MISMATCH: &str = "DZ0533";
/// A type argument list of the wrong length, or a type argument that cannot be inferred
/// (spec §8.1).
pub const WRONG_TYPE_ARG_COUNT: &str = "DZ0534";
// DZ0535 was a duplicate generic parameter. Name resolution binds generic parameters
// through the same path as every other binding, so `<T, T>` is DZ0306 and this code was
// never reachable. Codes are not reused, so the number is retired rather than reassigned.
/// Monomorphization that does not terminate, bounded by the compiler rather than left to
/// C++'s template depth limit (spec §8.4).
pub const RECURSIVE_INSTANTIATION: &str = "DZ0536";
/// Two methods with one name that are not implementations of one trait at different
/// arguments — the only overloading there is (spec §7.6, §18.5, §18.27).
pub const DUPLICATE_METHOD: &str = "DZ0537";
/// A call that more than one of a type's same-named methods would accept (spec §18.27).
pub const AMBIGUOUS_CALL: &str = "DZ0538";
/// An `impl` written where it may not be: outside both the trait's module and the type's
/// (the orphan rule), for every type at once, for a pointer type, for a reference type when
/// the trait has a function taking `self`, or a
/// `Drop`/`Clone` that is not its struct's own (spec §6.1, §7.6).
pub const ORPHAN_IMPL: &str = "DZ0539";
/// Two implementations of one trait that could both apply to the same type (spec §7.6).
pub const OVERLAPPING_IMPL: &str = "DZ0540";
/// `struct Button : UiElement` where `UiElement` cannot be a base: not a struct, itself,
/// an imported type, or a chain that comes back round (spec §7.3, 18.32).
pub const BAD_BASE: &str = "DZ0541";
/// A base's field or method redeclared in the derived type. Dazzle has no hiding: a name
/// means one thing in a type, whichever of its declarations it came from (spec §7.3).
pub const SHADOWS_BASE_MEMBER: &str = "DZ0542";
/// A constructor that leaves out `: Base(…)` where the base has a constructor of its own,
/// or a struct literal of a type that has one (spec §7.3, §7.2, 18.32).
pub const MISSING_BASE_INIT: &str = "DZ0543";
/// An `override` with nothing to override, one whose signature has drifted from the
/// method it replaces, or one aimed at a base method that is not `virtual` (spec §7.3).
pub const BAD_OVERRIDE: &str = "DZ0544";
/// A value of a type with a `virtual` method that has no body. The body is missing, so
/// there is nothing to call: only a derived type that supplies one can exist (spec §7.3).
pub const ABSTRACT_TYPE: &str = "DZ0545";
/// A `#[test]` on something that cannot be run as one: a function that returns a value, is fallible,
/// is generic, has no body, or has a parameter of a type that no value is made of (spec §17.3). Until r538 a program's
/// `main` of the wrong form too, which is `BAD_EVENT` now.
pub const BAD_TEST: &str = "DZ0546";
/// A `case` label that is not a constant, or not the kind of label the subject takes: a
/// value on an enum or union, a payload binding on an integer, a `switch` on a float
/// (spec §10.3).
pub const BAD_CASE_LABEL: &str = "DZ0547";
/// The same variant or constant named by two `case` labels of one `switch`, or a second
/// `default` in it (spec §10.3).
pub const DUPLICATE_CASE: &str = "DZ0548";
/// A `for` or `case` binding that does not fit what it names: `&e` over values nothing can
/// refer to, a count of names that is not the element tuple's size, `&` on the pass count
/// of `indexed()` (spec §10.4).
pub const BAD_BINDING: &str = "DZ0549";
/// `break` or `continue` outside any loop, or naming a label no enclosing loop has
/// (spec §10.2).
pub const JUMP_OUTSIDE_LOOP: &str = "DZ0550";
/// A bare union variant that names no struct to carry: nothing of that name is in scope, or
/// it is not a struct, or it is a generic one with nowhere to write the arguments. A variant
/// with no payload is written `Name {}` (spec §7.5, 18.45).
pub const BAD_VARIANT: &str = "DZ0551";
/// A `return`, or `or return`, inside a constructor's `: Base(…)`. The base is built before
/// the constructor begins, so there is nothing to return from (spec §7.3).
pub const RETURN_IN_BASE_INIT: &str = "DZ0552";
/// A `static` whose initialiser runs code: a call, a read of another static, anything but
/// constants and literals built of them. It is built before `main`, in an order C++ does not
/// promise across files (spec §7.7). And a constant or a default that views a value it
/// computes, which is gone once it is handed back (spec §5.3, T-0771).
pub const STATIC_INITIALISER: &str = "DZ0553";
/// A variadic parameter `xs: ..T` that is not last, has a default, or is written where a
/// function cannot take one; or a spread `..xs` that is not the only argument for it, or
/// not a slice (spec §7.2).
pub const BAD_VARIADIC: &str = "DZ0554";
/// A reflection call in a build whose `type_info` is `"none"` (spec §13.2).
pub const REFLECTION_DISABLED: &str = "DZ0555";
/// A function with no body that is not a trait's required method, a body-less `virtual`
/// method, or an `extern fn` of the standard library; or an `extern fn` that
/// has a body, or is generic or fallible (spec §7.2).
pub const MISSING_BODY: &str = "DZ0556";
/// A method with type parameters of its own where one cannot be instantiated per call: a
/// `virtual` or `override` method, whose one slot in the vtable cannot be many functions
/// (spec §8.1, §7.3). A trait's method may have them since D-0108; calling one through a
/// trait object is `DZ0589`.
pub const GENERIC_METHOD_NOT_ALLOWED: &str = "DZ0557";
/// An argument passed by name — `scale: 2` — that does not fit: the call's function has no
/// parameter of that name, or one before its variadic parameter, the parameter is given
/// twice, a positional argument follows it, or what is called has no names: a function
/// value, a closure, a C parameter its header leaves unnamed (spec §7.2). Also a parameter
/// after a variadic one left out with no default, and a value with no name in a struct's or a
/// variant's literal that names others (spec §7.3). `scale = 2` is `DZ0224`.
pub const BAD_NAMED_ARG: &str = "DZ0558";
/// A union method named `kind`, which every union already has (spec §7.5), or an enum's with the
/// name of what every enum has (spec §7.4).
pub const RESERVED_UNION_METHOD: &str = "DZ0559";
/// `T::Name` where none of `T`'s bounds declares an associated type `Name` (spec §8.5).
pub const NO_ASSOC_TYPE: &str = "DZ0560";
/// `T::Name` where more than one of `T`'s bounds declares `Name`, each with its own
/// choice — `T: Mul<f32> + Mul<Vec2>` asked for `T::Output` (spec §8.5, §18.29).
pub const AMBIGUOUS_ASSOC_TYPE: &str = "DZ0561";
/// A tie path that names nothing: no parameter of that name, `self` outside a method, a
/// field or tie the type does not have, `[*]` on something with no elements, or a step past
/// where a path can reach (spec §6.7).
pub const TIE_PATH_UNRESOLVED: &str = "DZ0562";
/// A tie path through a field some caller of the function cannot see: a clause is part of
/// the signature, so it names only what every caller can (spec §6.7).
pub const TIE_PATH_NOT_VISIBLE: &str = "DZ0563";
/// A `kills` path that starts at something the function cannot change: a `&` or by-value
/// parameter, or `&self` (spec §6.7).
pub const KILLS_NEEDS_MUT: &str = "DZ0564";
/// `in` on a parameter or a result that points into nothing — an `i32`, a `List` taken by
/// value — or a parameter said to point into itself (spec §6.7).
pub const TIE_ON_NON_REFERENCE: &str = "DZ0565";
// DZ0566 was two fields of one type declaring the same tie. r83 made that how fields are
// tied together, a `HashMap`'s three arrays under one `@items`, so the code can no longer
// occur; codes are not reused, so the number is retired rather than reassigned.
/// A struct declaring the same tie twice, `tie @items = …` then `tie @items = …` again: one
/// declaration lists everything a tie stands for (spec §6.7).
pub const TIE_DECLARED_TWICE: &str = "DZ0567";
/// A function stored where a function type is wanted, that may kill more than the type's
/// `kills` clause allows (spec §6.7).
pub const FN_KILLS_TOO_MUCH: &str = "DZ0568";
/// `const` before a type other than `str`: `const i32`, `const []u8` (spec §5.3).
pub const CONST_NOT_STR: &str = "DZ0569";
/// A result holding a view, with no `in` and more than one view input to point into:
/// which one is the signature's to say (spec §6.7).
pub const RESULT_TIE_AMBIGUOUS: &str = "DZ0570";
/// A result holding a reference, slice or `str`, with no `in` and no view input it could
/// point into: it views nothing a caller can see die (spec §6.7).
pub const RESULT_TIED_TO_NOTHING: &str = "DZ0571";
/// A function stored where a function type is wanted, whose result may point into more
/// than the type's `in` allows (spec §6.7).
pub const FN_RESULT_TOO_WIDE: &str = "DZ0572";
/// An implementation's `kills` clause or result `in` naming more than its trait's, which a
/// call through the trait relies on (spec §6.7).
pub const IMPL_CLAUSE_WIDER: &str = "DZ0573";
/// A view struct's reference field left without what it refers to: a constructor that does
/// not bind it in its opening statements, a default written on it, or a value of the type
/// left to its defaults. A reference has no zero value (spec 6.2, 6.7).
pub const REF_FIELD_UNBOUND: &str = "DZ0574";
/// Text spelled as a value or a pointer: `str` for `&str`, `const str` for `const &str`,
/// `str?` or `^str` for `(&str)?`, or `&mut str`, which nothing can write through. Text is
/// borrowed (spec 5.3, 5.6).
pub const STR_NOT_BORROWED: &str = "DZ0575";
// DZ0576 was an optional of a reference written out, `(&T)?`, refused for `^T`. T-0323 made
// `(&T)?` the safe reference or nothing, so it can no longer occur; codes are not reused, so
// the number is retired rather than reassigned.
/// A slice spelled as a value or a pointer: `[]T` for `&[]T`, `[]mut T` for `&mut []T`, `const
/// []T` for `const &[]T`, `^[]T` for `(&[]T)?`. A slice is borrowed, as text is (spec 5.3, 5.6).
pub const SLICE_NOT_BORROWED: &str = "DZ0577";
/// A C string spelled as a value: `cstr` for `&cstr`, a borrowed C string; `const &cstr` is
/// a literal's, `^cstr` C's own pointer (spec 5.3, 15.2).
pub const CSTR_NOT_BORROWED: &str = "DZ0578";
/// `#placement` as a parameter's default. It is where the function's own value is placed,
/// which its body reads; a default is filled in by each caller, which would pass its own
/// placement on to whatever the function builds (spec §12.7, §14.6).
pub const PLACEMENT_DEFAULT: &str = "DZ0579";
/// An integer `/` or `%`, or `/=` or `%=`, whose divisor is a constant zero: it would panic
/// every time it ran (spec §5.1, §11).
pub const DIVISION_BY_ZERO: &str = "DZ0580";
/// A struct declaring `tie @home`. Every value that owns memory has a home, the region or
/// heap it was placed in, and `@home` names it; no struct declares it (D-0097).
pub const HOME_TIE_RESERVED: &str = "DZ0581";
/// `@home` where it names nothing: not the last step of its path, in a `kills` clause (a
/// home is never killed), on a parameter's `in`, in a `sends` path, after `in` on a
/// result that is a view or owns no memory, or on a value that owns none (D-0097).
pub const HOME_MISPLACED: &str = "DZ0582";
/// A `sends` that takes from something the function neither owns nor can change, or gives
/// to something it cannot change: `sends` moves from a by-value parameter or through a
/// `&mut` one, and into a `&mut` parameter, `&mut self` or a static (D-0097).
pub const SENDS_NEEDS_MUT: &str = "DZ0583";
/// A function stored where a function type's `sends` allows less than its own (D-0097):
/// a call through the type places its arguments by the type's clause (T-0202).
pub const FN_SENDS_TOO_MUCH: &str = "DZ0584";
/// A field and a function member of one type with the same name: inside a method a bare
/// name would mean either, and C++ allows only one (spec §7.3, T-0205).
pub const FIELD_METHOD_SAME_NAME: &str = "DZ0585";
/// `s.len` on text, which no longer says its unit: `s.byte_len` is the length in bytes and
/// `s.len()` in characters (spec §5.3, D-0100). `dz fix` respells it `byte_len`, which is
/// what it meant.
pub const TEXT_LEN_FIELD: &str = "DZ0586";
/// `impl Allocator` for anything but a struct declared in the implementation's module,
/// with no type parameters, no base and no `virtual` method. A `^mut Allocator` is one word,
/// the allocator's address, because every allocator keeps the table of its functions as its
/// hidden first field, and only such a struct can have one there (spec §14, D-0103).
pub const ALLOCATOR_NOT_STRUCT: &str = "DZ0587";
/// A `Box<Derived>` where a `Box<Base>` is wanted, and `Base` has no `virtual` method. A
/// `Box` is one word and drops its value as the type it holds, reaching a derived one's drop
/// and size through the vtable, which only a type with a `virtual` method has (spec §14.5,
/// D-0104).
pub const BOX_UPCAST_NOT_VIRTUAL: &str = "DZ0588";
/// A trait's method with type parameters of its own, called through a trait object
/// (`^Trait`, `&Trait`). The method is one function per type argument and per
/// implementation, chosen where the receiver's type is known; a trait object's vtable has no
/// slot for it (D-0108, spec §7.6, §8.1).
pub const GENERIC_METHOD_THROUGH_OBJECT: &str = "DZ0589";
/// A value built at its default where its type has no default to give: `let x: T`, a
/// constructor leaving a field unassigned, or a generic body such as `List::resize`, when
/// no constructor taking no arguments is visible there (spec §6.2, §15.2, T-0230, T-0262).
pub const NO_DEFAULT_TO_BUILD: &str = "DZ0590";
/// `mut` on a parameter that is a reference, `mut r: &mut T`: a reference is never pointed
/// elsewhere, assigning to one writes through it, so `mut` would change nothing (spec §7.2).
pub const MUT_REFERENCE_PARAM: &str = "DZ0591";
/// A body that runs on the main thread only, by touching a plain static, calling a
/// `#[main_thread]` function or C its recipe does not mark `thread_safe`, in a function not
/// written `#[main_thread]` (spec §22.5). `dz fix` writes it.
pub const MAIN_THREAD_NOT_DECLARED: &str = "DZ0592";
/// `#[main_thread]` on a function whose body needs no main thread: it would keep the function
/// from every thread for nothing (spec §22.5).
pub const MAIN_THREAD_UNNEEDED: &str = "DZ0593";
/// A `#[main_thread]` function where a function type without it is wanted: through the
/// value it could run on another thread (spec §22.5).
pub const MAIN_THREAD_FN_VALUE: &str = "DZ0594";
/// An implementation of a trait method, or an override, that needs the main thread where
/// the method it implements does not say so: a call through the trait or the base could
/// run it on any thread (spec §22.5).
pub const MAIN_THREAD_NOT_IN_TRAIT: &str = "DZ0595";
/// `impl Send` or `impl Share` outside the standard library: both are worked out from a
/// type's fields, and only `std` vouches for an exception (spec §22.2).
pub const CROSSING_IMPL_OUTSIDE_STD: &str = "DZ0596";
/// A statement in `parallel { … }` that is not one call returning nothing: a `let`, an
/// assignment, a loop, or a call whose result would be lost (spec §22.3, D-0118).
pub const PARALLEL_NOT_A_CALL: &str = "DZ0597";
/// A call in `parallel { … }` to a function that runs on the main thread only: the block runs
/// its calls on other threads (spec §22.3, §22.5).
pub const PARALLEL_MAIN_THREAD: &str = "DZ0598";
/// An argument of a call in `parallel { … }` that may not cross to another thread: lent as
/// `&T` where `T` is not `Share`, or as `&mut T` or by value where `T` is not `Send` (spec
/// §22.2, §22.3).
pub const PARALLEL_NOT_SEND: &str = "DZ0599";

// --- DZ06xx: macros (spec §12) -------------------------------------------------

/// `#name` names no macro in scope (spec §12.5).
pub const UNKNOWN_MACRO: &str = "DZ0601";
/// An invocation that does not fit the macro's pattern (spec §12.3, §12.6).
pub const MACRO_NO_MATCH: &str = "DZ0602";
/// A macro invoked where its kind cannot go: a `decl` macro in an expression, say
/// (spec §12.5).
pub const MACRO_WRONG_POSITION: &str = "DZ0603";
/// `#error(…)` in a macro's `expand` (spec §12.6).
pub const MACRO_ERROR: &str = "DZ0604";
/// Expansions invoking macros more than 64 deep (spec §12.5).
pub const MACRO_TOO_DEEP: &str = "DZ0605";
/// A malformed macro declaration: an unknown kind, an unknown `syntax` rule, a `$x` that
/// nothing captured, a `#for` over what is not a repetition (spec §12.1–§12.3).
pub const BAD_MACRO: &str = "DZ0606";
/// A macro named like an intrinsic, or `error` (spec §12.8).
pub const RESERVED_MACRO_NAME: &str = "DZ0607";
/// An expansion that declares a macro (spec §12.5).
pub const MACRO_IN_EXPANSION: &str = "DZ0608";
/// Two macros of one name in one module.
pub const DUPLICATE_MACRO: &str = "DZ0609";
/// A macro invoked in the spelling another kind takes: `#max(a, b)` for an `expr` or `stmt`
/// macro, which is `max!(a, b)`, or `machine! …` for a `decl` one, which is `#machine …` (spec
/// §12.5).
pub const MACRO_SPELLING: &str = "DZ0610";

// --- DZ07xx: C and C++ interop (spec §15) --------------------------------------

/// A library vendored as source failed to compile. Neither a Dazzle bug nor a mistake in
/// Dazzle code: the library's own source is wrong, or its recipe in `dazzle.toml` is
/// missing a define or an include dir (spec §15.1).
pub const CPP_LIBRARY_FAILED: &str = "DZ0701";
/// An `import cpp` header that clang could not read: not found through the include dirs,
/// or with errors of its own (spec §15.1).
pub const CPP_HEADER_FAILED: &str = "DZ0702";
/// `import cpp` on a machine where libclang could not be loaded (spec §15.1).
pub const CPP_UNAVAILABLE: &str = "DZ0703";
/// An imported type whose header only declares it — a handle — used where a value of it
/// would have to exist. Nothing here knows its size (spec §15.2, §18.40).
pub const OPAQUE_BY_VALUE: &str = "DZ0704";
/// A literal of an imported C `union` that sets more than one member. They are the same
/// memory, so all but the last would be overwritten (spec §15.2, §18.41).
pub const UNION_LITERAL: &str = "DZ0705";
/// `&` or `&mut` on an imported C bit-field. It is a few bits inside a larger member, and
/// C++ has no pointer or reference to one (spec §15.2).
pub const BITFIELD_ADDRESS: &str = "DZ0706";
/// An imported array member taken as a value where its elements are not plain data, or its
/// struct is packed: it is indexed, iterated or pointed at instead (spec §15.2, D-0230).
pub const C_ARRAY_BY_VALUE: &str = "DZ0707";
/// A library with a CMake build that could not be built: CMake is not installed, or its
/// configure, build or install step failed (spec §15.1, D-0090).
pub const CPP_CMAKE_FAILED: &str = "DZ0708";
/// A header of a library with a CMake build that no build has installed yet. The editor
/// never runs CMake, so a `dz build` has to come first (spec §15.1, D-0090).
pub const CPP_NOT_BUILT: &str = "DZ0709";
/// A literal of an imported C++ class that only a constructor makes: one with a virtual
/// function, its own or a base's, a `virtual` base, or a constructor it or a base declares.
/// It is no C++ aggregate, and writing its fields would leave out its vtable or step around
/// what its constructor does; it is built by calling a constructor (spec §15.2, T-0367).
pub const CPP_CLASS_LITERAL: &str = "DZ0710";
/// An imported `const` data member assigned, or taken as `&mut`: C++ makes writing a
/// `const` object undefined. A literal sets it, as C++'s aggregate initialisation does
/// (spec §15.2, T-0384).
pub const CONST_MEMBER_WRITE: &str = "DZ0711";
/// `null` passed for an imported pointer parameter the header marks `nonnull` or
/// `_Nonnull`: C reads it without checking (spec §15.2, T-0378).
pub const NULL_TO_NONNULL: &str = "DZ0712";
/// An `#[export]` function C cannot call: generic, `!->` or without a body, a type in its
/// signature C has no spelling for, or a name that is not free in C and C++ (spec §15.5,
/// T-0083).
pub const EXPORT_NOT_C: &str = "DZ0713";

// --- DZ08xx: code generation ---------------------------------------------------

/// An event that is none, or not of the form its caller needs: `on frame()`, an `on tick` that
/// takes something else than what `on start` made, or either in a library (spec §3.1, D-0282).
pub const BAD_EVENT: &str = "DZ0938";
/// `fn main()` in a program with no `on start`, which it was until r538 (spec §3.1, D-0282).
pub const MAIN_REMOVED: &str = "DZ0939";
/// A `reload` that ends what an `Rc` shares and its value may be in (spec §3.1, T-1582).
pub const RELOAD_ENDS_HOLDER: &str = "DZ0940";
/// A warning: `on start` gives back a number and there is no `on tick`. It is the state, which nothing
/// is then lent, and not the exit code it is of `main` in C (spec §3.1, T-1593).
pub const NUMBER_IS_NOT_THE_EXIT_CODE: &str = "DZ0941";
/// A sum of constants its type does not hold, `255 + 1` in a `u8`: the program would stop there
/// in a debug build, and wrap in a release one (spec §5.1, T-1639).
pub const CONSTANT_OVERFLOWS: &str = "DZ0942";
/// A construct the code generator does not handle yet.
pub const CODEGEN_UNSUPPORTED: &str = "DZ0801";
/// The project has no `on start`, so nothing begins it.
pub const NO_ENTRY_POINT: &str = "DZ0802";
/// The C++ compiler could not be found, or failed on the generated code.
pub const CPP_COMPILER_FAILED: &str = "DZ0803";
/// A compiler bug: a later phase met something an earlier phase should have reported or
/// never produced — an error node with no diagnostic behind it, say. Always our fault, and
/// said so, rather than surfacing as bad C++ (invariant 7).
pub const INTERNAL_ERROR: &str = "DZ0804";

// --- DZ09xx: type checking, continued (DZ05xx is full) -------------------------

/// A type parameter pack declared where it cannot be: not the last parameter, or with a
/// default (spec §8.7).
pub const BAD_PACK_DECLARATION: &str = "DZ0901";
/// A pack used as one type: `T` alone where `T` is a pack, `..R` naming no pack or two,
/// `..T` outside a list of types, a pack's element named by position, or `countof` of
/// something that is not a pack (spec §8.7).
pub const BAD_PACK_USE: &str = "DZ0902";
/// A spread `..t` that cannot be one: of a tuple that is not a place, or of a pack's tuple
/// into fixed parameters; or a pattern `..e` that cannot be copied per element (spec §7.2,
/// §8.7).
pub const BAD_SPREAD: &str = "DZ0903";
// DZ0904, a tuple longer than sixteen elements, was retired unreleased (T-0269): the
// runtime's `Tuple` nests past sixteen, so a tuple of any length reaches C++. It is not
// reused: `BUILTIN_LITERAL` took it for a while, before 0.3, and moved to DZ0905.
/// A literal of `SourceLocation`, which the language builds itself with `#location` (spec
/// §12.7). Until r273 an `Error` too, built by `error(…)` into a static slot.
pub const BUILTIN_LITERAL: &str = "DZ0905";
/// A warning: `while true { … }`, which is `loop { … }` written so that the compiler cannot
/// see it never ends, so a function ending in one needs a `return` after it that cannot run
/// (spec §10.2, D-0102). `dz fix` rewrites it, a label kept.
pub const WHILE_TRUE: &str = "DZ0906";
/// An optional written over a `Nullable` type, `Box<T>?`, or over a pointer, `(^T)?`: the type
/// already says it may hold nothing, so the optional would be a second way to say it (spec 5.6,
/// D-0127, D-0138 point 5).
pub const OPTIONAL_NULLABLE: &str = "DZ0907";
/// An `impl` of `std`'s `Enum`, which every enum has with nothing written and nothing else
/// may have (spec §7.4, D-0130).
pub const ENUM_IMPL: &str = "DZ0908";
/// An `override` whose `kills`, `sends` or result `in` says more than the method it overrides,
/// which a call through the base relies on (spec §6.7, §7.3, T-0238).
pub const OVERRIDE_CLAUSE_WIDER: &str = "DZ0909";
/// A closure's parameter whose type nothing says: neither written nor given by the `view fn`
/// type the closure is passed as (spec §7.8).
pub const CLOSURE_PARAM_TYPE: &str = "DZ0910";
/// `ignore` as a statement outside an `or { … }` clause, where there is no failure for it to
/// drop (spec §9.4, D-0019).
pub const IGNORE_OUTSIDE_OR: &str = "DZ0911";
/// A warning: an `or { … }` clause given an `Error` leaves by `return` without binding the
/// error or saying `ignore`, so the error is dropped unsaid; in a `!->` function it reads as
/// `or return`, which passes it on (spec §9.5, D-0019).
pub const ERROR_DROPPED_UNSAID: &str = "DZ0912";
/// A range with no end anywhere but the head of a `for`, which counts up until its body
/// leaves, and a cut, `xs[3..]`, which ends at the sequence's length: held as a value it has
/// nowhere to keep the missing end (spec §10.4, T-0051).
pub const RANGE_WITHOUT_END: &str = "DZ0913";
/// `@*` anywhere but at the end of a result's `in`: a `kills`, a parameter's `in`, a `lends`,
/// a `sends` or a `tie` already names all a place owns, or names one place (spec §6.7,
/// T-0460).
pub const ANYWHERE_MISPLACED: &str = "DZ0914";
/// `into @t` naming a tie the view struct being made does not declare (spec §6.7, D-0155).
pub const INTO_UNKNOWN_TIE: &str = "DZ0915";
/// `into @t` where nothing fills a tie: on a parameter that is no view, or on a function
/// that makes no view struct (spec §6.7, D-0155).
pub const INTO_MISPLACED: &str = "DZ0916";
/// `#placement` outside the standard library: what it gives, a `^mut Allocator`, is `std`'s
/// alone (spec §14.6, T-0159).
pub const PLACEMENT_OUTSIDE_STD: &str = "DZ0917";
/// `#load` or `#load_bytes` given anything but one string literal: the path is read before
/// the program is checked, so it must be written out (spec §12.7, T-0441).
pub const LOAD_NOT_LITERAL: &str = "DZ0918";
/// The file a `#load` or `#load_bytes` names cannot be read (spec §12.7, T-0441).
pub const LOAD_UNREADABLE: &str = "DZ0919";
/// A file `#load` reads as text is not UTF-8; `#load_bytes` takes it as bytes (spec §12.7,
/// T-0441).
pub const LOAD_NOT_UTF8: &str = "DZ0920";
/// A positional parameter with no default after one with a default: defaults are trailing, so
/// a call leaves them out from the end (spec §7.2, T-0584). The parameters after a variadic one
/// are passed by name and not held to it.
pub const DEFAULT_NOT_TRAILING: &str = "DZ0921";
/// `==` or `!=` on two `view fn` values: one may hold a closure and what it captured, so
/// "the same" has no one meaning. Two plain `fn` values compare as the functions they name
/// (spec §5.4, T-0612).
pub const VIEW_FN_COMPARED: &str = "DZ0922";
/// A warning: a value compared with itself, `x == x`, whose answer does not depend on it. On
/// a float, `x != x` asks whether it is NaN, which `x.is_nan()` says (T-0622).
pub const SELF_COMPARED: &str = "DZ0923";
/// A variant of a `#[flags]` enum whose value is neither zero nor a single bit: one that is
/// two flags at once would be both in every combination it is in (spec §7.4, D-0175).
pub const FLAGS_VARIANT_NOT_A_BIT: &str = "DZ0924";
/// A `switch` over a `#[flags]` enum, whose value may be a combination that matches no arm:
/// it is tested with `has` (spec §7.4, D-0175).
pub const SWITCH_OVER_FLAGS: &str = "DZ0925";
/// A statement that does nothing: its value is worked out and thrown away, and nothing in it
/// can have an effect. A function named and not called, `draw` for `draw()`, is the usual
/// one (spec §10.8, T-0731).
pub const STATEMENT_HAS_NO_EFFECT: &str = "DZ0926";
/// A warning: `let start = i`, with `i` a `&mut` to plain data, is read after a write
/// through `i`, so it reads the new value. It is another reference (D-0035), and was nearly
/// always meant as the value as it was (T-0760).
pub const REFERENCE_SAVED_AS_VALUE: &str = "DZ0927";
/// A struct or union that holds itself by value, `struct Node { next: Node? }`, through any
/// field, optional, array, tuple or other type: it would have no size (spec §7.3, T-0818).
pub const HOLDS_ITSELF: &str = "DZ0928";
/// A constant, or the default of a parameter or a field, that is worked out from itself, `const
/// A: i32 = B` with `const B: i32 = A` (spec §7.1, T-0843).
pub const VALUE_NEEDS_ITSELF: &str = "DZ0929";
/// A warning: a shift by a constant that is not less than the width of what it shifts, `1 << 40`
/// on an `i32`, which shifts by the count modulo the width, 8 (spec §5.1, T-0865).
pub const SHIFT_PAST_WIDTH: &str = "DZ0930";
/// A `return`, or a `break` or `continue` to a loop around it, inside a `defer`: it runs while its
/// scope is already being left, and would replace what is leaving it (spec §10.5, D-0184).
pub const DEFER_LEAVES: &str = "DZ0931";
/// `#for` over a type that is not a struct (spec §13.6).
pub const NO_FIELDS_TO_WALK: &str = "DZ0932";
/// A `#for`'s field used as something it is not: as a value, or on a value of another type
/// (spec §13.6).
pub const BAD_FIELD_USE: &str = "DZ0933";
/// `break` or `continue` in a `#for`, which is no loop once it is written out (spec §13.6).
pub const JUMP_IN_FIELD_LOOP: &str = "DZ0934";
/// A field whose type does not implement what the `#for` over it asks (spec §13.6).
pub const FIELD_MISSES_BOUND: &str = "DZ0935";
/// A `#for` in a body that may not name one of the type's fields (spec §4, §13.6).
pub const FIELD_NOT_VISIBLE: &str = "DZ0936";
/// A `#[no_return]` function with a `return`, or a path that reaches its end (spec §12.8).
pub const NO_RETURN_RETURNS: &str = "DZ0937";
