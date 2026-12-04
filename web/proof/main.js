// The page's script, in a file of its own: the page is served with a policy that allows scripts only
// from where it came from, so a script written into the document would not run.
//
// The parts a run names are in the fragment, after the `#`. A fragment is not part of a request, so
// a server, a proxy and a log between them never see the sender or the root. The browser's address
// bar and its history do hold the fragment until it is cleared, which is what the `replaceState`
// call below does once the parts are read.
//
//   index.html#relay=http://127.0.0.1:3340/&sender=<64 hex>&root=<64 hex>&size=2097152

const out = document.getElementById('out');
const parts = new URLSearchParams(location.hash.slice(1));
const hex = (bytes) =>
  [...new Uint8Array(bytes)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
const line = (text) => {
  out.textContent += text + '\n';
};
const started = Date.now();

try {
  // A whole ticket is read by the module, with the same decoder and rules as the native build.
  const ticket = parts.get('ticket');
  // `size` is the file's either way: a ticket's own size is its hash sequence's.
  if (!parts.get('size') || (!ticket && (!parts.get('relay') || !parts.get('sender') || !parts.get('root')))) {
    throw new Error('size, and a ticket or relay, sender and root, are in the fragment, after the #');
  }
  // The parts are read, so the address bar and the history entry need them no longer. Replacing the
  // entry leaves the page where it is, and a window that is shown, shared or looked at later no
  // longer carries the sender or the root.
  history.replaceState(null, '', location.pathname + location.search);
  const module = await import('../sluice_wasm.js');
  await module.default();
  if (ticket) {
    const read = module.read_ticket(ticket);
    parts.set('relay', read.relay);
    parts.set('sender', read.sender);
    parts.set('root', read.root);
    line('ticket read in the tab, layout ' + read.layout);
  }
  // The ticket's root is the hash sequence: the manifest root, then each file's root. This page
  // reads the one after the manifest, so it is the single-file case; a folder ticket needs the
  // manifest read to know which roots are files and what they are called. The hash sequence of a
  // one-file manifest is the manifest root and the file's root: 64 bytes.
  const sequence = new Uint8Array(
    await module.fetch_blob(parts.get('relay'), parts.get('sender'), parts.get('root'), 64),
  );
  line('sequence ' + sequence.length + ' bytes');
  const root = hex(sequence.slice(32));
  line('file root ' + root);
  // The file is fetched a window at a time and written as it arrives, as a page writing to disk
  // would (ADR 0040 point 4): each window is verified against that root before it is handed here,
  // and the module holds one window at most. The page collects them only to hash the whole.
  const size = Number(parts.get('size'));
  const file = new Uint8Array(size);
  let windows = 0;
  await module.fetch_blob_to(parts.get('relay'), parts.get('sender'), root, size, (bytes, offset) => {
    file.set(bytes, offset);
    windows += 1;
    return new Promise((done) => setTimeout(done, 0));
  });
  line('windows ' + windows);
  line(
    'file ' +
      file.length +
      ' bytes, sha256 ' +
      hex(await crypto.subtle.digest('SHA-256', file)) +
      ', ' +
      (Date.now() - started) +
      ' ms',
  );
  // The tab offers the hybrid group alone (ADR 0040); this says what the handshake agreed on.
  line('key exchange ' + module.key_exchange());
  document.title = 'done';
} catch (e) {
  out.textContent = 'ERROR ' + String(e);
  document.title = 'failed';
}
