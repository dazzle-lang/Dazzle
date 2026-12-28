// What a Dazzle program writes on the web outlives the tab (T-0505, the user's call): every
// file it closes or flushes after writing, every file and folder it removes and every folder
// it makes is mirrored into the browser's IndexedDB, keyed by its absolute path, and put back
// before the next run's `main`, over any preloaded file of the same name. `std`'s `File` is
// the desktop's API; only the runtime's natives call these (`dz_c`'s `runtime.rs`).
//
// The saved files are read while the page starts, a run dependency, so the program waits for
// them whether or not it is built with Asyncify, and written in `addOnInit`, after every run
// dependency, the preloaded files' included. Where there is no IndexedDB, under Node, nothing
// is kept. A write that the tab is closed in the middle of may be lost: IndexedDB is written
// as the program runs, not before the page unloads.
addToLibrary({
  $dz_web_saves: { db: null, found: [] },
  $dz_web_saves__deps: ['$FS'],
  $dz_web_saves__postset: `
    if (typeof indexedDB !== 'undefined') {
      addOnPreRun(() => {
        addRunDependency('dz-saves');
        const done = () => removeRunDependency('dz-saves');
        let open;
        try {
          open = indexedDB.open('dz-saves', 1);
        } catch (e) {
          done();
          return;
        }
        open.onupgradeneeded = () => open.result.createObjectStore('files');
        open.onerror = done;
        open.onsuccess = () => {
          const db = open.result;
          const store = db.transaction('files', 'readonly').objectStore('files');
          const keys = store.getAllKeys();
          const values = store.getAll();
          values.onsuccess = () => {
            dz_web_saves.db = db;
            dz_web_saves.found = keys.result.map((k, i) => [k, values.result[i]]);
            done();
          };
          values.onerror = done;
        };
      });
      addOnInit(() => {
        // In key order, so a folder is made before what is in it.
        for (const [path, bytes] of dz_web_saves.found) {
          try {
            const parent = path.slice(0, path.lastIndexOf('/'));
            if (parent) FS.mkdirTree(parent);
            if (bytes === null) {
              FS.mkdirTree(path);
            } else {
              FS.writeFile(path, bytes);
            }
          } catch (e) {}
        }
        dz_web_saves.found = [];
      });
    }
  `,

  $dz_web_store__deps: ['$dz_web_saves'],
  $dz_web_store: (change) => {
    const db = dz_web_saves.db;
    if (db === null) return;
    try {
      change(db.transaction('files', 'readwrite').objectStore('files'));
    } catch (e) {}
  },

  // Each runs on the page's main thread, whichever thread calls it (`__proxy: 'sync'`): a
  // thread of the program is a Web Worker, which has neither the files, whose calls Emscripten
  // already sends to the main thread, nor the store. The caller waits, so a file is kept
  // before its close returns, as on the main thread.

  // `fd` was just flushed: kept if it was opened for writing.
  dz_web_kept__proxy: 'sync',
  dz_web_kept__deps: ['$FS', '$dz_web_store'],
  dz_web_kept: (fd) => {
    const stream = FS.getStream(fd);
    if (!stream || (stream.flags & 3) === 0 || !stream.path) return;
    const path = stream.path;
    dz_web_store((files) => files.put(FS.readFile(path), path));
  },

  // `path` and everything under it are gone.
  dz_web_removed__proxy: 'sync',
  dz_web_removed__deps: ['$PATH_FS', '$dz_web_store'],
  dz_web_removed: (p) => {
    const path = PATH_FS.resolve(UTF8ToString(p));
    dz_web_store((files) => {
      files.delete(path);
      files.delete(IDBKeyRange.bound(path + '/', path + '0', false, true));
    });
  },

  // What was at `from` is at `to`, a folder with all it holds.
  dz_web_renamed__proxy: 'sync',
  dz_web_renamed__deps: ['$FS', '$PATH_FS', '$dz_web_store'],
  dz_web_renamed: (from, to) => {
    const old = PATH_FS.resolve(UTF8ToString(from));
    const path = PATH_FS.resolve(UTF8ToString(to));
    dz_web_store((files) => {
      files.delete(old);
      files.delete(IDBKeyRange.bound(old + '/', old + '0', false, true));
      const keep = (at) => {
        if (!FS.isDir(FS.stat(at).mode)) {
          files.put(FS.readFile(at), at);
          return;
        }
        files.put(null, at);
        for (const name of FS.readdir(at)) {
          if (name !== '.' && name !== '..') keep(at + '/' + name);
        }
      };
      keep(path);
    });
  },

  dz_web_dir_made__proxy: 'sync',
  dz_web_dir_made__deps: ['$PATH_FS', '$dz_web_store'],
  dz_web_dir_made: (p) => {
    const path = PATH_FS.resolve(UTF8ToString(p));
    dz_web_store((files) => files.put(null, path));
  },
});
