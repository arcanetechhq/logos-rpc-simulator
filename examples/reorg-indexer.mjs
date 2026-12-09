// Minimal persistent consumer of the read-only Bedrock API.
import assert from 'node:assert/strict'
import { createInterface } from 'node:readline'

const baseUrl = process.argv[2]
assert.ok(baseUrl, 'usage: node examples/reorg-indexer.mjs BASE_URL')

async function rpc(route) {
  const response = await fetch(new URL(route, baseUrl), { signal: AbortSignal.timeout(5_000) })
  assert.ok(response.ok, `${route}: HTTP ${response.status}`)
  return response.json()
}

function inscriptions(block) {
  return block.transactions.flatMap(({ mantle_tx: tx }) =>
    tx.ops.flatMap(({ opcode, payload }, index) => {
      if (opcode !== 17) return []
      return [{
        id: `${tx.hash}:${index}`,
        text: Buffer.from(payload.inscription, 'hex').toString('utf8'),
      }]
    }),
  )
}

let branch = []
let anchor
let previousLib

async function sync() {
  const { cryptarchia_info: head } = await rpc('/cryptarchia/info')
  assert.equal(head.state, 'Online')
  const checkpoint = anchor ?? head.lib
  const range = new URLSearchParams({ from: head.tip, to: checkpoint })
  const ids = (await rpc(`/cryptarchia/headers?${range}`)).reverse()
  assert.equal(ids[0], checkpoint, 'history must reach the indexed anchor')
  assert.equal(ids.at(-1), head.tip)
  assert.equal(new Set(ids).size, ids.length)
  const libIndex = ids.indexOf(head.lib)
  assert.ok(libIndex >= 0, 'LIB must be in the accepted history')
  if (previousLib) {
    const previousLibIndex = ids.indexOf(previousLib)
    assert.ok(previousLibIndex >= 0 && previousLibIndex <= libIndex, 'finalized history changed')
  }

  let commonLength = 0
  while (commonLength < branch.length && branch[commonLength].id === ids[commonLength]) {
    commonLength++
  }
  const removed = branch.slice(commonLength).map(block => block.id)
  const added = await Promise.all(ids.slice(commonLength).map(async (id, index) => {
    const block = await rpc(`/cryptarchia/blocks/${id}`)
    assert.equal(block.header.id, id)
    const parent = ids[commonLength + index - 1]
    if (parent) assert.equal(block.header.parent_block, parent)
    return { id, records: inscriptions(block) }
  }))
  const latest = (await rpc('/cryptarchia/info')).cryptarchia_info
  assert.deepEqual(latest, head, 'Bedrock changed during the sync')

  branch = [...branch.slice(0, commonLength), ...added]
  anchor = checkpoint
  previousLib = head.lib
  const records = branch.flatMap((block, index) => block.records.map(record => ({
    ...record,
    status: index <= libIndex ? 'finalized' : 'provisional',
  })))
  assert.equal(new Set(records.map(record => record.id)).size, records.length)
  const counts = { provisional: 0, finalized: 0 }
  for (const record of records) counts[record.status]++
  return { tip: head.tip, lib: head.lib, canonical: ids, removed, records, counts }
}

const commands = createInterface({ input: process.stdin })
for await (const command of commands) {
  assert.equal(command, 'sync')
  console.log(JSON.stringify(await sync()))
}
