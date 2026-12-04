// Loads the native module napi-rs built for this platform: `sluice.<platform>-<arch>[-abi].node`
// from `napi build --platform`, or `sluice.node` from a plain local build.
'use strict'

const { existsSync } = require('node:fs')
const { join } = require('node:path')

function abi() {
  if (process.platform === 'win32') return '-msvc'
  if (process.platform !== 'linux') return ''
  const report = process.report?.getReport?.()
  return report?.header?.glibcVersionRuntime ? '-gnu' : '-musl'
}

const candidates = [
  `sluice.${process.platform}-${process.arch}${abi()}.node`,
  'sluice.node',
]
const found = candidates.map((name) => join(__dirname, name)).find(existsSync)
if (!found) {
  throw new Error(`no Sluice native module for ${process.platform}-${process.arch}; looked for ${candidates.join(', ')}`)
}
module.exports = require(found)
