"""Package a release of `dz`, and smoke-test the archive (T-0076).

    python tools/release.py llvm    --target x86_64-linux --out build/llvm
    python tools/release.py tcc     --target x86_64-linux --out build/tcc
    python tools/release.py package --target x86_64-linux --dz target/release/dz \
                                    --llvm build/llvm --tcc build/tcc --out dist
    python tools/release.py smoke   dist/dazzle-x86_64-linux.tar.gz

The release workflow (`.github/workflows/release.yml`) runs these on each platform.

What a release holds, so that the only thing `dz` asks of the machine is a C++ compiler:

    dazzle-<target>/
      bin/dz                     (dz.exe, and libclang.dll beside it, on Windows)
      lib/libclang.so            (Linux; lib/libclang.dylib on macOS)
      lib/clang/<major>/include  clang's own headers (stddef.h, ...), which glibc's include
      lib/tcc/                   TinyCC, which links what Cranelift makes of a program (T-1064),
                                 and which a C build for debugging uses when no compiler is
                                 named (T-0347; Linux and Windows: on macOS TinyCC has no
                                 thread-local storage)
      LICENSE, LICENSE-LLVM.txt, LICENSE-TCC.txt, and on Windows LICENSE-MinGW-w64.txt, for
      the Windows headers TinyCC reads (T-0720)

`dz` looks for libclang beside itself or in a `lib/` next to it before anywhere else, and
finds the headers by LLVM's layout rule (crates/dz_cppimport/src/clang.rs, `bundled` and
`find_resource_dir`). On macOS the bundled libclang reads only another machine's headers,
a web build's (`Reader::search` in clang.rs): the Mac's own are its SDK's, which Xcode's
command line tools ship with the clang that compiles the program and a libclang of its
own, and `dz` reads them with that one. Apple's clang is older than the libc++ Emscripten
carries (T-0661), which is why the Mac archive carries LLVM's too.

libclang comes from LLVM's own release archives, which build it with LLVM linked in
statically: on Linux it needs only libc, libstdc++, libgcc and zlib; on macOS only libSystem,
libc++ and zlib. The archives are 1-2 GB, so they are streamed and only the few files needed
are kept.
"""

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

# The LLVM whose libclang a release carries. Any recent one reads the headers `dz` needs;
# bump it deliberately, and the smoke test says whether the new one still does.
LLVM_VERSION = "23.1.5"
LLVM_RELEASES = f"https://github.com/llvm/llvm-project/releases/download/llvmorg-{LLVM_VERSION}"
LLVM_LICENSE = (
    f"https://raw.githubusercontent.com/llvm/llvm-project/llvmorg-{LLVM_VERSION}/clang/LICENSE.TXT"
)

# Each target, and the LLVM archive its libclang comes from (None: the system's is used).
TARGETS = {
    "x86_64-linux": f"LLVM-{LLVM_VERSION}-Linux-X64.tar.xz",
    "aarch64-linux": f"LLVM-{LLVM_VERSION}-Linux-ARM64.tar.xz",
    "aarch64-macos": f"LLVM-{LLVM_VERSION}-macOS-ARM64.tar.xz",
    "x86_64-windows": f"clang+llvm-{LLVM_VERSION}-x86_64-pc-windows-msvc.tar.xz",
}

ROOT = Path(__file__).resolve().parent.parent


def is_windows(target):
    return target.endswith("-windows")


def is_macos(target):
    return target.endswith("-macos")


def lib_path(target):
    """Where the release keeps libclang, as `dz` looks for it (`bundled` in clang.rs)."""
    if is_windows(target):
        return "bin/libclang.dll"
    return "lib/libclang.dylib" if is_macos(target) else "lib/libclang.so"


def archive_name(target):
    return f"dazzle-{target}." + ("zip" if is_windows(target) else "tar.gz")


# ---------------------------------------------------------------------------------------
# llvm: fetch libclang and its headers


def keep(target, inner):
    """Where a member of the LLVM archive goes in the release, or None to skip it. `inner`
    is its path below the archive's top folder."""
    if is_windows(target):
        if inner == "bin/libclang.dll":
            return "bin/libclang.dll"
    elif is_macos(target):
        # The real file, with no versioned names beside it (unlike `libclang-cpp`'s). It needs
        # only libSystem, libc++ and libz, which every Mac has, and macOS 14 or newer.
        if inner == "lib/libclang.dylib":
            return "lib/libclang.dylib"
    elif re.fullmatch(r"lib/libclang\.so\.\d+(\.\d+)*", inner):
        # The real file; `libclang.so` and `libclang.so.23.1` are symlinks to it. `dz` looks
        # for the plain name, and loading by path does not care about the soname.
        return "lib/libclang.so"
    if re.fullmatch(r"lib/clang/\d+/include/.+", inner):
        return inner
    return None


def opened(url):
    """`url`, asked for again when the server is too busy to answer: one 503 from GitHub failed the
    build of a whole target."""
    for wait in (5, 20, 60, None):
        try:
            return urllib.request.urlopen(url)
        except urllib.error.URLError as e:
            if wait is None or (isinstance(e, urllib.error.HTTPError) and e.code < 500 and e.code != 429):
                raise
            print(f"{url}: {e}; asked again in {wait} s")
            time.sleep(wait)


def cmd_llvm(args):
    out = Path(args.out)
    archive = TARGETS[args.target]
    if archive is None:
        print(f"{args.target}: no libclang to bundle")
        out.mkdir(parents=True, exist_ok=True)
        return
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    url = f"{LLVM_RELEASES}/{archive}"
    print(f"streaming {url}")
    kept = 0
    with opened(url) as response:
        # `r|xz`: read as a stream, so the archive is never on disk whole.
        with tarfile.open(fileobj=response, mode="r|xz") as tar:
            for member in tar:
                if not member.isfile():
                    continue
                inner = member.name.split("/", 1)[-1]
                dest = keep(args.target, inner)
                if dest is None:
                    continue
                path = out / dest
                path.parent.mkdir(parents=True, exist_ok=True)
                with tar.extractfile(member) as src, open(path, "wb") as dst:
                    shutil.copyfileobj(src, dst)
                kept += 1
    lib = out / lib_path(args.target)
    if not lib.is_file():
        sys.exit(f"error: {archive} had no libclang")
    print(f"kept {kept} files")
    with opened(LLVM_LICENSE) as response:
        (out / "LICENSE-LLVM.txt").write_bytes(response.read())


# ---------------------------------------------------------------------------------------
# tcc: build TinyCC, the compiler a debug build uses when none is named (T-0347)

# TinyCC's `mob` branch, which is where it is developed: its last release, 0.9.27, is from
# 2017. Bump it deliberately; CI's bundled-TCC job builds `tests/run` with it.
TCC_COMMIT = "79ba990875c3c316f8cd06672896063e38f40887"
# GitHub's mirror of https://repo.or.cz/tinycc.git, the project's own, at the same commits.
TCC_REPO = "https://github.com/TinyCC/tinycc.git"

# The system's C library, where TCC looks for headers, `crt1.o` and `libc.so`. `configure`
# would bake in the paths of the machine that built it, Debian's multiarch ones on the
# release's Ubuntu, which Fedora and Arch do not have, so each distribution's are listed.
LINUX_TRIPLETS = {"x86_64-linux": "x86_64-linux-gnu", "aarch64-linux": "aarch64-linux-gnu"}


def tcc_configure_args(target):
    # Debian's and Ubuntu's multiarch folders, then Fedora's `lib64` (on both architectures),
    # then Arch's plain `lib`.
    triplet = LINUX_TRIPLETS[target]
    crt = [f"/usr/lib/{triplet}", "/usr/lib64", "/usr/lib"]
    libs = ["{B}", *crt, f"/lib/{triplet}", "/lib64", "/lib"]
    includes = ["{B}/include", f"/usr/include/{triplet}", "/usr/local/include", "/usr/include"]
    return [
        f"--crtprefix={':'.join(crt)}",
        f"--libpaths={':'.join(libs)}",
        f"--sysincludepaths={':'.join(includes)}",
    ]


def vcvars64():
    """Visual Studio's `vcvars64.bat`, found by `vswhere` as `dz` finds `cl.exe`."""
    vswhere = (
        Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
        / "Microsoft Visual Studio/Installer/vswhere.exe"
    )
    found = subprocess.run(
        [str(vswhere), "-latest", "-products", "*", "-requires",
         "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    bat = Path(found) / "VC/Auxiliary/Build/vcvars64.bat"
    if not found or not bat.is_file():
        sys.exit("error: building TCC on Windows needs Visual Studio's C++ tools")
    return bat


def remove_tree(path):
    """Deletes a folder, read-only files too, as git leaves its objects on Windows."""

    def writable(func, p, _):
        os.chmod(p, 0o700)
        func(p)

    if path.exists():
        shutil.rmtree(path, onerror=writable)


# MinGW-w64's headers, which the bundled TCC reads on Windows in place of its own (T-0720).
# TCC's are a 2005 snapshot, Windows Server 2003's API, with no `dinput.h`, `windowsx.h` or
# `strings.h`, so it built none of the examples with a window. MinGW-w64's are public
# domain, but for the Wine-derived ones (LGPL, marked in each) and the ZPL'd files beside
# them. Bump it deliberately; CI's bundled-TCC job builds every C example with the result.
MINGW_COMMIT = "819a6ec2ea87c19814b287e21d65e0dc7f05abba"  # the tag v12.0.0
# GitHub's mirror of https://sourceforge.net/p/mingw-w64/mingw-w64/, at the same commits.
MINGW_REPO = "https://github.com/mingw-w64/mingw-w64.git"

# What only the compiler can say, so TCC's own over MinGW-w64's, which are GCC's.
TCC_OWN_HEADERS = [
    "stdarg.h", "stddef.h", "float.h", "stdbool.h", "stdalign.h", "stdnoreturn.h",
    "stdatomic.h", "tgmath.h", "varargs.h", "tccdefs.h", "tcclib.h",
]

# Every system DLL a C library for Windows commonly links, whose `.def` TCC links it
# through: the runtime's own (kernel32, shell32) and what raylib, GLFW, RGFW, sokol and
# miniaudio name.
TCC_DLLS = [
    "kernel32", "shell32", "user32", "gdi32", "opengl32", "winmm", "ole32", "oleaut32",
    "dwmapi", "shcore", "imm32", "comdlg32", "advapi32", "hid", "setupapi", "dinput8", "dxgi",
    "d3d11", "version", "msvcrt", "ws2_32",
]


def fetch_mingw_headers(src):
    """MinGW-w64 at MINGW_COMMIT into `src`, its `mingw-w64-headers` folder alone. LF line
    endings whatever git's `autocrlf` says, so the edits below match line by line."""
    remove_tree(src)
    subprocess.run(["git", "init", "-q", str(src)], check=True)
    git = ["git", "-C", str(src), "-c", "core.autocrlf=false"]
    subprocess.run([*git, "sparse-checkout", "set", "mingw-w64-headers"], check=True)
    subprocess.run(
        [*git, "fetch", "-q", "--depth", "1", "--filter=blob:none", MINGW_REPO, MINGW_COMMIT],
        check=True,
    )
    subprocess.run([*git, "checkout", "-q", "FETCH_HEAD"], check=True)
    return src / "mingw-w64-headers"


def install_mingw_headers(headers, include):
    """What `make install` of MinGW-w64's headers lays out (its `Makefile.am`), configured for
    msvcrt.dll, which TCC links (its `msvcrt.def`), and Windows 10: no `.idl`s, as its
    default. The UCRT flavour would need TCC to link `ucrtbase.dll` and the
    `api-ms-win-crt-*` sets."""

    def put(folder, patterns, into=""):
        for pattern in patterns:
            for f in sorted((headers / folder).glob(pattern)):
                if f.is_file():
                    target = include / into / f.name
                    target.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(f, target)

    put("include", [f"*.{ext}" for ext in ["h", "c", "inl", "dlg", "h16", "hxx", "rh", "ver"]])
    put("crt", ["*.h", "*.inl"])
    put("crt/sys", ["*.h"], "sys")
    put("crt/sec_api", ["*.h"], "sec_api")
    put("crt/sec_api/sys", ["*.h"], "sec_api/sys")
    for sub in ["GL", "KHR", "gdiplus", "wrl", "wrl/wrappers", "psdk_inc"]:
        put(f"include/{sub}", ["*.h"], sub)
    put("ddk/include/ddk", ["*.h"], "ddk")
    # The two files `configure` writes: msvcrt's version (`--with-default-msvcrt=msvcrt`)
    # and Windows 10's, and the DDK, which is in.
    mingw = (headers / "crt/_mingw.h.in").read_text(encoding="latin-1")
    mingw = mingw.replace("@DEFAULT_MSVCRT_VERSION@", "0x700")
    mingw = mingw.replace("@DEFAULT_WIN32_WINNT@", "0xa00")
    if "@" in re.sub(r"@(file|brief|param|return)\b", "", mingw):
        sys.exit("error: _mingw.h.in has a substitution release.py does not make")
    write_header(include / "_mingw.h", mingw)
    ddk = (headers / "crt/sdks/_mingw_ddk.h.in").read_text(encoding="latin-1")
    write_header(include / "sdks/_mingw_ddk.h", re.sub(r"MINGW_HAS_DDK$", "1", ddk, flags=re.M))


def write_header(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="latin-1", newline="\n") as f:
        f.write(text)


def edit_header(include, name, pattern, replacement, why, count=None):
    """One edit to a MinGW-w64 header, which must match (`count` times, when given): a new
    release that moves the line stops the build rather than shipping a TCC that fails on it.
    The file says it was changed, and why, as MinGW-w64's licence asks."""
    path = include / name
    text = path.read_text(encoding="latin-1")
    changed, made = re.subn(pattern, replacement, text, flags=re.M)
    if made == 0 or (count is not None and made != count):
        sys.exit(f"error: {name} has {made} of `{pattern}` to change for TCC, not {count or 'any'}")
    notice = f"/* Changed for Dazzle's bundled TCC (tools/release.py, T-0720): {why} */\n"
    write_header(path, notice + changed)


def tcc_headers(dest, work):
    """TCC's `include/` on Windows: MinGW-w64's headers with TCC's compiler headers over
    them, Dazzle's compatibility layer (`tools/tcc/`) over both, and the edits TCC needs."""
    include = dest / "include"
    own = work / "tcc-own"
    remove_tree(own)
    own.mkdir(parents=True)
    for h in TCC_OWN_HEADERS:
        shutil.copy2(include / h, own / h)
    shutil.copytree(include / "tcc", own / "tcc")
    remove_tree(include)
    headers = fetch_mingw_headers(work / "mingw-src")
    install_mingw_headers(headers, include)
    licence = "\n\n".join(
        (headers.parent / f).read_text(encoding="latin-1") for f in ["COPYING", "DISCLAIMER.PD"]
    )
    remove_tree(headers.parent)
    shutil.copytree(own, include, dirs_exist_ok=True)
    remove_tree(own)
    # Ours passes TCC off as GCC while theirs is read (tools/tcc/_mingw.h says why).
    (include / "_mingw.h").rename(include / "_mingw_impl.h")
    for f in sorted((ROOT / "tools/tcc").glob("*.h")):
        shutil.copy2(f, include / f.name)

    edit_header(include, "_mingw_impl.h", r"^#ifndef __SIZEOF_INT128__$",
                "#if !defined(__SIZEOF_INT128__) && !defined(__TINYC__)",
                "TCC has no 128-bit integer, and warns of the mode that would make one.")
    edit_header(include, "_mingw_impl.h",
                r"^(void __cdecl (?:__MINGW_ATTRIB_NORETURN )?__(?:debugbreak|fastfail)\(.*\);)$",
                r"__MINGW_INTRIN_INLINE \1",
                "__debugbreak's and __fastfail's prototypes static, as their definitions are: "
                "intrin.h declares them again (see intrin-impl.h below).", count=2)
    edit_header(include, "_mingw_impl.h", r"\"int \{\$\}(3|0x29)\"(:(?=\)))?", r'"int $\1"',
                "their one instruction as TCC's assembler reads it.", count=2)
    edit_header(include, "winnt.h", r"^(# *include) <(x86intrin|emmintrin)\.h>",
                r"\1 <dz_tcc_intrin.h>",
                "its intrinsics from dz_tcc_intrin.h, not GCC's x86intrin.h and emmintrin.h, "
                "which are not shipped: their presence tells libraries such as miniaudio "
                "that SSE2 is there, and TCC has no SSE types.")
    # An intrinsic is always the translation unit's own, since TCC has no library of them,
    # and its prototype static as its definition is. Otherwise, after a plain prototype, a
    # static definition and a plain redeclaration (winbase.h has them, `_InterlockedAnd`
    # among them), TCC defines the function globally in every object, and the link fails.
    edit_header(include, "psdk_inc/intrin-impl.h", r"^#define __INTRINSICS_USEINLINE$",
                "#define __INTRINSICS_USEINLINE __MINGW_INTRIN_INLINE",
                "each intrinsic is inline and its prototype static, for a TCC linkage bug.")
    path = include / "psdk_inc/intrin-impl.h"
    lines = path.read_text(encoding="latin-1").split("\n")
    prolog = False
    for i, line in enumerate(lines):
        if prolog and not line.startswith("#"):
            lines[i] = "__INTRINSICS_USEINLINE " + line
        prolog = line.startswith("#if __INTRINSIC_PROLOG(")
    write_header(path, "\n".join(lines))
    edit_header(include, "_mingw_mac.h", r"^(#\s*define __mingw_ovr static) __cdecl$",
                r"\1 __inline__ __cdecl",
                "printf's and scanf's overloads inline for any compiler, as they are for GCC: "
                "TCC compiles a plain static function whether it is called or not, and with "
                "it its calls into MinGW's libmingwex, which TCC does not have.")
    edit_header(include, "math.h", r"^#ifndef __CRT__NO_INLINE$",
                "#if !defined(__CRT__NO_INLINE) && !defined(__TINYC__)",
                "its inline functions are x87 assembly TCC cannot take; TCC's tcc_libm.h, "
                "included at the end, has its own, and C99's constants as TCC spells them, "
                "not as libmingwex's variables.")
    edit_header(include, "math.h",
                r"^(#if !defined\(__CRT__NO_INLINE\) && !defined\(_UCRT\))"
                r"(\n  __CRT_INLINE float (?:__cdecl )?(?:frexpf|ldexpf) ?\()",
                r"\1 && !defined(__TINYC__)\2",
                "frexpf and ldexpf are tcc_libm.h's, which defines them too.", count=2)
    path = include / "math.h"
    write_header(path, path.read_text(encoding="latin-1") + (
        "\n#ifdef __TINYC__\n#include \"tcc/tcc_libm.h\"\n"
        "#undef NAN\n#undef HUGE_VALF\n#undef HUGE_VALL\n#undef INFINITY\n"
        "#define NAN (0.0F/0.0F)\n#define HUGE_VALF (1.0F/0.0F)\n"
        "#define HUGE_VALL (1.0L/0.0L)\n#define INFINITY (1.0F/0.0F)\n#endif\n"
    ))
    edit_header(include, "fltwinerror.h", r"^(#define FACILITY_USERMODE_FILTER_MANAGER 0x1f)$",
                "#ifndef FACILITY_USERMODE_FILTER_MANAGER\n\\1\n#endif",
                "winerror.h defines it first, which TCC warns of, as GCC does not in a system "
                "header; MinGW-w64's later releases have the same #ifndef.")
    edit_header(include, "malloc.h", r"^#ifdef __GNUC__$",
                "#if defined(__GNUC__) || defined(__TINYC__)",
                "alloca and _alloca as TCC builds them in, not a function.")
    edit_header(include, "malloc.h", r"__builtin_alloca\(\(x\)\)", "alloca((x))",
                "TCC's alloca in place of GCC's builtin.")
    # SDL's SDL_cpuinfo.h includes intrin.h, whose prototype of _alloca meets malloc.h's macro.
    edit_header(include, "intrin.h", r"^#ifdef __GNUC__\n#undef _alloca\n"
                r"#define _alloca\(x\) __builtin_alloca\(\(x\)\)$",
                "#if defined(__GNUC__) || defined(__TINYC__)\n#undef _alloca\n"
                "#define _alloca(x) alloca((x))",
                "_alloca as TCC builds it in, not a function.")
    edit_header(include, "intrin.h", r"^#include <psdk_inc/intrin-impl\.h>$",
                "#include <psdk_inc/intrin-impl.h>\n#include <dz_tcc_intrin.h>",
                "the intrinsics GCC's own headers give, from dz_tcc_intrin.h.", count=1)
    edit_header(include, "intrin.h",
                r"^ *__MACHINE\w+\([\w ]*\b(?:_mm_[mls]fence|_mm_[gs]etcsr|_mm_pause|_mm_clflush"
                r"|_m_prefetchw|__rdtsc)\(.*\n", "",
                "no prototypes of what dz_tcc_intrin.h defines, static.", count=9)
    edit_header(include, "stdlib.h", r"^  __MINGW_EXTENSION (__int64 __cdecl _abs64\(__int64\);)$",
                # `__extension__` first: libclang reads this header as C++ too, and refuses it later.
                r"  __MINGW_EXTENSION __MINGW_INTRIN_INLINE \1",
                "_abs64's prototype static, as its definition is: intrin.h declares it again.",
                count=1)
    edit_header(include, "stdlib.h", r"__builtin_llabs\(x\)", "x < 0 ? -x : x",
                "TCC has no builtin of it.", count=1)

    # Beside LICENSE-TCC.txt, at the top of the release: `dest` is its `lib/tcc/`.
    (dest.parent.parent / "LICENSE-MinGW-w64.txt").write_text(
        "lib/tcc/include/ holds MinGW-w64's headers, at\n"
        f"{MINGW_REPO[: -len('.git')]}/tree/{MINGW_COMMIT}/mingw-w64-headers\n"
        "(the project's own repository is https://sourceforge.net/p/mingw-w64/mingw-w64/),\n"
        "with TinyCC's own compiler headers (stdarg.h, stddef.h, ...) and Dazzle's (_mingw.h,\n"
        "vadefs.h, mm_malloc.h, dz_tcc_intrin.h) over them. The files Dazzle changed say so on\n"
        "their first line. Most of MinGW-w64's headers are in the public domain; those from Wine\n"
        "say so in their text and are under the GNU Lesser General Public License 2.1 or later,\n"
        "which LICENSE-TCC.txt holds; the rest are under the Zope Public License 2.1, below.\n\n"
        + licence
    )


def tcc_runtime_extras(dest, work):
    """`libtcc1.a` again, with `tools/tcc/dzcompat.c` in it: what MinGW-w64's headers ask of
    the C runtime that msvcrt.dll does not export, and GCC finds in MinGW's own libraries."""
    tcc = dest / "tcc.exe"
    lib = dest / "lib" / "libtcc1.a"
    objects = work / "libtcc1-objects"
    remove_tree(objects)
    objects.mkdir(parents=True)
    subprocess.run([str(tcc), "-ar", "x", str(lib)], cwd=objects, check=True)
    subprocess.run([str(tcc), "-c", str(ROOT / "tools/tcc/dzcompat.c"), "-o", "dzcompat.o"],
                   cwd=objects, check=True)
    lib.unlink()
    members = sorted(p.name for p in objects.glob("*.o"))
    subprocess.run([str(tcc), "-ar", "rcs", str(lib), *members], cwd=objects, check=True)
    remove_tree(objects)


def tcc_bitfields(src):
    """One change to TCC: under `-mms-bitfields`, which `dz` passes where a library is a DLL
    (T-0779), a `bool` bit-field shares its byte with an 8-bit one beside it. MSVC and clang
    let fields share when their types have one size; TCC asked for the same type."""
    path = src / "tccgen.c"
    text = path.read_text(encoding="utf-8")
    line = "\t\tbt = f->type.t & VT_BTYPE;\n\t\tif ((bit_pos + bit_size > size * 8)\n"
    if text.count(line) != 1:
        sys.exit("error: tccgen.c has no struct_layout to change (tools/release.py, tcc_bitfields)")
    first, rest = line.split("\n", 1)
    note = "\t\t/* Changed for Dazzle: MSVC compares the types' sizes. */\n"
    fixed = f"{first}\n{note}\t\tif (bt == VT_BOOL)\n\t\t    bt = VT_BYTE;\n{rest}"
    path.write_text(text.replace(line, fixed), encoding="utf-8", newline="\n")


def tcc_stack_args(src):
    """Another, on x86-64 Linux: a struct aligned past 16 bytes and passed by value arrives as it
    was sent. The function rounded where it looks for one up to its alignment, and its caller,
    which aligns the stack to 16, put it at the next 16, so every field was read from beside it
    (T-0982)."""
    path = src / "x86_64-gen.c"
    text = path.read_text(encoding="utf-8")
    line = "        *palign = (align + 7) & ~7;\n"
    if text.count(line) != 1:
        sys.exit("error: x86_64-gen.c has no argument to align (tools/release.py, tcc_stack_args)")
    note = "        /* Changed for Dazzle: the caller aligns the stack to 16 and no further. */\n"
    fixed = f"{line}{note}        if (*palign > 16)\n            *palign = 16;\n"
    path.write_text(text.replace(line, fixed), encoding="utf-8", newline="\n")


def cmd_tcc(args):
    """Builds TinyCC at TCC_COMMIT into `<out>/lib/tcc/`, laid out as `dz` looks for it
    (`toolchain::bundled_tcc`) and as TCC finds its own files when `dz` passes it `-B`: on
    Windows `tcc.exe`, `libtcc.dll`, `include/` (MinGW-w64's headers, `tcc_headers`) and
    `lib/` (`libtcc1.a` and the `.def` files it links the system's DLLs through); elsewhere
    `tcc`, `include/` and `libtcc1.a`. Their licences go beside the others."""
    out = Path(args.out)
    if out.exists():
        shutil.rmtree(out)
    if args.target not in LINUX_TRIPLETS and not is_windows(args.target):
        # TinyCC targets macOS, but its Mach-O output has no thread-local storage, which
        # every Dazzle program's runtime uses (T-0347 has the evidence). macOS builds with
        # Xcode's clang, which comes with the SDK and the libclang a build needs there.
        print(f"{args.target}: no TCC to bundle")
        out.mkdir(parents=True)
        return
    dest = (out / "lib" / "tcc").resolve()
    # Beside `out` rather than in a temporary folder, which Python cannot always delete on
    # Windows: git leaves its objects read-only.
    src = out.with_name(out.name + "-src").resolve()
    remove_tree(src)
    subprocess.run(["git", "init", "-q", str(src)], check=True)
    git = ["git", "-C", str(src)]
    subprocess.run([*git, "fetch", "-q", "--depth", "1", TCC_REPO, TCC_COMMIT], check=True)
    subprocess.run([*git, "checkout", "-q", "FETCH_HEAD"], check=True)
    if is_windows(args.target):
        # Built by MSVC, in the environment its `vcvars64.bat` sets, as `dz` finds it with no
        # Developer Prompt (`toolchain.rs`); then TCC builds its own `libtcc1.a`, and `-i`
        # installs the result where `dz` looks for it. A script of its own, since `cmd /c`
        # mangles a line with more than one quoted path; `vcvars64.bat` may change folder, so
        # the build is run from its own after it, and by path: `cmd` looks in the current
        # folder only where `NoDefaultCurrentDirectoryInExePath` is unset.
        win32 = src / "win32"
        tcc_bitfields(src)
        script = src / "dz-build.bat"
        script.write_text(
            f'@call "{vcvars64()}" >nul || exit /b 1\n'
            f'@cd /d "{win32}" || exit /b 1\n'
            f'@call .\\build-tcc.bat -c cl -t x86_64 -i "{dest}"\n'
        )
        subprocess.run(["cmd", "/c", str(script)], cwd=win32, check=True)
        for extra in ["doc", "examples", "libtcc"]:
            shutil.rmtree(dest / extra, ignore_errors=True)
        work = out.with_name(out.name + "-work").resolve()
        tcc_headers(dest, work)
        tcc_runtime_extras(dest, work)
        remove_tree(work)
        # TCC links a DLL through a `.def` of its exports, and ships Windows Server 2003's,
        # without the SRW locks and condition variables the runtime's threads use, and few
        # DLLs. Its `-impdef` writes them from the DLLs of the Windows that builds the release,
        # which Dazzle's oldest supported one, Windows 10, has the calls of.
        system32 = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32"
        for dll in TCC_DLLS:
            subprocess.run(
                [str(dest / "tcc.exe"), "-impdef", str(system32 / f"{dll}.dll"),
                 "-o", str(dest / "lib" / f"{dll}.def")],
                check=True,
            )
    else:
        tcc_stack_args(src)
        subprocess.run(["./configure", *tcc_configure_args(args.target)], cwd=src, check=True)
        jobs = f"-j{os.cpu_count() or 2}"
        subprocess.run(["make", jobs, "tcc", "libtcc1.a"], cwd=src, check=True)
        dest.mkdir(parents=True)
        shutil.copy2(src / "tcc", dest / "tcc")
        shutil.copy2(src / "libtcc1.a", dest / "libtcc1.a")
        shutil.copytree(src / "include", dest / "include")
    licence = (src / "COPYING").read_text()
    remove_tree(src)
    (out / "LICENSE-TCC.txt").write_text(
        "TinyCC, in lib/tcc/, is under the GNU Lesser General Public License 2.1, below.\n"
        f"Its source is {TCC_REPO[: -len('.git')]}/tree/{TCC_COMMIT}\n"
        "(the project's own repository is https://repo.or.cz/tinycc.git).\n"
        + ("Changed for Dazzle: in struct_layout, in tccgen.c, a bool bit-field counts as an\n"
           "8-bit one under -mms-bitfields; tcc_bitfields in Dazzle's tools/release.py makes the\n"
           "change.\n" if is_windows(args.target) else
           "Changed for Dazzle: in classify_x86_64_arg, in x86_64-gen.c, an argument on the stack\n"
           "is aligned to 16 bytes at the most; tcc_stack_args in Dazzle's tools/release.py makes\n"
           "the change.\n") +
        "It is a program of its own, which dz runs; replacing it with another build of TinyCC\n"
        "is replacing the files in lib/tcc/.\n\n" + licence
    )
    exe = dest / ("tcc.exe" if is_windows(args.target) else "tcc")
    subprocess.run([str(exe), "-v"], check=True)


# ---------------------------------------------------------------------------------------
# package: dz + libclang into one archive


def cmd_package(args):
    target = args.target
    name = f"dazzle-{target}"
    stage = Path(args.out) / name
    if stage.exists():
        shutil.rmtree(stage)
    (stage / "bin").mkdir(parents=True)
    exe = "dz.exe" if is_windows(target) else "dz"
    shutil.copy2(args.dz, stage / "bin" / exe)
    for bundled in [Path(args.llvm), Path(args.tcc)]:
        if bundled.is_dir():
            shutil.copytree(bundled, stage, dirs_exist_ok=True)
    lib = stage / "lib" / "libclang.so"
    if lib.exists() and shutil.which("strip"):
        # LLVM ships it with its symbol table; dropping that is 14 MB nobody needs.
        subprocess.run(["strip", "--strip-unneeded", str(lib)], check=True)
    shutil.copy2(ROOT / "LICENSE", stage / "LICENSE")
    if not is_windows(target):
        (stage / "bin" / exe).chmod(0o755)

    out = Path(args.out) / archive_name(target)
    if is_windows(target):
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
            for path in sorted(stage.rglob("*")):
                if path.is_file():
                    z.write(path, path.relative_to(stage.parent).as_posix())
    else:
        with tarfile.open(out, "w:gz", compresslevel=6) as tar:
            tar.add(stage, arcname=name)
    print(f"{out}  {out.stat().st_size / 1e6:.1f} MB")


# ---------------------------------------------------------------------------------------
# smoke: unpack an archive and build a program with it

HELLO_TOML = """[module]
name    = "hello"
sources = ["src/**/*.dz"]

[dependencies]
std = { open = true }

[build]
output = "executable"
"""

# `println!` reaches the standard library, which imports `stdlib.h` through libclang, so
# this one program proves the bundled libclang loads and finds its headers.
#
# It is held to the language as it is by `the_release_smoke_program_compiles` in
# crates/dz/tests/run.rs, since this runs only when a release is cut: until r135 it bound
# each `String` by value, which v0.2.0's first release run found to be a copy (DZ0403).
HELLO_DZ = """on start() {
    let mut names = List<String>()
    names.push(String::from("Dazzle"))
    for &name in names {
        println!("hello from {}", name)
    }
}
"""


def cmd_smoke(args):
    archive = Path(args.archive).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        if archive.suffix == ".zip":
            with zipfile.ZipFile(archive) as z:
                z.extractall(tmp)
        else:
            with tarfile.open(archive) as tar:
                if hasattr(tarfile, "data_filter"):
                    tar.extractall(tmp, filter="data")
                else:
                    tar.extractall(tmp)
        (top,) = tmp.iterdir()
        dz = top / "bin" / ("dz.exe" if os.name == "nt" else "dz")
        if os.name != "nt":
            # zipfile and older tarfile drop the mode; a real install keeps it.
            dz.chmod(0o755)
        project = tmp / "hello"
        (project / "src").mkdir(parents=True)
        (project / "dazzle.toml").write_text(HELLO_TOML)
        (project / "src" / "main.dz").write_text(HELLO_DZ)

        # The machine's own libclang must not be what makes this pass, nor a C compiler named
        # in the environment what the C build uses.
        env = {k: v for k, v in os.environ.items() if k not in ("LIBCLANG_PATH", "DZ_CC")}
        if args.no_compiler:
            # The test is only worth its name if the machine really has none: the workflow
            # moved them away, and one it missed would make this pass for the wrong reason.
            found = [c for c in ("cl", "clang", "clang-cl", "gcc", "cc") if shutil.which(c)]
            if found:
                sys.exit(f"error: a C compiler is still on PATH: {[shutil.which(c) for c in found]}")
        run([str(dz), "--version"], env)
        # By Cranelift, which makes a debug build that names no backend (D-0285), and then through
        # C, which the bundled TCC compiles where the archive has one: the build's stamp names the
        # compiler it used (`fresh.rs`).
        for how in ([], ["--backend", "c"]):
            result = run([str(dz), "run", *how, str(project)], env)
            if "hello from Dazzle" not in result.stdout:
                sys.exit("error: the smoke program did not print its greeting")
            if not how and not (project / "build" / "clif" / "obj" / "program.o").is_file():
                sys.exit("error: a debug build was not made by Cranelift")
        projects = [project]
        if args.no_compiler:
            # What a new user types first (T-0347's "done when").
            fresh = tmp / "fresh"
            run([str(dz), "new", str(fresh)], env)
            run([str(dz), "run", str(fresh)], env)
            run([str(dz), "run", "--backend", "c", str(fresh)], env)
            projects.append(fresh)
            if os.name == "nt":
                windows_header(dz, tmp, env)
        if (top / "lib" / "tcc").is_dir():
            for p in projects:
                stamps = (p / "build" / "c" / "obj" / "dz").glob("build-*.stamp")
                used = [l for s in stamps for l in s.read_text().splitlines() if l.startswith("cxx ")]
                if not any("tcc" in line for line in used):
                    sys.exit(f"error: the C build did not use the bundled TCC: {used}")
        if args.web:
            web_smoke(dz, Path(args.web), tmp, env)
    print("smoke test passed")


def windows_header(dz, tmp, env):
    """Imports `windows.h` where there is no Visual Studio, so from TinyCC's own copy of
    MinGW-w64's headers, which libclang reads as C++ and TinyCC as C (T-1451)."""
    project = tmp / "winheader"
    (project / "src").mkdir(parents=True)
    (project / "dazzle.toml").write_text(
        "[module]\nname = \"winheader\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n"
        "w = { cpp = \"w\" }\n\n[build]\noutput = \"executable\"\n\n[cpp.libs.w]\nroot = \"vendor\"\ninclude_dirs = [\".\"]\n"
        "import = [\"w.h\"]\n"
    )
    (project / "vendor").mkdir()
    (project / "vendor" / "w.h").write_text(
        "#include <windows.h>\nstatic inline int w_screen(void) { return GetSystemMetrics(SM_CXSCREEN) >= 0; }\n"
        # Two functions that our `_mingw.h` writes out for TinyCC, which linked neither (T-1661).
        "static inline int w_swapped(void) {\n    LONG a = 1;\n    LONG was = InterlockedExchange(&a, 5);\n"
        "    return was == 1 && InterlockedCompareExchange(&a, 7, 5) == 5 && a == 7;\n}\n"
        "#pragma comment(lib, \"user32\")\n"
    )
    (project / "src" / "main.dz").write_text(
        "on start() {\n    println!(\"windows.h {} {}\", unsafe { w::w_screen() }, unsafe { w::w_swapped() })\n}\n"
    )
    for how in ([], ["--backend", "c"]):
        if "windows.h 1 1" not in run([str(dz), "run", *how, str(project)], env).stdout:
            sys.exit("error: windows.h was not read")


def web_smoke(dz, source, tmp, env):
    """Builds `source`, a `tests/run` program whose C++ header includes the standard
    library, for the web with Emscripten (on PATH), runs it with Node, and holds its output
    to its expected one. Emscripten's libc++ is read only by a libclang as new as
    `dz_cppimport::WEB_LIBCLANG` (T-0661), so this proves the archive's own is the one that
    read it: on macOS, where the host's headers are read by Xcode's, older one."""
    project = tmp / source.name
    shutil.copytree(source, project)
    shutil.rmtree(project / "build", ignore_errors=True)
    built = run([str(dz), "build", "--target", "web", str(project)], env)
    page = next(
        (l[len("built "):].strip() for l in built.stdout.splitlines()
         if l.startswith("built ") and l.strip().endswith(".html")),
        None,
    )
    if page is None:
        sys.exit("error: the web build named no page")
    # The page is `index.html` (T-0674); the program is the one `.js` beside it.
    script = next((Path.cwd() / page).parent.glob("*.js"), None)
    if script is None:
        sys.exit("error: the web build left no program beside its page")
    result = subprocess.run(
        ["node", str(script)], cwd=project, capture_output=True, text=True, env=env
    )
    print(f"$ node {script}\n{result.stdout}{result.stderr}", end="")
    expected = project / "expected.web.txt"
    if not expected.is_file():
        expected = project / "expected.txt"
    want = expected.read_text().replace("\r\n", "\n")
    if result.returncode != 0 or result.stdout.replace("\r\n", "\n") != want:
        sys.exit(f"error: {source.name} did not print {expected.name} on the web")


def run(cmd, env):
    result = subprocess.run(cmd, env=env, capture_output=True, text=True)
    print(f"$ {' '.join(cmd)}\n{result.stdout}{result.stderr}", end="")
    if result.returncode != 0:
        sys.exit(f"error: exit code {result.returncode}")
    return result


# ---------------------------------------------------------------------------------------
# sums: the checksum file the installers verify against


def cmd_sums(args):
    lines = []
    for path in sorted(Path(args.dir).iterdir()):
        if path.is_file() and path.name != "SHA256SUMS":
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            lines.append(f"{digest}  {path.name}\n")
    (Path(args.dir) / "SHA256SUMS").write_text("".join(lines))
    print("".join(lines), end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("llvm", help="fetch libclang and clang's headers for a target")
    p.add_argument("--target", choices=TARGETS, required=True)
    p.add_argument("--out", required=True)
    p = sub.add_parser("tcc", help="build TinyCC for a target, laid out as dz finds it")
    p.add_argument("--target", choices=TARGETS, required=True)
    p.add_argument("--out", required=True)
    p = sub.add_parser("package", help="put dz, libclang and TCC into the release archive")
    p.add_argument("--target", choices=TARGETS, required=True)
    p.add_argument("--dz", required=True)
    p.add_argument("--llvm", required=True)
    p.add_argument("--tcc", required=True)
    p.add_argument("--out", required=True)
    p = sub.add_parser("smoke", help="unpack an archive and build a program with it")
    p.add_argument("archive")
    p.add_argument(
        "--no-compiler",
        action="store_true",
        help="fail if a C compiler is on PATH, and also run `dz new` then `dz run`",
    )
    p.add_argument(
        "--web",
        metavar="PROJECT",
        help="also build PROJECT for the web with the emcc on PATH and run it with node",
    )
    p = sub.add_parser("sums", help="write SHA256SUMS for every file in a folder")
    p.add_argument("dir")
    args = parser.parse_args()
    commands = {
        "llvm": cmd_llvm,
        "tcc": cmd_tcc,
        "package": cmd_package,
        "smoke": cmd_smoke,
        "sums": cmd_sums,
    }
    commands[args.command](args)


if __name__ == "__main__":
    main()
