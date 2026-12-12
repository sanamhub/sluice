// The page's script for the tab's own send and receive, which `ci.mjs` drives against a native
// `sluice recv` and a native `sluice send`. The fragment says which:
//
//   tab.html#mode=send&relay=http://127.0.0.1:3340/
//   tab.html#mode=receive&ticket=<sluice1...>
//
// A send builds a small folder in memory, every byte from a fixed generator, so the native side
// can compare what it wrote with the same generator. A receive writes into memory and prints the
// SHA-256 of every file it was handed.

const out = document.getElementById('out');
const parts = new URLSearchParams(location.hash.slice(1));
history.replaceState(null, '', location.pathname + location.search);
const line = (text) => {
  out.textContent += text + '\n';
};
const hex = (bytes) =>
  [...new Uint8Array(bytes)].map((byte) => byte.toString(16).padStart(2, '0')).join('');

// The folder a send offers: two packed files, a blob over the 1 MiB pack threshold, and a file of
// no bytes. `ci.mjs` builds the same bytes with the same generator.
const TREE = [
  ['album/a.txt', 5, 1],
  ['album/deep/b.bin', 70000, 2],
  ['album/big.bin', 3 * 1024 * 1024, 3],
  ['album/empty', 0, 4],
];

/** Bytes of no pattern a wrong offset would pass for: xorshift32 from `seed`. */
function bytes(len, seed) {
  const out = new Uint8Array(len);
  let state = (Math.imul(seed, 2654435761) | 1) >>> 0;
  for (let i = 0; i < len; i++) {
    state ^= state << 13;
    state >>>= 0;
    state ^= state >>> 17;
    state ^= state << 5;
    state >>>= 0;
    out[i] = state & 0xff;
  }
  return out;
}

async function send(module) {
  const entries = TREE.map(([path, len, seed]) => ({
    path,
    file: new File([bytes(len, seed)], path.split('/').pop()),
  }));
  let last = '';
  const session = await module.send(parts.get('relay'), entries, (event) => {
    if (event.phase !== last) line('phase ' + event.phase);
    last = event.phase;
  });
  // `ci.mjs` reads the ticket from here and hands it to a native receive.
  line('ticket ' + session.ticket);
  await session.done();
  // The group the receiver's connection agreed on, which the send records for itself.
  line('key exchange ' + session.keyExchange);
}

async function receive(module) {
  const written = new Map();
  const result = await module.receive(
    parts.get('ticket'),
    null,
    (summary) => {
      line('offered ' + summary.files + ' files, ' + summary.bytesTotal + ' bytes');
      return true;
    },
    async (entry) => {
      const file = new Uint8Array(entry.size);
      written.set(entry.path, file);
      return {
        write: (chunk, offset) => file.set(chunk, offset),
        close: () => {},
      };
    },
    () => {},
  );
  for (const [path, file] of [...written].sort(([a], [b]) => (a < b ? -1 : 1))) {
    line('file ' + path + ' sha256 ' + hex(await crypto.subtle.digest('SHA-256', file)));
  }
  line('received ' + result.files + ' files, ' + result.bytes + ' bytes');
  line('key exchange ' + result.keyExchange);
}

try {
  const module = await import('../sluice_wasm.js');
  await module.default();
  await (parts.get('mode') === 'send' ? send(module) : receive(module));
  document.title = 'done';
} catch (e) {
  out.textContent += 'ERROR ' + String(e);
  document.title = 'failed';
}
