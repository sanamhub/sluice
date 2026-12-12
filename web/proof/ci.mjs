// The browser proof as a CI check (ADR 0040 point 5): a relay on this machine, a native
// `sluice send` through it, and the proof page in Chromium and Firefox. It fails unless each browser
// receives the sender's exact bytes over `X25519MLKEM768`, written a window at a time. Then each
// browser sends a folder that a native `sluice recv` writes byte for byte, and receives a folder a
// native `sluice send` offers (`tab.html`).
//
//   SLUICE=<sluice binary> RELAY=<sluice-relay binary> bun web/proof/ci.mjs
//
// The module has to be built into `web/` first, as the README's recipe says. Everything a run makes
// lives in a temporary folder, and every process it starts is stopped on the way out.

import { spawn } from 'node:child_process'
import { createHash, randomBytes } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { dirname, extname, join, normalize, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium, firefox } from 'playwright'

const RELAY_URL = 'http://127.0.0.1:3340/'
// Larger than two of the module's 8 MiB windows, so the written-as-it-arrives path takes three.
const SIZE = 20 * 1024 * 1024
const WINDOWS = 3
const WEB = resolve(fileURLToPath(new URL('..', import.meta.url)))
const children = []
const scratch = mkdtempSync(join(tmpdir(), 'sluice-proof-'))

function need(name) {
  const value = process.env[name]
  if (!value) throw new Error(`${name} names the binary to run`)
  return value
}

function start(command, args, env = {}) {
  const child = spawn(command, args, { env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] })
  children.push(child)
  // A binary that cannot start ends the run at once, instead of leaving it waiting for its output.
  child.on('error', (error) => {
    console.error(`cannot start ${command}: ${error.message}`)
    process.exit(1)
  })
  child.stderr.on('data', (chunk) => process.stderr.write(`[${command.split(/[\/]/).pop()}] ${chunk}`))
  return child
}

/** Waits until `check` answers true, or fails after `seconds`. */
async function until(what, seconds, check) {
  const end = Date.now() + seconds * 1000
  while (Date.now() < end) {
    if (await check()) return
    await new Promise((r) => setTimeout(r, 200))
  }
  throw new Error(`${what} did not happen in ${seconds} s`)
}

/** Serves `web/` alone, so nothing else in the tree is reachable from the page. */
function serve() {
  const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm' }
  const server = createServer((req, res) => {
    const path = normalize(join(WEB, decodeURIComponent(new URL(req.url, 'http://x').pathname)))
    if (!path.startsWith(WEB)) return res.writeHead(403).end()
    try {
      const body = readFileSync(path)
      res.writeHead(200, { 'content-type': types[extname(path)] ?? 'application/octet-stream' }).end(body)
    } catch {
      res.writeHead(404).end()
    }
  })
  return new Promise((ok) => server.listen(0, '127.0.0.1', () => ok(server)))
}

// The folder `tab.js` sends, and the generator of its bytes, which this file repeats so it can
// check what a native receive wrote without trusting the page.
const TREE = [
  ['album/a.txt', 5, 1],
  ['album/deep/b.bin', 70000, 2],
  ['album/big.bin', 3 * 1024 * 1024, 3],
  ['album/empty', 0, 4],
]

function generated(len, seed) {
  const out = new Uint8Array(len)
  let state = (Math.imul(seed, 2654435761) | 1) >>> 0
  for (let i = 0; i < len; i++) {
    state ^= state << 13
    state >>>= 0
    state ^= state >>> 17
    state ^= state << 5
    state >>>= 0
    out[i] = state & 0xff
  }
  return out
}

const sha256 = (data) => createHash('sha256').update(data).digest('hex')

/** Runs `command` to the end and fails unless it exits with 0. */
function run(command, args, env) {
  const child = start(command, args, env)
  return new Promise((ok, fail) =>
    child.on('exit', (code) => (code === 0 ? ok() : fail(new Error(`${command} exited with ${code}`)))),
  )
}

/** Opens `url` in `launched` and waits for the page to say it is done or failed. */
async function open(launched, url, name) {
  const tab = await launched.newPage()
  tab.on('console', (message) => console.log(`  [${name} console] ${message.text()}`))
  await tab.goto(url)
  return tab
}

const finished = (tab) =>
  tab.waitForFunction(() => document.title === 'done' || document.title === 'failed', null, {
    timeout: 120_000,
  })

/** A tab sends the folder; a native receive writes it, and every file is compared. */
async function tabSends(launched, name, base, sluice) {
  const tab = await open(launched, `${base}/proof/tab.html#mode=send&relay=${encodeURIComponent(RELAY_URL)}`, name)
  await tab.waitForFunction(() => /ticket sluice1/.test(document.getElementById('out').textContent) || document.title === 'failed', null, { timeout: 120_000 })
  const shown = await tab.locator('#out').innerText()
  const ticket = shown.match(/sluice1[0-9a-z]{20,}/i)?.[0]
  if (!ticket) throw new Error(`${name} printed no ticket:\n${shown}`)
  const into = join(scratch, `from-${name}`)
  mkdirSync(into)
  await run(sluice, ['recv', ticket, '--out', into], { SLUICE_HOME: join(scratch, `recv-home-${name}`) })
  await finished(tab)
  const out = await tab.locator('#out').innerText()
  let ok = out.includes('key exchange X25519MLKEM768') && !out.includes('ERROR')
  for (const [path, len, seed] of TREE) {
    ok &&= sha256(readFileSync(join(into, path))) === sha256(generated(len, seed))
  }
  console.log(`${name} tab send: ${ok ? 'ok' : 'FAILED'}\n${out}\n`)
  return ok
}

/** A native send offers the folder; a tab receives it, and every file's hash is compared. */
async function tabReceives(launched, name, base, ticket) {
  const tab = await open(launched, `${base}/proof/tab.html#mode=receive&ticket=${ticket}`, name)
  await finished(tab)
  const out = await tab.locator('#out').innerText()
  let ok = out.includes('key exchange X25519MLKEM768') && out.includes(`received ${TREE.length} files`)
  for (const [path, len, seed] of TREE) {
    ok &&= out.includes(`file ${path} sha256 ${sha256(generated(len, seed))}`)
  }
  console.log(`${name} tab receive: ${ok ? 'ok' : 'FAILED'}\n${out}\n`)
  return ok
}

async function main() {
  const sluice = need('SLUICE')
  const relayBin = need('RELAY')

  const config = join(scratch, 'relay.toml')
  writeFileSync(config, 'enable_relay = true\nenable_metrics = false\nhttp_bind_addr = "127.0.0.1:3340"\n')
  // `RELAY=external` uses a relay already listening on the address above, to compare one with another.
  if (relayBin !== 'external') start(relayBin, ['--config-path', config])
  await until('the relay answering', 30, () =>
    fetch(RELAY_URL).then(() => true, () => false),
  )

  // Bytes of no pattern, so a read from the wrong offset cannot pass for the right one.
  const payload = join(scratch, 'payload.bin')
  const bytes = randomBytes(SIZE)
  writeFileSync(payload, bytes)
  const digest = createHash('sha256').update(bytes).digest('hex')

  const sender = start(sluice, ['send', payload, '--relay', RELAY_URL, '--keep'], {
    SLUICE_HOME: join(scratch, 'home'),
  })
  let ticket = null
  let printed = ''
  sender.stdout.on('data', (chunk) => {
    printed += chunk
    ticket ??= printed.match(/sluice1[0-9a-z]{20,}/i)?.[0] ?? null
  })
  await until('the sender printing a ticket', 60, () => ticket !== null)

  // The whole ticket goes in the fragment, which never leaves the browser, and the tab reads it
  // with the same decoder as the native build. `size` is the file's, which the page needs before
  // it has read the manifest; the ticket's own size is the hash sequence's.
  const fragment = new URLSearchParams({ ticket, size: String(SIZE) })

  // A folder for the tabs to receive, served by a native send until the run ends.
  const folder = join(scratch, 'offered')
  for (const [path, len, seed] of TREE) {
    mkdirSync(dirname(join(folder, path)), { recursive: true })
    writeFileSync(join(folder, path), generated(len, seed))
  }
  const folderSender = start(sluice, ['send', join(folder, 'album'), '--relay', RELAY_URL, '--keep'], {
    SLUICE_HOME: join(scratch, 'folder-home'),
  })
  let folderTicket = null
  let folderPrinted = ''
  folderSender.stdout.on('data', (chunk) => {
    folderPrinted += chunk
    folderTicket ??= folderPrinted.match(/sluice1[0-9a-z]{20,}/i)?.[0] ?? null
  })
  await until('the folder sender printing a ticket', 60, () => folderTicket !== null)

  const server = await serve()
  const base = `http://127.0.0.1:${server.address().port}`
  const page = `${base}/proof/index.html#${fragment}`
  let failed = false
  const browsers = { chromium, firefox }
  const names = (process.env.BROWSERS ?? 'chromium,firefox').split(',')
  for (const browser of names.map((name) => browsers[name])) {
    const launched = await browser.launch()
    try {
      const tab = await launched.newPage()
      // What the tab says is in the log, so a failure in CI says why.
      tab.on('console', (message) => console.log(`  [${browser.name()} console] ${message.text()}`))
      tab.on('requestfailed', (request) =>
        console.log(`  [${browser.name()} request failed] ${request.url()} ${request.failure()?.errorText}`),
      )
      await tab.goto(page)
      await tab.waitForFunction(() => document.title === 'done' || document.title === 'failed', null, {
        timeout: 120_000,
      })
      const out = await tab.locator('#out').innerText()
      const ok =
        out.includes(`sha256 ${digest}`) &&
        out.includes(`windows ${WINDOWS}`) &&
        out.includes('key exchange X25519MLKEM768')
      console.log(`${browser.name()}: ${ok ? 'ok' : 'FAILED'}\n${out}\n`)
      // Every check runs whatever the one before it said, so a run reports all three.
      const sent = await tabSends(launched, browser.name(), base, sluice)
      const received = await tabReceives(launched, browser.name(), base, folderTicket)
      failed = failed || !ok || !sent || !received
    } finally {
      await launched.close()
    }
  }
  server.close()
  if (failed) throw new Error('a browser did not send or receive over X25519MLKEM768')
}

try {
  await main()
} catch (error) {
  console.error(String(error))
  process.exitCode = 1
} finally {
  for (const child of children) child.kill()
  rmSync(scratch, { recursive: true, force: true })
}
