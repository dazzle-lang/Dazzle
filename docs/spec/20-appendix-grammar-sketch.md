# 20. Appendix: grammar sketch

The whole syntax on one page, in informal EBNF: `{ x }` is zero or more, `[ x ]` optional,
`|` a choice and `( … )` a group. A quoted string is a token, and `(* … *)` a comment.
`TERM` is a terminator: a line break or `;` (§2.2).

The sketch is for orientation. It describes what the compiler's parser accepts, and is
updated to match it; where the two differ, the parser is right. It leaves out three things,
for brevity:

- a doc comment (§2.3), which may come before any declaration, member, variant or statement;
- the line breaks between declarations, members, variants and arms inside braces, which are
  layout;
- which members each kind of body may hold, which is checked after parsing (§7.3, §7.6).

### Declarations

```ebnf
file          = { import | declaration } ;

import        = "import" path ( "as" ident                                    (* §3.2 *)
                              | "::" "{" ident { "," ident } [ "," ] "}" ) ;
path          = ident { "::" ident } ;

declaration   = { attribute } [ visibility ] item
              | cfg_if<declaration>
              | decl_macro_call ;
item          = fn_decl | event_decl | events_decl | struct_decl | impl_decl | union_decl | enum_decl | trait_decl
              | const_decl | static_decl | macro_decl ;
visibility    = "pub" [ "(" "module" ")" ]
              | "protected" ;                       (* a member's only, §4 *)
attribute     = "#" "[" ident [ "(" attr_arg { "," attr_arg } ")" ] "]" ;     (* §12.8 *)
attr_arg      = ident [ "=" expr | "(" attr_arg { "," attr_arg } ")" ] | expr ;

const_decl    = "const" ident [ ":" type ] "=" expr ;                        (* §7.1 *)
static_decl   = "static" ident ":" type "=" expr ;                           (* §7.7 *)

fn_decl       = [ "extern" ] [ "virtual" | "override" ] [ "unsafe" ] "fn" ident [ generics ]
                "(" [ params ] ")" [ ( "->" | "!->" ) type [ "in" in_list ] ]
                { fn_clause } [ block ] ;
                (* no body: an `extern fn`, a trait method without a default, or a
                   body-less `virtual fn`; §7.2, §7.3, §7.6 *)
event_decl    = "on" path [ generics ] "(" [ params ] ")" [ ( "->" | "!->" ) type ] block ;    (* §3.1 *)
events_decl   = "events" generics "{" { event [ "," ] } "}" ;                 (* a library's, §3.1 *)
event         = { attribute } ident "(" params ")" [ ( "->" | "!->" ) type ] [ block ]
              | cfg_if<event> ;
fn_clause     = "kills" tie_list                    (* §6.7 *)
              | "sends" send_list                   (* §6.7 *)
              | "lends" tie_list ;                  (* parameters, §22.12 *)
                (* each clause at most once, in any order *)
tie_list      = tie_path { "," tie_path } | "(" tie_path { "," tie_path } ")" ;
send_list     = send { "," send } | "(" send { "," send } ")" ;
send          = tie_path "to" tie_path ;            (* `to` is a word, not a keyword *)
in_list       = tie_path | "(" tie_path { "," tie_path } ")" ;
tie_path      = ( "self" | path ) { tie_step } ;    (* §6.7 *)
tie_step      = "." ident | "[" "*" "]" | "@" ident | "@" "*"
              | "[" type "]" | "@" "[" type "]" ;   (* one type's part, §22.8 *)

params        = param { "," param } [ "," ] ;
param         = "&" [ "mut" ] "self"                (* first, §7.3 *)
              | [ "mut" ] ident ":" [ ".." ] type [ "in" tie_path ] [ "into" "@" ident ]
                [ "=" expr ] ;
                (* §7.2; `..T` is variadic, a pack parameter when `T` is a pack, §8.7;
                   `into` is a word, not a keyword: the tie the argument fills, §6.7 *)
generics      = "<" gparam { "," gparam } [ "," ] ">" ;
gparam        = [ "view" | "ref" ] [ ".." ] ident [ ":" type_path { "+" type_path } ]
                [ "=" type ] ;
                (* `view` §6.7, `ref` §22.8: words, not keywords; `..T` is a pack, last
                   in its list, §8.7; `= T` a default, §11.2 *)

struct_decl   = [ "view" ] "struct" ident [ generics ] [ ":" type_path ] "{" { member } "}" ;
                (* one base, §7.3; a view struct, §6.7 *)
member        = { attribute } [ visibility ] member_item
              | cfg_if<member> ;
member_item   = fn_decl | ctor | tie_decl | ( field | const_decl | assoc_type ) [ "," ] ;
field         = [ "own" ] ident ":" type [ "=" expr ] [ raw_string ] ;   (* the tag, §13.1 *)
ctor          = ident "(" [ params ] ")" [ ":" path "(" [ args ] ")" ]   (* the base's, §7.3 *)
                [ "kills" tie_list ] block ;
tie_decl      = "tie" ( "@" ident | "[" "*" "]" | "@" "[" ident "]" ) "=" tie_list ;
                (* paths from the struct's fields, §6.7; per type, §22.8 *)
assoc_type    = [ "view" ] "type" ident [ ":" path { "+" path } ] [ "=" type ] ;   (* §8.5 *)

impl_decl     = "impl" [ generics ] type_path "for" type "{" { member } "}"      (* §7.6 *)
              | "impl" [ generics ] type_path "{" { member } "}" ;  (* a struct's or an enum's methods, §7.3 *)
trait_decl    = "trait" ident [ generics ] [ ":" type_path { "+" type_path } ]
                "{" { member } "}" ;                                             (* §7.6 *)
union_decl    = "union" ident [ generics ] "{" { variant | method } "}" ;        (* §7.5 *)
variant       = ident [ "{" { field } "}" ] [ "," ] ;
                (* a bare ident carries the struct of that name, §7.5 *)
method        = { attribute } [ visibility ] fn_decl ;
enum_decl     = "enum" ident [ ":" type ] "{" { ident [ "=" expr ] [ "," ] } "}" ;   (* §7.4 *)
```

### Build-flag conditionals

```ebnf
cfg_if<T>     = "#" "if" cfg_cond "{" { T } "}"                              (* §12.10 *)
                [ "#" "else" ( cfg_if<T> | "{" { T } "}" ) ] ;
                (* T is a declaration, a member or a statement; `#else` may begin the
                   next line *)
cfg_cond      = cfg_and { "||" cfg_and } ;
cfg_and       = cfg_unary { "&&" cfg_unary } ;
cfg_unary     = "!" cfg_unary | "(" cfg_cond ")" | path ;   (* a flag; a dependency's `dep::FLAG` *)
```

### Types

```ebnf
type          = base_type { "?" } ;                           (* optional, §5.6 *)
base_type     = type_path | "Self"
              | "^" [ "mut" ] type                            (* pointer, §5.2 *)
              | "own" "^" [ "mut" ] type                      (* owning pointer, §5.2 *)
              | "&" [ "mut" ] type                            (* reference, §5.2 *)
              | "[" expr "]" type                             (* array, §5.3 *)
              | "[" "]" [ "mut" ] type                        (* slice, §5.3 *)
              | "const" type    (* only `const &str`, `const &cstr` and `const &[]T`, §5.3 *)
              | "(" type ")"                                  (* grouping *)
              | "(" [ type { "," type } [ "," ] ] ")"         (* tuple, §5.4 *)
              | ".." type [ "per" type ]
                (* a pack's types, only as an element of a list; `..usize per A`, once
                   for each type of `A`, §8.7 *)
              | fn_type ;
type_path     = path_segment { "::" path_segment } ;
path_segment  = ident [ "<" type { "," type } [ "," ] ">" ] ;
fn_type       = [ "#" "[" "main_thread" "]" ] [ "view" | "unsafe" ] "fn" "(" [ fn_type_params ] ")"
                [ ( "->" | "!->" ) type [ "in" in_list ] ]
                [ "kills" one_or_list ] [ "sends" ( send | "(" send { "," send } ")" ) ]
                [ "lends" one_or_list ] ;
                (* `view fn` is a closure's type, §7.8; `unsafe fn` one called in
                   `unsafe`, §5.4; `#[main_thread]`, the one
                   attribute a type takes, §22.5; parameter names are needed only by a
                   clause, §6.7; `kills`, `sends` and `lends` come in any order, D-0097,
                   §22.12 *)
fn_type_params = fn_type_param { "," fn_type_param } [ "," ] ;
fn_type_param = [ ident ":" ] type ;
one_or_list   = tie_path | "(" tie_path { "," tie_path } ")" ;
```

`?` binds to the innermost complete type to its left, so `^T?` parses as `^(T?)`. Inside a
function type, a trailing `?` belongs to the return type: `(fn(i32) -> bool)?` is how to
write an optional function pointer.

In a function type, a comma after a bare path or `sends` pair begins the next parameter, so
a clause of more than one is parenthesised. An `in` after a function type's result, `@home`
included, is the type's, never an enclosing parameter's.

`^^T` is a pointer to a pointer, though the lexer reads `^^` as one token. `&&T` is read as two
`&` too, though there is no reference to a reference (§5.2): it is a `&T`.

### Statements

```ebnf
block         = "{" { statement } "}" ;
statement     = ( let_stmt | assign | expr | while_stmt | loop_stmt | for_stmt
                | defer_stmt | parallel_stmt | profile_stmt
                | "ignore"                                    (* in an `or` clause only, §9.4 *)
                | declaration                                 (* fn, struct, union, enum,
                                                                 const, impl: §7.9 *)
                | stmt_macro_call
                | cfg_if<statement> ) TERM ;
                (* a statement ends at TERM, at the `}` that closes its block, or at the
                   end of the file *)

let_stmt      = "let" [ "mut" ] pattern [ ":" type ] [ "=" expr ] ;
                (* a type, a value or both, §7.1 *)
pattern       = ident | "_" | "(" [ part { "," part } [ "," ] ] ")" ;
part          = [ "mut" ] ident | pattern ;                    (* `(a, mut b)`, §7.1 *)
assign        = expr assign_op expr ;           (* a statement, never an expression, §11.1 *)
assign_op     = "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^^=" | "<<=" | ">>=" ;
while_stmt    = [ label ] "while" expr block ;                (* §10.2 *)
loop_stmt     = [ label ] "loop" block ;                      (* §10.2 *)
for_stmt      = [ label ] [ "parallel" [ "(" expr ")" ] ] "for" for_binding { "," for_binding } "in" expr [ "into" ident ] block ;
field_for     = "#" "for" ident [ ":" type_path { "+" type_path } ] "in" type "::" "fields" block ;
                                                              (* §13.6 *)
                (* §10.4; `parallel for`, `parallel(n) for` and `into`, which only they have, §22.3 *)
label         = ident ":" ;
for_binding   = [ "&" [ "mut" ] ] pattern ;
defer_stmt    = "defer" statement ;                           (* §10.5; not a `let`, a declaration
                                                                 or another `defer` *)
parallel_stmt = "parallel" [ "(" expr ")" ] block ;
                (* each statement one call, or a `let` of one, §22.3 *)
profile_stmt  = "#" "profile" "(" expr ")" block ;            (* §12.7, §16.7 *)
```

### Expressions

```ebnf
expr          = binary { "or" or_clause } ;     (* from the left, §9.4 *)
or_clause     = "{" [ ident "->" ] { statement } "}"
              | "ignore" | "unreachable"
              | binary ;                        (* `return`, `break` and `continue` included *)

binary        = cast { binary_op cast } ;
                (* precedence and associativity: §11.1; comparison does not chain *)
binary_op     = "||" | "&&" | "==" | "!=" | "<" | ">" | "<=" | ">=" | ".." | "..="
              | "|" | "^^" | "&" | "<<" | ">>" | "+" | "-" | "*" | "/" | "%" ;
                (* the operand after `..` or `..=` may be left out, for a range with no
                   end; one with nothing after it on its line has none, §10.4 *)
cast          = unary { "as" type } ;                         (* §10.6, §11.1 *)
unary         = ( "-" | "!" | "~" | "&" [ "mut" ] ) unary
              | ( ".." | "..=" ) [ binary ]                   (* a range with no start *)
              | "return" [ expr ]
              | "break" [ ident ]                             (* no value, §10.2 *)
              | "continue" [ ident ]
              | postfix ;
postfix       = primary { "." ( ident [ generic_args ] | int_literal )   (* `t.0`, §5.4 *)
                        | "(" [ args ] ")"
                        | "[" expr "]"
                        | "^" } ;                             (* dereference, §5.2 *)
generic_args  = "<" type { "," type } [ "," ] ">" ;
args          = arg { "," arg } [ "," ] ;
arg           = [ ident ":" ] expr ;                          (* by name, §7.2 *)

primary       = literal | "none" | "null"
              | path_expr [ struct_body ]                     (* a struct literal, §7.3 *)
              | "." ident [ struct_body ]                     (* a variant from context, §7.5 *)
              | "." struct_body                               (* a literal of the type wanted, §7.3 *)
              | "(" expr ")"
              | "(" [ expr "," { expr "," } [ expr ] ] ")"    (* tuple, §5.4 *)
              | "[" [ element { "," element } [ "," ] ] "]"   (* array, §5.3; a collection, §14.2 *)
              | block | if_expr | switch_expr | "unsafe" block
              | closure | intrinsic | format_call | expr_macro_call ;
element       = expr [ ":" expr ] ;                          (* a map's entry, §14.2 *)
literal       = int_literal | float_literal | string | raw_string | char
              | "true" | "false" ;                            (* §2.5 *)
path_expr     = ( "self" | "Self" | ident ) [ generic_args ]
                { "::" ident [ generic_args ] } ;
struct_body   = "{" [ field_init { "," field_init } [ "," ] ] "}" ;
field_init    = [ ident ":" ] expr ;

if_expr       = "if" [ "let" if_binding "=" ] expr block [ "else" ( if_expr | block ) ] ;
if_binding    = "&" [ "mut" ] ident | [ "mut" ] pattern ;     (* §9.4, §10.1 *)
switch_expr   = "switch" expr "{" { case_arm | "default" block } "}" ;   (* §10.3 *)
case_arm      = "case" case_label { "," case_label } block ;
case_label    = ident [ "(" [ "&" [ "mut" ] ] ident ")" ]   (* a variant, or a constant's name *)
              | expr ;                              (* a constant: `1`, `"idle"`, `lib::MAX` *)
closure       = "fn" "(" [ closure_param { "," closure_param } [ "," ] ] ")"
                [ ( "->" | "!->" ) type ] block ;             (* §7.8 *)
closure_param = ident [ ":" type ] ;
```

Three rules settle what the sketch leaves ambiguous:

- **`<` in an expression** begins generic arguments only when they close with `>` and what
  follows can only go on with a path or a call, or end the expression: `::`, `(`, `{`, a
  closing bracket, `,` or the end of the line. Otherwise it is less-than (§3.3). After `as`,
  §11.1's rule applies. After `.name`, generic arguments must be followed by `(`.
- **A `{` after the head of `if`, `while`, `for` or `switch`** begins its block, never a
  struct literal; a struct literal there is written in parentheses. Inside brackets, a
  struct literal is allowed again.
- **`error(…)`** (§9.1) is a call, and `move(x)` is read only to be refused (DZ0423, §2.7).

### Macros

```ebnf
(* A `token` is any token but an unbalanced bracket; a `token_tree` is a bracket-balanced
   run of them. *)
intrinsic     = "#" ( ident | "module" ) [ "(" [ args ] ")" ] ;   (* §12.7 *)
format_call   = ( "print" | "println" | "eprint" | "eprintln" | "format" | "panic"
                | "log_debug" | "log_info" | "log_warn" | "log_error" )
                "!" "(" [ args ] ")" ;                            (* §12.9 *)
expr_macro_call = path "!" bracket_group ;   (* an `expr` macro, wherever an expression goes *)
stmt_macro_call = path "!" bracket_group ;   (* a `stmt` macro, as the whole statement *)
decl_macro_call = "#" path { token_tree } ;
                (* a `decl` macro: to the end of the line, outside brackets, §12.5 *)
bracket_group = "(" { token_tree } ")" | "[" { token_tree } "]" | "{" { token_tree } "}" ;

macro_decl    = "macro" ident "->" macro_kind
                "{" { syntax_rule | pattern_rule | expand_rule } "}" ;
                (* any number of `syntax` rules, one `pattern` and one `expand`, §12.1 *)
macro_kind    = "decl" | "stmt" | "expr" ;                      (* `type` is reserved *)
syntax_rule   = "syntax" ident "{" pattern "}" ;
pattern_rule  = "pattern" "{" pattern "}" ;
pattern       = { capture | "$" "(" pattern ")" "?" | token } ;
capture       = "$" ident ":" ( frag_kind [ "?" ] | "[" [ token ] "]" frag_kind ) ;   (* §12.3 *)
frag_kind     = "ident" | "literal" | "type" | "expr" | "stmt" | "block" | "code" | "decl"
              | ident ;                                         (* a `syntax` rule *)
expand_rule   = "expand" "{" template "}" ;
template      = { var_ref
              | "#" "for" ident "in" var_ref [ "[" [ token ] "]" ] "{" template "}"
              | "#" "if" [ "!" ] var_ref "{" template "}" [ "#" "else" "{" template "}" ]
              | "#" "error" "(" [ var_ref "," ] ( string | raw_string ) ")"
              | token } ;
var_ref       = "$" ident { "." ident } ;
```

An `#if` in a template whose condition does not begin with `$` or `!$` is a build-flag `#if`,
which the expansion keeps as written (§12.3).

Each macro has one spelling, by its kind (§12.5), but the parser reads both, so that the
wrong one is reported as such. In an expression, `#name(…)` is read as an invocation and
refused, since an `expr` macro is `name!(…)` (DZ0610). An intrinsic written `name!`, or a
formatting macro written `#name`, is refused too (DZ0217).
