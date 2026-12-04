// Drive a running Sluice daemon from JavaScript under Bun, with a client generated at load time from
// proto/sluice/v1 by @grpc/proto-loader. With `sluice daemon --root <folder>` running:
//
//   bun install --cwd sdk/clients/js && bun sdk/clients/js/sluice-client.mjs
//
// The daemon listens on a Unix socket in its home, `$SLUICE_HOME/run/control.sock`, in a folder only
// this user can open (ADR 0037). gRPC's `unix:` target dials it; nothing listens on a TCP port.

import { realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import grpc from '@grpc/grpc-js'
import loader from '@grpc/proto-loader'

const PROTO = resolve(fileURLToPath(new URL('../../../proto/sluice/v1/control.proto', import.meta.url)))

function socketPath() {
  let home = process.env.SLUICE_HOME
  if (!home) {
    const data =
      process.platform === 'darwin'
        ? join(homedir(), 'Library', 'Application Support')
        : (process.env.XDG_DATA_HOME ?? join(homedir(), '.local', 'share'))
    home = join(data, 'sluice')
  }
  return join(realpathSync(home), 'run', 'control.sock')
}

const definition = loader.loadSync(PROTO, { keepCase: true, longs: Number, defaults: true })
const { ControlService } = grpc.loadPackageDefinition(definition).sluice.v1
const control = new ControlService(`unix:${socketPath()}`, grpc.credentials.createInsecure())
const call = (method) =>
  new Promise((done, fail) =>
    control[method]({}, { deadline: Date.now() + 10_000 }, (error, answer) =>
      error ? fail(error) : done(answer),
    ),
  )

try {
  const version = await call('Version')
  const roots = await call('ListRoots')
  const jobs = await call('ListJobs')
  console.log(
    JSON.stringify({
      version: version.version,
      protocol: version.protocol,
      roots: roots.roots.map((root) => root.name),
      jobs: jobs.jobs.length,
    }),
  )
} finally {
  control.close()
}
