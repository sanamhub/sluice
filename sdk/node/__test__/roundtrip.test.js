'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { Sluice } = require('..')

test('a file goes out and comes back', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'sluice-node-'))
  const source = path.join(root, 'hello.txt')
  fs.writeFileSync(source, 'hello from node')
  const client = new Sluice({ home: path.join(root, 'home') })
  const send = await client.send([source])
  const ticket = send.ticket()
  assert.match(ticket, /^sluice1/)
  const listed = await client.inspect(ticket)
  assert.deepEqual(listed.map((e) => e.path), ['hello.txt'])

  const recv = client.receive(ticket, path.join(root, 'out'))
  const events = []
  for (let e = await recv.nextEvent(); e !== null; e = await recv.nextEvent()) events.push(JSON.parse(e).event)
  assert.ok(events.includes('done'), events.join(','))
  assert.equal(JSON.parse(await recv.wait()).outcome, 'received')
  assert.equal(fs.readFileSync(path.join(root, 'out', 'hello.txt'), 'utf8'), 'hello from node')
  assert.equal(JSON.parse(await send.wait()).outcome, 'sent')
})

test('a bad ticket throws a policy error', () => {
  const client = new Sluice()
  assert.throws(() => client.receive('not a ticket', '.'), (e) => JSON.parse(e.message).kind === 'policy')
})
