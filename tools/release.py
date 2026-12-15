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
      lib/tcc/                   TinyCC, which a C build for debugging uses when no compiler
                                 is named (T-0347; Linux and Windows: on macOS TinyCC has no
                                 thread-local storage)
      LICENSE, LICENSE-LLVM.txt, LICENSE-TCC.txt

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
    with urllib.request.urlopen(url) as response:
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
    with urllib.request.urlopen(LLVM_LICENSE) as response:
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


def cmd_tcc(args):
    """Builds TinyCC at TCC_COMMIT into `<out>/lib/tcc/`, laid out as `dz` looks for it
    (`toolchain::bundled_tcc`) and as TCC finds its own files when `dz` passes it `-B`: on
    Windows `tcc.exe`, `libtcc.dll`, `include/` (with its Windows API headers) and `lib/`
    (`libtcc1.a` and the `.def` files it links the system's DLLs through); elsewhere `tcc`,
    `include/` and `libtcc1.a`. Its licence goes beside the others."""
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
        script = src / "dz-build.bat"
        script.write_text(
            f'@call "{vcvars64()}" >nul || exit /b 1\n'
            f'@cd /d "{win32}" || exit /b 1\n'
            f'@call .\\build-tcc.bat -c cl -t x86_64 -i "{dest}"\n'
        )
        subprocess.run(["cmd", "/c", str(script)], cwd=win32, check=True)
        for extra in ["doc", "examples", "libtcc"]:
            shutil.rmtree(dest / extra, ignore_errors=True)
        # TCC links a DLL through a `.def` of its exports, and ships Windows Server 2003's
        # `kernel32.def`, without the SRW locks and condition variables the runtime's threads
        # use, and no `shell32.def` (`CommandLineToArgvW`). Its `-impdef` writes them from the
        # DLLs of the Windows that builds the release, which Dazzle's oldest supported one,
        # Windows 10, has the runtime's calls of.
        system32 = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32"
        for dll in ["kernel32", "shell32"]:
            subprocess.run(
                [str(dest / "tcc.exe"), "-impdef", str(system32 / f"{dll}.dll"),
                 "-o", str(dest / "lib" / f"{dll}.def")],
                check=True,
            )
    else:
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
HELLO_DZ = """fn main() {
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
        # Through C, the default, which a debug build compiles with the bundled TCC where the
        # archive has one: the build's stamp names the compiler it used (`fresh.rs`).
        result = run([str(dz), "run", str(project)], env)
        if "hello from Dazzle" not in result.stdout:
            sys.exit("error: the smoke program did not print its greeting")
        projects = [project]
        if args.no_compiler:
            # What a new user types first (T-0347's "done when").
            fresh = tmp / "fresh"
            run([str(dz), "new", str(fresh)], env)
            run([str(dz), "run", str(fresh)], env)
            projects.append(fresh)
        if (top / "lib" / "tcc").is_dir():
            for p in projects:
                stamps = (p / "build" / "c" / "obj" / "dz").glob("build-*.stamp")
                used = [l for s in stamps for l in s.read_text().splitlines() if l.startswith("cxx ")]
                if not any("tcc" in line for line in used):
                    sys.exit(f"error: the C build did not use the bundled TCC: {used}")
        if args.web:
            web_smoke(dz, Path(args.web), tmp, env)
    print("smoke test passed")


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
