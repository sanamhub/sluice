// Draws the installed app's icons (public/icons/) from the logo's two gates, on the site's night
// basin, in Chromium: 192 and 512 pixels, and a maskable 512 whose mark sits inside the 80 % safe
// circle that Android crops to. Run it again when the logo changes, and commit the PNGs.
//
//   bun scripts/icons.mjs

import { mkdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const OUT = join(resolve(fileURLToPath(new URL('..', import.meta.url))), 'public', 'icons')
mkdirSync(OUT, { recursive: true })

const gates = (scale) => `
  <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="${scale}%" height="${scale}%">
    <path fill="#8faab1" d="M10 16Q10 11 14.5 13.5L29 28Q32 32 29 36L14.5 50.5Q10 53 10 48Z"/>
    <path fill="#7adce8" d="M54 16Q54 11 49.5 13.5L35 28Q32 32 35 36L49.5 50.5Q54 53 54 48Z"/>
  </svg>`

const page = (size, scale, radius) => `<!doctype html><html><body style="margin:0">
  <div style="width:${size}px;height:${size}px;display:grid;place-items:center;
    background:radial-gradient(circle at 50% 35%, #15313a, #081820 70%);border-radius:${radius}px">
    ${gates(scale)}
  </div></body></html>`

const browser = await chromium.launch()
const tab = await browser.newPage({ deviceScaleFactor: 1 })
for (const [name, size, scale, radius] of [
  ['icon-192.png', 192, 78, 0],
  ['icon-512.png', 512, 78, 0],
  ['icon-maskable-512.png', 512, 56, 0],
]) {
  await tab.setViewportSize({ width: size, height: size })
  await tab.setContent(page(size, scale, radius))
  await tab.screenshot({ path: join(OUT, name), omitBackground: false })
}
await browser.close()
