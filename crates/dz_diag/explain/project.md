# Projects and manifests, DZ00xx

A project is a `dazzle.toml` and the sources it lists (spec §3.1). Its mistakes are in the
manifest rather than in Dazzle source, so no single-file program shows them.

## DZ0001

`dz` looks for `dazzle.toml` in the directory given, or the current one. A path that is a
file must be the manifest itself.

No example: the manifest is missing, so there is no program to show.

## DZ0002

The manifest is TOML: `key = value` lines under `[table]` headers, strings in double quotes,
arrays in brackets.

No example: the mistake is in `dazzle.toml`, not in Dazzle source.

## DZ0003

Every manifest has a `[module]` table with a `name` and the `sources` it compiles:

    [module]
    name    = "game"
    sources = ["src/**/*.dz"]

No example: the mistake is in `dazzle.toml`, not in Dazzle source.

## DZ0004

A key has the wrong type — a string where an array is wanted — or a value outside the set
the key takes, such as an `optimize` that is not `debug`, `release` or `shipping`.

A table or key that `dazzle.toml` does not have is this error too, and so is one written twice:
read past, `optimise = "release"` would be a build that is quietly not optimised.

No example: the mistake is in `dazzle.toml`, not in Dazzle source.

## DZ0005

A module whose `sources` match no file would compile to nothing, which is never what was
meant; usually the glob is relative to the wrong directory.

No example: the mistake is in `dazzle.toml`, not in Dazzle source.

## DZ0006

Modules may not depend on one another in a cycle (spec §3.2): each is checked after what it
depends on, which a cycle makes impossible. Move what both need into a third module.

No example: it takes two modules, each with its own `dazzle.toml`.

## DZ0007

A dependency or a `[cpp.libs]` recipe that names a git repository, `git = "https://…"`
with a `version` or a `rev`, could not be fetched (spec §3.2, §15.1). The message says why:
`git` is not installed or not on the PATH, the repository cannot be reached, it has no tag
for the `version` (both `v1.2.0` and `1.2.0` are tried), or the `rev` is not one of its
commits. Also reported, as a warning, when `dazzle.lock` cannot be written.

No example: the mistake is in `dazzle.toml`, not in Dazzle source.

## DZ0008

The editor found a git source that is not in the project's `build/deps/` yet. The language
server never touches the network, so it reads only what a build already fetched; `dz build` or
`dz check` fetches it, pins its commit in `dazzle.lock`, and the editor then sees it
(spec §3.2).

No example: it is about what is on this machine, not about the program.

## DZ0009

`[cpp.instantiate]` names a template of C++'s standard library, `std::vector<float>` or
`std::string`. Its types do not cross into Dazzle (spec §15.4, D-0147): a `std::vector` owns
memory only C++'s allocator frees, and its layout differs between standard libraries. Write
a C++ file of your own in the recipe's `sources`, whose header holds plain functions,
views (`std::string_view`, `std::span`) and handles, and import that header (spec §15.6).
A library's own templates, such as `JPH::Array<BodyID>`, are instantiated as before.

No example: the mistake is in `dazzle.toml`, not in Dazzle source.

## DZ0010

Two modules of one program have the same name (spec §3.2): two libraries each depend on a `util`
of their own, or two versions of one library are reached by two paths. A module's name is what
tells its types and functions from another's, so a program has one of each. Rename one in its
`dazzle.toml`, or, for two versions of a library, have every module depend on the same one.
`a_b` and `a::b` are different names.

No example: it takes several modules, each with its own `dazzle.toml`.

## DZ0011

A module's `dazzle.toml` says which versions of Dazzle it is for (spec §3.1), and this is not one of
them: `dazzle = "0.6"` is 0.6 or newer, and `">=0.5.1, <0.7"` stops before 0.7. When this Dazzle is too
old, `dz upgrade` installs the newest, or, for a library, depend on a version of it made for this one.
When it is too new, look for a newer version of the module. Nothing else of the program is looked at,
since its other errors might only be about the version.

No example: which programs are wrong depends on the Dazzle that reads them.

## DZ0012

A note, not an error, above the first error of a module whose `dazzle.toml` names an older Dazzle than
this one (spec §3.1): `dazzle = "0.5"` read by 0.6. A release may refuse what an older one took, so a
library that does not build may only need its newer version. In your own module, `dz fix` rewrites
some of what changed. A module that builds gets no note, whatever its line says.

A library fetched with `git` that has errors and no `dazzle` line gets the note too, since nothing says
which Dazzle it was written for.

No example: which modules are older depends on the Dazzle that reads them.

## DZ0013

A warning where a module says that it is for an older Dazzle, `dazzle = "0.6"`, and has code that means something else in this one
(spec §3.1). The module builds, and does not do what it did, so look at the line: most often what it does now is what was meant all
along. In 0.7 there is one such change: `ids[0] as i64`, of a `List<&i32>`, gave the address the list keeps and gives the number.

The warning goes once the module's line says this Dazzle, `dazzle = "0.7"`.

No example: which modules are older depends on the Dazzle that reads them.
