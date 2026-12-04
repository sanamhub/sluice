// Renders the daemon's page (`sluice daemon --ui`) from its built files in Chromium, light and
// dark, with the daemon's JSON API answered by sample data, for the same review as the app's.
//
//   npm run build:daemon && node scripts/daemon-screenshots.mjs [out-dir]

import { mkdirSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { extname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const APP = resolve(fileURLToPath(new URL('..', import.meta.url)))
const UI = resolve(APP, '../crates/sluice-cli/ui')
const OUT = resolve(process.argv[2] ?? join(APP, 'screenshots'))
mkdirSync(OUT, { recursive: true })

const TICKET = 'sluice10405srcebm3zsvynnz06fke15e8c15c8zkcpmqe6p378jtxr1tyv730602p10002nbm06060n00mbaq80c0j800t00djxzap'
const api = {
  '/version': { version: '0.2.0', protocol: 1 },
  '/roots': { roots: [{ name: 'Shared' }, { name: 'Projects' }] },
  '/entries': {
    entries: [
      { name: 'Design reviews', kind: 'folder', size: 0 },
      { name: 'Field recordings', kind: 'folder', size: 0 },
      { name: 'budget-2027.xlsx', kind: 'file', size: 482_113 },
      { name: 'launch-plan.pdf', kind: 'file', size: 3_904_221 },
      { name: 'team-photo.jpg', kind: 'file', size: 6_201_550 },
    ],
    truncated: false,
  },
  '/jobs': {
    jobs: [
      { id: 'j1', kind: 'receive', state: 'running', bytes_total: 900_000_000, bytes_done: 610_000_000, receivers: 0 },
      { id: 'j2', kind: 'send', state: 'done', bytes_total: 12_000_000, bytes_done: 12_000_000, receivers: 1 },
    ],
  },
  '/inspect': { files: 12, folders: 2, links: 0, bytes: 1_204_000_000, names: [{ text: 'Album masters' }, { text: 'Cover art' }], more_names: 0, live: false },
}

const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml' }
const server = createServer((req, res) => {
  const path = new URL(req.url, 'http://x').pathname
  if (path.startsWith('/api/v1/')) {
    const key = path.slice('/api/v1'.length)
    if (key === '/events') {
      res.writeHead(200, { 'content-type': 'application/x-ndjson' })
      res.write(JSON.stringify({ job_id: 'j1', progress: { bytes_done: 610_000_000, bytes_total: 900_000_000, bytes_per_second: 48_000_000 } }) + '\n')
      res.write(JSON.stringify({ job_id: 'j1', connected: { path: 'direct' } }) + '\n')
      return
    }
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(api[key] ?? {}))
    return
  }
  const file = path === '/' ? 'index.html' : path.slice(1)
  try {
    res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(join(UI, file)))
  } catch {
    res.writeHead(404).end()
  }
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
const url = `http://127.0.0.1:${server.address().port}/#key=${'ab'.repeat(32)}`

const browser = await chromium.launch()
const made = []
try {
  for (const [width, label] of [[1180, 'wide'], [720, 'narrow']]) {
    for (const scheme of ['light', 'dark']) {
      for (const name of ['daemon-home', 'daemon-offer', 'daemon-locked']) {
        const page = await browser.newPage({ viewport: { width, height: 860 }, colorScheme: scheme })
        const errors = []
        page.on('pageerror', (e) => errors.push(String(e)))
        await page.goto(name === 'daemon-locked' ? url.split('#')[0] : url)
        if (name === 'daemon-locked') {
          await page.getByText('Open this page from Sluice').waitFor()
        } else {
          await page.getByText('launch-plan.pdf').waitFor()
          await page.getByText('budget-2027.xlsx').click()
          await page.getByText('team-photo.jpg').click()
        }
        if (name === 'daemon-offer') {
          await page.locator('#ticket').fill(TICKET)
          await page.getByRole('button', { name: 'Look inside' }).click()
          await page.getByText('Album masters').waitFor()
        }
        await page.waitForTimeout(400)
        const file = join(OUT, `${name}-${label}-${scheme}.png`)
        await page.screenshot({ path: file, fullPage: true })
        if (errors.length) console.error(`${name}: ${errors.join('; ')}`)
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
