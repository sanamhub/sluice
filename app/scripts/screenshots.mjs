// Renders every screen of the app in Chromium, light and dark, at two widths, from the real build
// with Tauri's IPC replaced by a mock that answers with sample data. It is how the window is
// reviewed: each PNG is looked at at 100 % for clipped, touching or overflowing parts.
//
//   bun run build && bun scripts/screenshots.mjs [out-dir]
//
// The default folder is `screenshots/` under `app/`, which is ignored; the README's pictures are
// copied from it by hand after a review.

import { mkdirSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { extname, join, normalize, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const APP = resolve(fileURLToPath(new URL('..', import.meta.url)))
const DIST = join(APP, 'dist')
const OUT = resolve(process.argv[2] ?? join(APP, 'screenshots'))
mkdirSync(OUT, { recursive: true })

// A QR-shaped picture for the samples: a fixed pattern with the three finder squares, so a screenshot
// shows what the card looks like without claiming to be a code a phone can read.
function sampleQr() {
  const n = 29
  let path = ''
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      const finder = (cx, cy) => {
        const dx = x - cx
        const dy = y - cy
        if (dx < 0 || dy < 0 || dx > 6 || dy > 6) return null
        return dx === 0 || dy === 0 || dx === 6 || dy === 6 || (dx > 1 && dx < 5 && dy > 1 && dy < 5)
      }
      const f = finder(0, 0) ?? finder(n - 7, 0) ?? finder(0, n - 7)
      const on = f ?? ((x * 7 + y * 13 + x * y) % 5 < 2)
      if (on) path += `M${x + 2},${y + 2}h1v1h-1z`
    }
  }
  const full = n + 4
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${full} ${full}" shape-rendering="crispEdges" role="img" aria-label="QR code of the link"><path d="${path}" fill="currentColor"/></svg>`
}

const TICKET =
  'sluice10405srcebm3zsvynnz06fke15e8c15c8zkcpmqe6p378jtxr1tyv730602p10002nbm06060n00mbaq80c0j800t00djxzap'
const DAY = 24 * 3600 * 1000
const now = Date.UTC(2026, 11, 4, 15, 0)

// What each command answers. Sample data, the same for every scenario.
const answers = {
  get_settings: { relay: 'n0', inbox: '', keep: null },
  set_settings: null,
  take_opened_ticket: null,
  assistants: {
    command: 'sluice mcp --root "C:\\Users\\Asha\\Downloads\\Sluice"',
    claude_code: 'claude mcp add sluice -- sluice mcp --root "C:\\Users\\Asha\\Downloads\\Sluice"',
    claude_desktop: false,
  },
  devices: {
    trusted: [
      { id: 'a'.repeat(64), label: 'Asha’s laptop', paired_ms: now - 9 * DAY },
      { id: 'b'.repeat(64), label: 'Studio desktop', paired_ms: now - 2 * DAY },
    ],
    targets: [{ id: 'c'.repeat(64), name: 'Home server', paired_ms: now - 30 * DAY }],
    listening: true,
  },
  invite_device: { ticket: TICKET, qr: sampleQr(), expires_ms: now + 9 * 60 * 1000 + 41 * 1000 },
  send: { id: 1, ticket: TICKET, link: `https://sluicedrop.com/r#${TICKET}`, qr: sampleQr() },
  inspect: [
    { path: 'Trip to Pokhara/IMG_2041.jpg', kind: 'file', size: 4_812_330, mtime_ms: now },
    { path: 'Trip to Pokhara/IMG_2042.jpg', kind: 'file', size: 5_103_221, mtime_ms: now },
    { path: 'Trip to Pokhara/clip.mp4', kind: 'file', size: 182_400_112, mtime_ms: now },
    { path: 'Trip to Pokhara/notes.txt', kind: 'file', size: 2_211, mtime_ms: now },
  ],
  receive: 7,
  'plugin:dialog|open': ['C:\\Users\\Asha\\Videos\\Annual report 2026.mp4'],
}

// Installed before the app's script: the internals Tauri's JS API calls, and a way to emit events.
function mockIpc({ answers, now }) {
  Date.now = () => now
  const callbacks = new Map()
  const listeners = new Map()
  let next = 1
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
    transformCallback(callback) {
      const id = next++
      callbacks.set(id, callback)
      return id
    },
    unregisterCallback(id) {
      callbacks.delete(id)
    },
    async invoke(cmd, args) {
      if (cmd === 'plugin:event|listen') {
        const list = listeners.get(args.event) ?? []
        list.push(args.handler)
        listeners.set(args.event, list)
        return args.handler
      }
      if (cmd === 'plugin:event|unlisten') return null
      if (cmd in answers) return structuredClone(answers[cmd])
      return null
    },
    convertFileSrc: (path) => path,
  }
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} }
  window.__emit = (event, payload) => {
    for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload })
  }
}

function serve() {
  const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.svg': 'image/svg+xml' }
  const server = createServer((req, res) => {
    let path = normalize(join(DIST, decodeURIComponent(new URL(req.url, 'http://x').pathname)))
    if (path === DIST || path === DIST + '\\' || path.endsWith('/')) path = join(DIST, 'index.html')
    if (!path.startsWith(DIST)) return res.writeHead(403).end()
    try {
      res.writeHead(200, { 'content-type': types[extname(path)] ?? 'application/octet-stream' }).end(readFileSync(path))
    } catch {
      res.writeHead(404).end()
    }
  })
  return new Promise((ok) => server.listen(0, '127.0.0.1', () => ok(server)))
}

// A few transfers in every state the list draws.
async function transfers(page) {
  await page.evaluate(() => {
    const e = window.__emit
    e('delivery', { id: 101, from: 'Asha’s laptop', name: 'Thesis draft', size: 48_000_000 })
    e('transfer', { type: 'event', id: 101, event: { event: 'connected', path: 'direct' } })
    e('transfer', { type: 'event', id: 101, event: { event: 'progress', bytes: 31_200_000, total: 48_000_000 } })
    e('delivery', { id: 102, from: 'Studio desktop', name: 'Mixdown v3', size: 912_000_000 })
    e('transfer', { type: 'event', id: 102, event: { event: 'connected', path: 'relayed' } })
    e('transfer', { type: 'event', id: 102, event: { event: 'progress', bytes: 120_000_000, total: 912_000_000 } })
    e('delivery', { id: 103, from: 'Home server', name: 'Backups', size: 2_400_000_000 })
    e('transfer', { type: 'ended', id: 103, outcome: { outcome: 'received', path: 'C:\\Users\\Asha\\Downloads\\Sluice\\Backups' } })
    e('delivery', { id: 104, from: 'Asha’s laptop', name: 'Old photos', size: 1_000_000 })
    e('transfer', { type: 'failed', id: 104, kind: 'network', message: 'The sender went away before the transfer finished' })
  })
}

const scenarios = {
  'home-empty': async () => {},
  'home-busy': async (page) => {
    await page.getByRole('button', { name: 'Choose files' }).click()
    await page.getByText('Ready. Send this link').waitFor()
    await transfers(page)
  },
  'receive-offer': async (page) => {
    await page.locator('textarea').fill(TICKET)
    await page.getByRole('button', { name: 'Receive' }).waitFor()
  },
  'receive-failed': async (page) => {
    await page.locator('textarea').fill(TICKET)
    await page.getByRole('button', { name: 'Receive' }).click()
    await page.evaluate(() =>
      window.__emit('transfer', { type: 'failed', id: 7, kind: 'network', message: 'The sender went away before the transfer finished' }),
    )
    await page.getByRole('button', { name: /Try again/ }).waitFor()
  },
  settings: async (page) => {
    await page.getByRole('button', { name: 'Settings' }).click()
    await page.getByText('AI assistants').waitFor()
  },
  devices: async (page) => {
    await page.getByRole('button', { name: 'My devices' }).click()
    await page.locator('dialog').getByText('Home server').waitFor()
  },
  'devices-invite': async (page) => {
    await page.getByRole('button', { name: 'My devices' }).click()
    await page.getByRole('button', { name: 'Let a device send here' }).click()
    await page.getByText('Copy the code').waitFor()
  },
}

const server = await serve()
const url = `http://127.0.0.1:${server.address().port}/`
const browser = await chromium.launch()
const made = []
try {
  for (const [width, label] of [[1180, 'wide'], [720, 'narrow']]) {
    for (const scheme of ['light', 'dark']) {
      for (const [name, run] of Object.entries(scenarios)) {
        const page = await browser.newPage({ viewport: { width, height: 860 }, colorScheme: scheme, deviceScaleFactor: 1 })
        const errors = []
        page.on('pageerror', (error) => errors.push(String(error)))
        await page.addInitScript(mockIpc, { answers, now })
        await page.goto(url)
        await page.getByRole('heading', { name: 'Send' }).waitFor()
        await run(page)
        await page.waitForTimeout(450)
        const file = join(OUT, `${name}-${label}-${scheme}.png`)
        await page.screenshot({ path: file, fullPage: true })
        if (errors.length) console.error(`${name} ${label} ${scheme}: ${errors.join('; ')}`)
        made.push(file)
        await page.close()
      }
    }
  }
} finally {
  await browser.close()
  server.close()
}
console.log(made.join('\n'))
