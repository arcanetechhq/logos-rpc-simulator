// Orchestrate the simulator and check the separate indexer process after each stage.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('..', import.meta.url))
const binary = process.argv[2]
  ? resolve(process.argv[2])
  : resolve(process.env.CARGO_TARGET_DIR ?? join(root, 'target'), 'debug/logos-rpc-simulator')
const reportPath = process.env.LOGOS_REORG_REPORT
const scenarioPath = join(root, 'scenarios/reorg-v1.json')
const scenarioBytes = readFileSync(scenarioPath)
const scenario = JSON.parse(scenarioBytes)
const stageFixture = name => JSON.parse(readFileSync(join(root, 'scenarios', scenario.blocks[name].body)))
const fixtures = Object.fromEntries(Object.keys(scenario.blocks).map(name => [name, stageFixture(name)]))
const ids = (...names) => names.map(name => fixtures[name].header.id)
const temporary = mkdtempSync(join(tmpdir(), 'logos-reorg-'))
const ready = join(temporary, 'ready.json')
const children = []
const report = {
  outcome: 'failed',
  scenario: 'reorg-v1',
  schema_version: scenario.schema_version,
  manifest_sha256: createHash('sha256').update(scenarioBytes).digest('hex'),
  stages: [],
}

function start(command, args, stdio) {
  const child = spawn(command, args, { stdio })
  const closed = new Promise(done => {
    child.once('close', (code, signal) => done(new Error(`${command} stopped (${signal ?? code})`)))
    child.once('error', done)
  })
  children.push({ child, closed })
  return { child, closed }
}

async function expectResponse(promise, processClosed, label) {
  const timedOut = delay(10_000, null, { ref: false }).then(() => {
    throw new Error(`Timed out waiting for ${label}`)
  })
  return await Promise.race([promise, processClosed.then(error => { throw error }), timedOut])
}

let base
async function rpc(route, options) {
  const response = await fetch(new URL(route, base), { ...options, signal: AbortSignal.timeout(5_000) })
  assert.ok(response.ok, `${route}: HTTP ${response.status}`)
  return response.json()
}

async function waitForReady() {
  while (!existsSync(ready)) await delay(25, null, { ref: false })
  return JSON.parse(readFileSync(ready, 'utf8'))
}

function expectIndex(snapshot, canonical, lib, records, removed = []) {
  assert.deepEqual(snapshot.canonical, canonical)
  assert.equal(snapshot.tip, canonical.at(-1))
  assert.equal(snapshot.lib, lib)
  assert.deepEqual(snapshot.records.map(({ text, status }) => [text, status]), records)
  assert.deepEqual(snapshot.removed, removed)
  assert.deepEqual(snapshot.counts, {
    provisional: records.filter(record => record[1] === 'provisional').length,
    finalized: records.filter(record => record[1] === 'finalized').length,
  })
}

try {
  report.simulator = execFileSync(binary, ['--version'], { encoding: 'utf8', timeout: 5_000 }).trim()
  const simulator = start(binary, ['serve', scenarioPath, '--listen', '127.0.0.1:0', '--ready-file', ready],
    ['ignore', 'ignore', 'inherit'])
  const address = await expectResponse(waitForReady(), simulator.closed, 'simulator readiness')
  assert.equal(address.stage, 'baseline')
  base = address.base_url
  report.bedrock = await rpc('/version')

  const indexer = start(process.execPath, [join(root, 'examples/reorg-indexer.mjs'), base],
    ['pipe', 'pipe', 'inherit'])
  let inputError
  indexer.child.stdin.on('error', error => { inputError = error })
  const lines = createInterface({ input: indexer.child.stdout })[Symbol.asyncIterator]()

  async function check(stage, canonical, lib, records, removed) {
    if (inputError) throw inputError
    indexer.child.stdin.write('sync\n')
    const line = await expectResponse(lines.next(), indexer.closed, 'indexer snapshot')
    assert.ok(!line.done, 'indexer closed its output')
    const snapshot = JSON.parse(line.value)
    report.stages.push({ stage, index: snapshot })
    expectIndex(snapshot, canonical, lib, records, removed)
    return snapshot
  }

  async function advance(from, to) {
    const reply = await rpc('/__sim/advance', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ from, to }),
    })
    assert.equal(reply.stage, to)
  }

  const [anchor, orphan, selected] = ids('C', 'A', 'B1')
  await check('baseline', ids('C'), anchor, [])
  console.log('baseline      No indexed records')

  await advance('baseline', 'provisional')
  await check('provisional', ids('C', 'A'), anchor, [['old-branch', 'provisional']])
  console.log('provisional   Indexed old-branch above LIB')

  await advance('provisional', 'reorg')
  await check('reorg', ids('C', 'B1', 'B2'), anchor, [['new-branch', 'provisional']], [orphan])
  assert.deepEqual(await rpc(`/cryptarchia/blocks/${orphan}`), fixtures.A)
  report.stages.at(-1).displaced_block_http_status = 200
  console.log('reorg         Rolled back old-branch (block by ID still HTTP 200)')
  console.log('              Indexed new-branch above LIB')

  await advance('reorg', 'finalized')
  const finalizedIndex = await check('finalized', ids('C', 'B1', 'B2', 'B3'), selected, [['new-branch', 'finalized']])
  const pruned = await fetch(new URL(`/cryptarchia/blocks/${orphan}`, base), { signal: AbortSignal.timeout(5_000) })
  report.stages.at(-1).displaced_block_http_status = pruned.status
  assert.equal(pruned.status, 404)
  assert.deepEqual(await pruned.json(), { code: 404, message: 'Not found' })
  const repeatedIndex = await check('repeated-read', ids('C', 'B1', 'B2', 'B3'), selected, [['new-branch', 'finalized']])
  assert.deepEqual(repeatedIndex, finalizedIndex)
  console.log('finalized     One finalized new-branch record after repeated reads')
  console.log('              Pruned old block returns HTTP 404')

  report.diagnostics = await rpc('/__sim/state')
  assert.ok(report.diagnostics.requests.every(request => request.outcome !== 'unsupported'))
  report.outcome = 'passed'
  console.log('PASS          Index and record counts match the accepted history')
} catch (error) {
  report.error = error.message
  if (base && !report.diagnostics) {
    try {
      report.diagnostics = await rpc('/__sim/state')
    } catch (diagnosticError) {
      report.diagnostics_error = diagnosticError.message
    }
  }
  throw error
} finally {
  for (const { child, closed } of children.reverse()) {
    if (child.pid && child.exitCode === null && child.signalCode === null) child.kill()
    await closed
  }
  rmSync(temporary, { recursive: true })
  if (reportPath) writeFileSync(reportPath, JSON.stringify(report, null, 2) + '\n')
}
