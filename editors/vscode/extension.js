// The Dazzle extension: registers the language, runs `dz lsp` (spec §17.4), and runs and
// debugs projects.
//
// Everything that understands Dazzle lives in the compiler. This file only finds the `dz`
// binary, starts it, restarts it when it is rebuilt, hands `dz run` to a task, and hands a
// `dz build` to a native debugger.
'use strict';

const cp = require('child_process');
const fs = require('fs');
const path = require('path');
const vscode = require('vscode');
const { LanguageClient, TransportKind } = require('vscode-languageclient/node');

const EXE = process.platform === 'win32' ? 'dz.exe' : 'dz';

/** This extension until it was on the Marketplace, where another has the name `dazzle`. */
const OLD_ID = 'dazzle-lang.dazzle';

let client;
let output;
let rebuildWatcher;

/**
 * The `dz` to run: the setting, then a build in a workspace folder, then `PATH`. Of a debug
 * and a release build, the one built last: the debug one was taken first, so a release
 * build made to speed the editor up was never run while any debug build existed, and a
 * debug `dz` analyses many times slower.
 */
function locateServer() {
  const configured = vscode.workspace.getConfiguration('dazzle').get('server.path');
  if (configured) {
    const folder = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath ?? '';
    return configured.replace('${workspaceFolder}', folder);
  }
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    let newest;
    for (const profile of ['release', 'debug']) {
      const candidate = path.join(folder.uri.fsPath, 'target', profile, EXE);
      let built;
      try {
        built = fs.statSync(candidate).mtimeMs;
      } catch {
        continue;
      }
      if (!newest || built > newest.built) newest = { candidate, built };
    }
    if (newest) return newest.candidate;
  }
  return 'dz';
}

/**
 * Run a copy of the binary rather than the binary itself. Windows will not let a running
 * executable be replaced, so running target/debug/dz.exe directly would make every
 * `cargo build` of the compiler fail for as long as the editor is open.
 *
 * Only a build is copied. An installed `dz` finds what it comes with, libclang above all, by
 * where it is itself, and `dz upgrade` replaces one that is running.
 */
function stage(context, source) {
  if (!path.isAbsolute(source) || !fs.existsSync(source)) return source;
  if (!isCargoBuild(source)) return source;
  try {
    const dir = context.globalStorageUri.fsPath;
    fs.mkdirSync(dir, { recursive: true });
    for (const old of fs.readdirSync(dir)) {
      const owner = /^dz-server-(\d+)-/.exec(old);
      // Another window's, which its server runs and starts again from: Windows keeps a running
      // file, and Linux and macOS let it be deleted.
      if (!old.startsWith('dz-server-') || (owner && isRunning(Number(owner[1])))) continue;
      try {
        fs.unlinkSync(path.join(dir, old));
      } catch {
        // Still running; it is cleaned up next time.
      }
    }
    const staged = path.join(dir, `dz-server-${process.pid}-${Date.now()}${path.extname(source)}`);
    fs.copyFileSync(source, staged);
    return staged;
  } catch (e) {
    output.appendLine(`could not copy ${source} (${e.message}); running it in place`);
    return source;
  }
}

/** Whether another process `pid`, a window's, is still there. This one's old copies are done with. */
function isRunning(pid) {
  if (pid === process.pid) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return e.code === 'EPERM';
  }
}

/** Whether `file` is what `cargo build` makes: `target/debug/dz`, `target/<triple>/release/dz`. */
function isCargoBuild(file) {
  return fs.existsSync(path.join(path.dirname(file), `${path.parse(file).name}.d`));
}

async function start(context) {
  const source = locateServer();
  const command = stage(context, source);
  output.appendLine(command === source ? `starting ${source}` : `starting ${source} (as ${command})`);

  client = new LanguageClient(
    'dazzle',
    'Dazzle',
    { command, args: ['lsp'], transport: TransportKind.stdio },
    {
      documentSelector: [{ scheme: 'file', language: 'dazzle' }],
      outputChannel: output,
      // Read once by the server as it starts, which is why changing one restarts it.
      initializationOptions: {
        inlayHints: { drops: vscode.workspace.getConfiguration('dazzle').get('inlayHints.drops', true) },
      },
      synchronize: {
        // A new file or a changed manifest can change what a project contains, and a C or C++
        // header what `import c` and `import cpp` read from it.
        fileEvents: vscode.workspace.createFileSystemWatcher(
          '**/{dazzle.toml,*.dz,*.h,*.hh,*.hpp,*.hxx,*.inl}',
        ),
      },
    },
  );
  try {
    await client.start();
  } catch (e) {
    client = undefined;
    if (source === 'dz' && !onPath('dz')) {
      askToInstall();
    } else {
      vscode.window.showErrorMessage(`Dazzle: could not start the language server "${source}": ${e.message ?? e}.`);
    }
  }
  watchForRebuild(context, source);
}

/** Nothing named a `dz` and none is on `PATH`: whoever has only the extension needs Dazzle too. */
async function askToInstall() {
  const install = 'Install Dazzle';
  const settings = 'Set Its Path';
  const chosen = await vscode.window.showErrorMessage(
    'Dazzle is not installed, or `dz` is not on your PATH. Errors, completion and running need it. ' +
      'Once it is installed, restart VS Code.',
    install,
    settings,
  );
  if (chosen === install) vscode.env.openExternal(vscode.Uri.parse('https://dazzle-lang.github.io/start/install/'));
  if (chosen === settings) vscode.commands.executeCommand('workbench.action.openSettings', 'dazzle.server.path');
}

/**
 * The old extension and this one have the same commands, which VS Code registers once, so one of
 * the two would fail. This one leaves the work to the old one until it is gone.
 */
async function askToRemoveOld() {
  const remove = 'Uninstall the Old One';
  const chosen = await vscode.window.showWarningMessage(
    'Two Dazzle extensions are installed. "Dazzle Language" takes the place of "Dazzle".',
    remove,
  );
  if (chosen !== remove) return;
  await vscode.commands.executeCommand('workbench.extensions.uninstallExtension', OLD_ID);
  await vscode.commands.executeCommand('workbench.action.reloadWindow');
}

async function restart(context) {
  if (client) {
    const old = client;
    client = undefined;
    try {
      await old.stop();
    } catch {
      // It may already have exited.
    }
  }
  await start(context);
}

/** Restart when `cargo build` replaces the binary, so the editor always runs the latest compiler. */
function watchForRebuild(context, source) {
  rebuildWatcher?.close();
  rebuildWatcher = undefined;
  if (!vscode.workspace.getConfiguration('dazzle').get('server.restartOnRebuild')) return;
  if (!path.isAbsolute(source) || !fs.existsSync(source)) return;
  // A build of the other profile is watched too, since the newer of the two is the one run:
  // a release build made while the debug one runs takes its place.
  const dirs = [path.dirname(source)];
  const target = path.dirname(dirs[0]);
  if (path.basename(target) === 'target' && ['debug', 'release'].includes(path.basename(dirs[0]))) {
    const other = path.join(target, path.basename(dirs[0]) === 'debug' ? 'release' : 'debug');
    if (fs.existsSync(other)) dirs.push(other);
  }
  let timer;
  const watchers = [];
  for (const dir of dirs) {
    try {
      watchers.push(
        fs.watch(dir, (_event, name) => {
          if (name !== path.basename(source)) return;
          clearTimeout(timer);
          // The linker writes the binary in several steps; wait for it to settle.
          timer = setTimeout(() => {
            output.appendLine(`${path.join(dir, name)} changed; restarting`);
            restart(context);
          }, 1000);
        }),
      );
    } catch (e) {
      output.appendLine(`not watching ${dir} for rebuilds: ${e.message}`);
    }
  }
  rebuildWatcher = { close: () => watchers.forEach((w) => w.close()) };
}

/**
 * Links in `dazzle.toml`: a recipe's `import = ["raylib.h"]` opens the header, a
 * dependency's `path` or `cpp` opens what it names (spec §17.4). The server answers, since
 * only the compiler knows which file an include search finds; the manifest is not a Dazzle
 * document, so this asks with a request of Dazzle's own rather than `textDocument/documentLink`.
 */
function manifestLinks() {
  return {
    async provideDocumentLinks(document) {
      if (!client) return [];
      try {
        const links = await client.sendRequest('dazzle/manifestLinks', { uri: document.uri.toString() });
        return (links ?? []).map((l) => {
          const range = new vscode.Range(l.range.start.line, l.range.start.character, l.range.end.line, l.range.end.character);
          const link = new vscode.DocumentLink(range, vscode.Uri.parse(l.target));
          link.tooltip = l.tooltip;
          return link;
        });
      } catch (e) {
        output.appendLine(`manifest links: ${e.message ?? e}`);
        return [];
      }
    },
  };
}

/** The project a file belongs to: the nearest directory above it holding a `dazzle.toml`. */
function projectOf(file) {
  let dir = path.dirname(file);
  for (;;) {
    if (fs.existsSync(path.join(dir, 'dazzle.toml'))) return dir;
    const up = path.dirname(dir);
    if (up === dir) return undefined;
    dir = up;
  }
}

/**
 * `dz run` or `dz check` on the active file's project, as a task: output goes to the
 * terminal panel, and the task can be re-run from there. The original binary is used, not
 * the server's staged copy, so a freshly built compiler is picked up immediately.
 */
async function runProject(command) {
  const editor = vscode.window.activeTextEditor;
  const document = editor?.document;
  const project = document && document.uri.scheme === 'file' ? projectOf(document.uri.fsPath) : undefined;
  if (!project) {
    vscode.window.showErrorMessage('Dazzle: this file is not part of a project (there is no dazzle.toml above it).');
    return;
  }
  // `dz` reads the files on disk.
  await vscode.workspace.saveAll(false);
  const scope = vscode.workspace.getWorkspaceFolder(document.uri) ?? vscode.TaskScope.Workspace;
  await vscode.tasks.executeTask(projectTask({ type: 'dazzle', command, project }, scope, project));
}

/** The task `definition` says, on the project in `project`. */
function projectTask(definition, scope, project) {
  const { command } = definition;
  const task = new vscode.Task(
    definition,
    scope,
    `${command} ${path.basename(project)}`,
    'dazzle',
    new vscode.ProcessExecution(locateServer(), [command, project], { cwd: project }),
  );
  task.presentationOptions = {
    reveal: vscode.TaskRevealKind.Always,
    panel: vscode.TaskPanelKind.Dedicated,
    clear: true,
    focus: false,
  };
  return task;
}

/**
 * The `dazzle` tasks of a `tasks.json`: one is only a definition there, and VS Code asks for
 * how it runs. `project` is a path from the workspace folder, or the folder itself.
 */
function taskProvider() {
  return {
    async provideTasks() {
      const found = await vscode.workspace.findFiles('**/dazzle.toml', '**/{build,target,node_modules}/**', 50);
      return found.flatMap((manifest) => {
        const scope = vscode.workspace.getWorkspaceFolder(manifest);
        if (!scope) return [];
        const dir = path.dirname(manifest.fsPath);
        const project = path.relative(scope.uri.fsPath, dir).split(path.sep).join('/');
        return ['build', 'check', 'run'].map((command) => {
          const definition = project ? { type: 'dazzle', command, project } : { type: 'dazzle', command };
          return projectTask(definition, scope, dir);
        });
      });
    },
    resolveTask(task) {
      const { command, project } = task.definition;
      if (!command) return undefined;
      const scope = task.scope ?? vscode.TaskScope.Workspace;
      const folder = task.scope?.uri ?? vscode.workspace.workspaceFolders?.[0]?.uri;
      const dir = path.resolve(folder?.fsPath ?? '.', project ?? '.');
      return projectTask(task.definition, scope, dir);
    },
  };
}

// --- debugging -----------------------------------------------------------------------------
//
// There is no Dazzle debugger, and none is needed: every generated C statement carries a
// `#line` naming its `.dz` source (spec §16.3), so the debug information a C compiler
// writes already points at Dazzle files and lines. A `dazzle` launch configuration builds the
// project with `dz build` and starts whichever native debugger fits what the build produced.

/** The project a launch configuration names: a directory, a file in one, or the active file's. */
function projectFor(given) {
  if (given) {
    try {
      if (fs.statSync(given).isDirectory()) {
        return fs.existsSync(path.join(given, 'dazzle.toml')) ? given : projectOf(path.join(given, '_'));
      }
    } catch {
      return undefined;
    }
    return projectOf(given);
  }
  const document = vscode.window.activeTextEditor?.document;
  return document && document.uri.scheme === 'file' ? projectOf(document.uri.fsPath) : undefined;
}

/** `dz build`, returning the executable it reports. Its output goes to the Dazzle channel. */
function buildForDebugging(project) {
  return vscode.window.withProgress(
    { location: vscode.ProgressLocation.Notification, title: `Dazzle: building ${path.basename(project)}` },
    () =>
      new Promise((resolve, reject) => {
        const dz = locateServer();
        output.appendLine(`> ${dz} build ${project}`);
        cp.execFile(dz, ['build', project], { cwd: project, maxBuffer: 64 * 1024 * 1024 }, (err, stdout, stderr) => {
          output.append(stdout);
          output.append(stderr);
          const built = /^built (.+)$/m.exec(stdout);
          if (err || !built) {
            reject(new Error(`the build of ${path.basename(project)} failed`));
            return;
          }
          const exe = built[1].trim();
          resolve(path.isAbsolute(exe) ? exe : path.join(project, exe));
        });
      }),
  );
}

/** `name` on `PATH`, or undefined. */
function onPath(name) {
  const exe = process.platform === 'win32' ? `${name}.exe` : name;
  for (const dir of (process.env.PATH ?? '').split(path.delimiter)) {
    const candidate = path.join(dir, exe);
    if (dir && fs.existsSync(candidate)) return candidate;
  }
  return undefined;
}

/**
 * Which debugger can read what was built. clang++ on Windows writes a PDB beside the
 * executable, which the Visual Studio debugger reads best; g++ writes DWARF, which gdb reads;
 * CodeLLDB reads both and is the fallback. A PDB older than the executable is left over from
 * an earlier build with another compiler, and is not evidence of this one.
 */
function chooseDebugger(exe, wanted) {
  const has = (id) => vscode.extensions.getExtension(id) !== undefined;
  if (wanted && wanted !== 'auto') return wanted;
  if (process.platform === 'win32' && has('ms-vscode.cpptools')) {
    const pdb = exe.replace(/\.exe$/i, '.pdb');
    try {
      if (fs.statSync(pdb).mtimeMs >= fs.statSync(exe).mtimeMs - 10000) return 'vsdbg';
    } catch {
      // No PDB: the build wrote DWARF.
    }
  }
  if (process.platform !== 'darwin' && has('ms-vscode.cpptools') && onPath('gdb')) return 'gdb';
  if (has('vadimcn.vscode-lldb')) return 'lldb';
  if (has('ms-vscode.cpptools')) return process.platform === 'darwin' ? 'lldb-cpptools' : 'gdb';
  return undefined;
}

/** The native debugger's own launch configuration for the built program. */
function nativeConfiguration(context, config, exe, project) {
  const common = {
    name: config.name,
    request: 'launch',
    program: exe,
    args: config.args ?? [],
    cwd: config.cwd ?? project,
    stopAtEntry: config.stopAtEntry ?? false,
  };
  switch (chooseDebugger(exe, config.debugger)) {
    case 'vsdbg':
      return {
        ...common,
        type: 'cppvsdbg',
        console: 'integratedTerminal',
        visualizerFile: path.join(context.extensionPath, 'dazzle.natvis'),
      };
    case 'gdb':
      return {
        ...common,
        type: 'cppdbg',
        MIMode: 'gdb',
        miDebuggerPath: config.miDebuggerPath ?? onPath('gdb'),
        externalConsole: false,
        setupCommands: [
          { text: '-enable-pretty-printing', ignoreFailures: true },
          // Dazzle's types as their values: a `String` as its text, a `List` as its elements.
          { text: `source ${path.join(context.extensionPath, 'dazzle_gdb.py')}`, ignoreFailures: true },
        ],
      };
    case 'lldb-cpptools':
      return { ...common, type: 'cppdbg', MIMode: 'lldb', externalConsole: false };
    case 'lldb':
      // CodeLLDB calls it `stopOnEntry`.
      return {
        name: common.name,
        type: 'lldb',
        request: 'launch',
        program: exe,
        args: common.args,
        cwd: common.cwd,
        stopOnEntry: common.stopAtEntry,
      };
    default:
      return undefined;
  }
}

/** Resolves a `dazzle` launch configuration by building and then starting a native debugger. */
function debugProvider(context) {
  return {
    resolveDebugConfiguration(_folder, config) {
      // F5 with no launch.json: debug the active file's project.
      if (!config.type && !config.request && !config.name) {
        const document = vscode.window.activeTextEditor?.document;
        if (document?.languageId !== 'dazzle') return undefined;
        return { type: 'dazzle', request: 'launch', name: 'Debug Dazzle project' };
      }
      return config;
    },

    async resolveDebugConfigurationWithSubstitutedVariables(folder, config) {
      const project = projectFor(config.project);
      if (!project) {
        vscode.window.showErrorMessage(
          'Dazzle: no project to debug — open a file inside one, or set "project" to a directory holding dazzle.toml.',
        );
        return undefined;
      }
      await vscode.workspace.saveAll(false);
      let exe;
      try {
        exe = await buildForDebugging(project);
      } catch (e) {
        const choice = await vscode.window.showErrorMessage(`Dazzle: ${e.message}.`, 'Show Output');
        if (choice) output.show(true);
        return undefined;
      }
      const native = nativeConfiguration(context, config, exe, project);
      if (!native) {
        vscode.window.showErrorMessage(
          'Dazzle: debugging needs the C/C++ extension (ms-vscode.cpptools) or CodeLLDB (vadimcn.vscode-lldb).',
        );
        return undefined;
      }
      output.appendLine(`debugging ${exe} with ${native.type}${native.MIMode ? ` (${native.MIMode})` : ''}`);
      // Handing over rather than returning the other type keeps this working on every
      // editor version; `undefined` ends this resolution without an error.
      await vscode.debug.startDebugging(folder, native);
      return undefined;
    },
  };
}

/** The Debug Project button and command: the active file's project, no launch.json needed. */
async function debugProject() {
  const document = vscode.window.activeTextEditor?.document;
  const project = projectFor(undefined);
  if (!project) {
    vscode.window.showErrorMessage('Dazzle: this file is not part of a project (there is no dazzle.toml above it).');
    return;
  }
  const folder = document ? vscode.workspace.getWorkspaceFolder(document.uri) : undefined;
  await vscode.debug.startDebugging(folder, {
    type: 'dazzle',
    request: 'launch',
    name: `Debug ${path.basename(project)}`,
    project,
  });
}

function activate(context) {
  if (vscode.extensions.getExtension(OLD_ID)) {
    askToRemoveOld();
    return undefined;
  }
  output = vscode.window.createOutputChannel('Dazzle');
  context.subscriptions.push(
    output,
    vscode.commands.registerCommand('dazzle.run', () => runProject('run')),
    vscode.commands.registerCommand('dazzle.debug', debugProject),
    vscode.tasks.registerTaskProvider('dazzle', taskProvider()),
    vscode.debug.registerDebugConfigurationProvider('dazzle', debugProvider(context)),
    vscode.commands.registerCommand('dazzle.check', () => runProject('check')),
    vscode.commands.registerCommand('dazzle.restartServer', () => restart(context)),
    vscode.languages.registerDocumentLinkProvider({ scheme: 'file', pattern: '**/dazzle.toml' }, manifestLinks()),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('dazzle.server') || e.affectsConfiguration('dazzle.inlayHints')) {
        restart(context);
      }
    }),
  );
  return start(context);
}

async function deactivate() {
  rebuildWatcher?.close();
  if (client) await client.stop();
}

module.exports = { activate, deactivate };
