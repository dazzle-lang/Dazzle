// Run the WebAssembly `dz`, which the website's playground serves, over an empty folder and
// a small project:
//
//     node tools/wasm_smoke.mjs target/wasm32-wasip1/debug/dz.wasm
//
// Building it is not enough. Some of Rust's `std` compiles for WASI and panics when called
// (`env::temp_dir`, `process::id`), which only running it shows.

import { closeSync, existsSync, mkdirSync, mkdtempSync, openSync } from "node:fs";
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { WASI } from "node:wasi";

const wasm = process.argv[2];
if (!wasm) {
  console.error("usage: node tools/wasm_smoke.mjs <dz.wasm>");
  process.exit(2);
}
const module = await WebAssembly.compile(readFileSync(wasm));
const scratch = mkdtempSync(join(tmpdir(), "dz-wasm-"));

// The playground's manifest, which names its one file rather than matching a pattern.
const MANIFEST = `[module]
name = "playground"
sources = ["src/main.dz"]

[dependencies]
std = { open = true }

[build]
output = "executable"
`;
const SOURCE = `fn main() {
    println!("{}", greeting("world"))
}

fn greeting(name: &str) -> String {
    return format!("Hello, {}!", name)
}
`;

const empty = join(scratch, "empty");
const project = join(scratch, "project");
const broken = join(scratch, "broken");
mkdirSync(empty);
for (const [dir, source] of [
  [project, SOURCE],
  [broken, 'fn main() {\n    let n: i32 = "x"\n}\n'],
]) {
  mkdirSync(join(dir, "src"), { recursive: true });
  writeFileSync(join(dir, "dazzle.toml"), MANIFEST);
  writeFileSync(join(dir, "src", "main.dz"), source);
}

// `dz` with `dir` as both `/p` and its working directory: its exit code and what it wrote.
function dz(dir, args) {
  const out = join(scratch, "out");
  const fd = openSync(out, "w");
  const wasi = new WASI({
    version: "preview1",
    args: ["dz", ...args],
    env: {},
    preopens: { "/p": dir, ".": dir },
    stdout: fd,
    stderr: fd,
    returnOnExit: true,
  });
  let code;
  try {
    code = wasi.start(new WebAssembly.Instance(module, wasi.getImportObject()));
  } catch (e) {
    code = `a trap: ${e.message}`;
  }
  closeSync(fd);
  return { code, text: readFileSync(out, "utf8") };
}

let failed = 0;
function expect(dir, args, code, says = "") {
  const got = dz(dir, args);
  const ok = got.code === code && got.text.includes(says);
  console.log(`${ok ? "ok  " : "FAIL"}  dz ${args.join(" ")}`);
  if (!ok) {
    failed += 1;
    console.log(`      exit ${got.code}, expected ${code} saying ${JSON.stringify(says)}`);
    console.log(got.text);
  }
}

expect(empty, ["--version"], 0, "dz ");
// What the playground asks, in its own words.
expect(project, ["fmt", "--stdout", "/p/src/main.dz"], 0, SOURCE);
expect(project, ["cpp", "/p", "--no-line-directives"], 0, "generated ");
if (!existsSync(join(project, "build", "cpp", "playground.cpp"))) {
  console.log("FAIL  dz cpp wrote no playground.cpp");
  failed += 1;
}
expect(broken, ["cpp", "/p", "--no-line-directives"], 1, "error[DZ0501]");
expect(project, ["check", "/p"], 0, "checked ");
expect(project, ["explain", "DZ0501"], 0, "DZ0501");
expect(project, ["api", "--path", "/p", "File::read_text"], 0, "pub fn read_text");
expect(project, ["query", "--path", "/p", "references", "greeting"], 0, "2 places");
expect(project, ["rename", "--path", "/p", "--dry-run", "greeting", "hello"], 0, "would change 2");
// No temporary folder to stand an empty project up in: an error, not a trap.
expect(empty, ["api", "File"], 1, "no project here");

rmSync(scratch, { recursive: true, force: true });
process.exit(failed ? 1 : 0);
