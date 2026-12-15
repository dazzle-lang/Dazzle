// A stand-in for the browser's IndexedDB under Node, for the tests of what a web build keeps
// (T-0505): only what `dz`'s `web_saves.js` uses, one database of one object store, kept in
// the JSON file `DZ_TEST_IDB` names, so a second run of a program sees what the first wrote.
// Loaded before the program with `node --require`.
const fs = require('fs');
const file = process.env.DZ_TEST_IDB;

function load() {
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch (e) {
    return {};
  }
}

function save(entries) {
  fs.writeFileSync(file, JSON.stringify(entries));
}

const encode = (v) => (v === null ? null : Array.from(v));
const decode = (v) => (v === null ? null : new Uint8Array(v));

// A request whose result arrives on the next turn, as a browser's does.
function request(compute, tx) {
  const req = { result: undefined, onsuccess: null, onerror: null };
  tx.pending++;
  setTimeout(() => {
    req.result = compute();
    if (req.onsuccess) req.onsuccess({ target: req });
    if (--tx.pending === 0 && tx.oncomplete) tx.oncomplete();
  }, 0);
  return req;
}

function inRange(key, range) {
  if (typeof range === 'string') return key === range;
  return key >= range.lower && (range.upperOpen ? key < range.upper : key <= range.upper);
}

class Store {
  constructor(tx) {
    this.tx = tx;
  }
  put(value, key) {
    return request(() => {
      const all = load();
      all[key] = encode(value);
      save(all);
      return key;
    }, this.tx);
  }
  delete(range) {
    return request(() => {
      const all = load();
      for (const k of Object.keys(all)) if (inRange(k, range)) delete all[k];
      save(all);
    }, this.tx);
  }
  getAllKeys() {
    return request(() => Object.keys(load()).sort(), this.tx);
  }
  getAll() {
    return request(() => {
      const all = load();
      return Object.keys(all).sort().map((k) => decode(all[k]));
    }, this.tx);
  }
}

const db = {
  transaction() {
    const tx = { pending: 0, oncomplete: null };
    tx.objectStore = () => new Store(tx);
    return tx;
  },
  createObjectStore() {},
};

globalThis.IDBKeyRange = {
  bound: (lower, upper, lowerOpen, upperOpen) => ({ lower, upper, lowerOpen, upperOpen }),
};

globalThis.indexedDB = {
  open() {
    const req = { result: db, onsuccess: null, onerror: null, onupgradeneeded: null };
    setTimeout(() => {
      if (!fs.existsSync(file) && req.onupgradeneeded) req.onupgradeneeded();
      if (req.onsuccess) req.onsuccess();
    }, 0);
    return req;
  },
};
