// Renders each page of the built site in Chromium, light and dark, at a laptop and a phone width,
// for review at 100 %: clipped or touching parts, overflow, and anything that reads wrong.
//
//   bun run build && bun scripts/screenshots.mjs [out-dir]

import { mkdirSync, readFileSync, statSync } from 'node:fs'
import { createServer } from 'node:http'
import { extname, join, normalize, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const SITE = resolve(fileURLToPath(new URL('..', import.meta.url)))
const DIST = join(SITE, 'dist')
const OUT = resolve(process.argv[2] ?? join(SITE, 'screenshots'))
mkdirSync(OUT, { recursive: true })

const types = {
  '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml',
  '.png': 'image/png', '.woff2': 'font/woff2', '.txt': 'text/plain',
}
const server = createServer((req, res) => {
  let path = normalize(join(DIST, decodeURIComponent(new URL(req.url, 'http://x').pathname)))
  if (!path.startsWith(DIST)) return res.writeHead(403).end()
  try {
    if (statSync(path).isDirectory()) path = join(path, 'index.html')
    res.writeHead(200, { 'content-type': types[extname(path)] ?? 'application/octet-stream' }).end(readFileSync(path))
  } catch {
    res.writeHead(404, { 'content-type': 'text/html' }).end(readFileSync(join(DIST, '404.html')))
  }
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
const base = `http://127.0.0.1:${server.address().port}`

const TICKET = 'sluice10405srcebm3zsvynnz06fke15e8c15c8zkcpmqe6p378jtxr1tyv730602p10002nbm06060n00mbaq80c0j800t00djxzap'
const pages = {
  home: '/',
  developers: '/developers/',
  agents: '/agents/',
  receive: `/r/#${TICKET}`,
  'receive-empty': '/r/',
  'not-found': '/no-such-page',
}

const browser = await chromium.launch()
const made = []
try {
  for (const [width, label] of [[1280, 'wide'], [390, 'phone']]) {
    for (const scheme of ['light', 'dark']) {
      for (const [name, path] of Object.entries(pages)) {
        const page = await browser.newPage({ viewport: { width, height: 900 }, colorScheme: scheme })
        const problems = []
        page.on('pageerror', (e) => problems.push(String(e)))
        await page.goto(base + path)
        await page.waitForLoadState('networkidle')
        // Anything wider than the window is a horizontal scroll a phone would show.
        const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)
        if (overflow > 0) problems.push(`${overflow}px wider than the window`)
        const file = join(OUT, `${name}-${label}-${scheme}.png`)
        await page.screenshot({ path: file, fullPage: true })
        if (problems.length) console.error(`${name} ${label} ${scheme}: ${problems.join('; ')}`)
        made.push(file)
        await page.close()
      }
    }
  }
} finally {
  await browser.close()
  server.close()
}
console.log(`${made.length} screenshots in ${OUT}`)
