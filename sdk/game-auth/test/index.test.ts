import { test } from 'node:test'
import assert from 'node:assert/strict'
import { ENV_OFFLINE_UNTIL, ENV_PRODUCT, ENV_TOKEN, EntitlementGuard, readLaunchContext, resolveBaseUrl } from '../src/index.ts'
import type { GuardOptions } from '../src/index.ts'

const PRODUCT = 'grimoire.ashen-crown'
const TOKEN = 'A'.repeat(43)
const PLAYER = 'ab'.repeat(16)
const OK = { owned: true, productId: PRODUCT, playerId: PLAYER, recheckSeconds: 900, offlineGraceSeconds: 1800 }

const reply = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

function guard(responses: Array<Response | Error>, over: Partial<GuardOptions> = {}) {
  let t = 1_800_000_000_000
  const calls: Array<{ url: string; init: RequestInit }> = []
  const queue = [...responses]
  const g = new EntitlementGuard({
    productId: PRODUCT,
    launch: { token: TOKEN, productId: PRODUCT, offlineUntil: null },
    now: () => t,
    fetch: (async (url: string, init: RequestInit) => {
      calls.push({ url, init })
      const next = queue.shift()
      if (!next) throw new Error('no more responses')
      if (next instanceof Error) throw next
      return next
    }) as typeof fetch,
    ...over,
  })
  return { g, calls, advance: (ms: number) => (t += ms), at: () => t }
}

test('readLaunchContext: valid values are read, malformed ones count as absent, consume deletes them', () => {
  const env: Record<string, string | undefined> = { [ENV_TOKEN]: TOKEN, [ENV_PRODUCT]: PRODUCT, [ENV_OFFLINE_UNTIL]: '1800000000000', OTHER: 'x' }
  assert.deepEqual(readLaunchContext(env), { token: TOKEN, productId: PRODUCT, offlineUntil: 1_800_000_000_000 })
  assert.deepEqual(readLaunchContext({ [ENV_TOKEN]: 'short', [ENV_PRODUCT]: 'Not Valid!', [ENV_OFFLINE_UNTIL]: 'soon' }), { token: null, productId: null, offlineUntil: null })
  assert.deepEqual(readLaunchContext({}), { token: null, productId: null, offlineUntil: null })
  readLaunchContext(env, { consume: true })
  assert.deepEqual(Object.keys(env), ['OTHER'])
})

test('base url: https only, a plain origin only; http only for 127.0.0.1 when explicitly allowed', () => {
  assert.equal(resolveBaseUrl(undefined), 'https://grimoire-interactive.de')
  assert.throws(() => resolveBaseUrl('http://grimoire-interactive.de'))
  assert.throws(() => resolveBaseUrl('http://127.0.0.1:8787'))
  assert.equal(resolveBaseUrl('http://127.0.0.1:8787', true), 'http://127.0.0.1:8787')
  assert.throws(() => resolveBaseUrl('http://localhost:8787', true))
  assert.throws(() => resolveBaseUrl('https://user:pw@grimoire-interactive.de'))
  assert.throws(() => resolveBaseUrl('https://grimoire-interactive.de/path'))
  assert.throws(() => resolveBaseUrl('https://grimoire-interactive.de/?x=1'))
})

test('verified: sends only the bearer token, refuses redirects and cookies, state carries no token', async () => {
  const { g, calls } = guard([reply(200, OK)])
  const s = await g.check()
  assert.equal(s.status, 'verified')
  assert.equal(g.canPlay, true)
  assert.equal(calls[0]!.url, 'https://grimoire-interactive.de/api/account/game-entitlement')
  const init = calls[0]!.init
  assert.deepEqual(init.headers, { Authorization: `Bearer ${TOKEN}`, Accept: 'application/json' })
  assert.equal(init.redirect, 'error')
  assert.equal(init.credentials, 'omit')
  assert.equal(init.cache, 'no-store')
  assert.ok(!JSON.stringify(g.state).includes(TOKEN))
  if (s.status === 'verified') assert.equal(s.playerId, PLAYER)
})

test('no token and no offline permission: denied(not_launched) without any request', async () => {
  const { g, calls } = guard([], { launch: { token: null, productId: null, offlineUntil: null } })
  assert.deepEqual(await g.check(), { status: 'denied', reason: 'not_launched' })
  assert.equal(g.canPlay, false)
  assert.equal(calls.length, 0)
})

test('a launcher-granted offline start works until its deadline, only for the right product', async () => {
  const mk = (over: object) => guard([], { launch: { token: null, productId: PRODUCT, offlineUntil: 1_800_000_000_000 + 60_000, ...over } })
  const a = mk({})
  assert.equal((await a.g.check()).status, 'offline')
  assert.equal(a.g.canPlay, true)
  a.advance(61_000)
  assert.deepEqual(a.g.state, { status: 'denied', reason: 'grace_expired' })
  assert.equal(a.g.canPlay, false)
  assert.deepEqual(await mk({ productId: 'grimoire.other' }).g.check(), { status: 'denied', reason: 'product_mismatch' })
  assert.deepEqual(await mk({ productId: null }).g.check(), { status: 'denied', reason: 'not_launched' })
  assert.equal(a.calls.length, 0)
})

test('server verdicts: not_entitled, invalid_token and a wrong product in the answer all deny', async () => {
  assert.deepEqual(await guard([reply(403, { error: 'not_entitled' })]).g.check(), { status: 'denied', reason: 'not_entitled' })
  assert.deepEqual(await guard([reply(401, { error: 'invalid_token' })]).g.check(), { status: 'denied', reason: 'invalid_token' })
  assert.deepEqual(await guard([reply(200, { ...OK, productId: 'grimoire.other' })]).g.check(), { status: 'denied', reason: 'product_mismatch' })
  assert.deepEqual(await guard([reply(200, { ...OK, owned: false })]).g.check(), { status: 'denied', reason: 'bad_response' })
  assert.deepEqual(await guard([reply(200, { ...OK, playerId: 'nope' })]).g.check(), { status: 'denied', reason: 'bad_response' })
  assert.deepEqual(await guard([reply(404, {})]).g.check(), { status: 'denied', reason: 'bad_response' })
  assert.deepEqual(await guard([new Response('<html>', { status: 200 })]).g.check(), { status: 'denied', reason: 'bad_response' })
})

test('the launcher login ending (invalid_token) stops a session that was verified before', async () => {
  const { g } = guard([reply(200, OK), reply(401, { error: 'invalid_token' })])
  await g.check()
  assert.equal(g.canPlay, true)
  assert.deepEqual(await g.check(), { status: 'denied', reason: 'invalid_token' })
  assert.equal(g.canPlay, false)
})

test('an expired token after a successful start keeps the session alive and stops further checks; before a start it denies', async () => {
  const a = guard([reply(200, OK), reply(401, { error: 'token_expired' })])
  await a.g.check()
  const s = await a.g.check()
  assert.equal(s.status, 'verified')
  if (s.status === 'verified') assert.equal(s.nextCheckAt, null)
  assert.equal(a.g.canPlay, true)
  assert.deepEqual(await guard([reply(401, { error: 'token_expired' })]).g.check(), { status: 'denied', reason: 'token_expired' })
})

test('offline: inside the server-given grace the game goes on, after it the game stops; recovery verifies again', async () => {
  const { g, advance } = guard([reply(200, OK), new TypeError('network'), reply(503, {}), new TypeError('network'), reply(200, OK)])
  await g.check()
  advance(15 * 60_000)
  const off = await g.check()
  assert.equal(off.status, 'offline')
  assert.equal(g.canPlay, true)
  advance(10 * 60_000)
  assert.equal((await g.check()).status, 'offline') // 503 counts as unreachable, not as a verdict
  advance(10 * 60_000) // 35 minutes after the last success, grace is 30
  assert.deepEqual(await g.check(), { status: 'denied', reason: 'grace_expired' })
  assert.equal(g.canPlay, false)
  assert.equal((await g.check()).status, 'verified')
  assert.equal(g.canPlay, true)
})

test('first check offline is denied(offline) so the game can show "retry"; 429 behaves the same', async () => {
  assert.deepEqual(await guard([new TypeError('network')]).g.check(), { status: 'denied', reason: 'offline' })
  assert.deepEqual(await guard([reply(429, {})]).g.check(), { status: 'denied', reason: 'offline' })
})

test('the server cannot stretch the policy: recheck and grace are clamped', async () => {
  const a = guard([reply(200, { ...OK, recheckSeconds: 10 ** 9, offlineGraceSeconds: 10 ** 9 }), new TypeError('x')])
  const s = await a.g.check()
  if (s.status === 'verified') assert.equal(s.nextCheckAt! - s.verifiedAt, 3600 * 1000)
  a.advance(3600 * 1000 + 1)
  assert.deepEqual(await a.g.check(), { status: 'denied', reason: 'grace_expired' }) // grace capped at one hour
  const b = guard([reply(200, { ...OK, recheckSeconds: 1, offlineGraceSeconds: 1 })])
  const t = await b.g.check()
  if (t.status === 'verified') assert.equal(t.nextCheckAt! - t.verifiedAt, 60 * 1000)
})

test('concurrent checks share one request; listeners hear every change; a throwing listener is harmless', async () => {
  const { g, calls } = guard([reply(200, OK)])
  const seen: string[] = []
  g.onChange(() => {
    throw new Error('boom')
  })
  g.onChange((s) => seen.push(s.status))
  const [a, b] = await Promise.all([g.check(), g.check()])
  assert.equal(a, b)
  assert.equal(calls.length, 1)
  assert.deepEqual(seen, ['verified'])
})

test('stop(): drops the token from memory, so a later check cannot send it', async () => {
  const { g, calls } = guard([reply(200, OK)])
  await g.check()
  g.stop()
  assert.deepEqual(await g.check(), { status: 'denied', reason: 'not_launched' })
  assert.equal(calls.length, 1)
})

test('a product id that is compiled in must be well formed', () => {
  assert.throws(() => new EntitlementGuard({ productId: 'Bad Id', launch: { token: null, productId: null, offlineUntil: null } }))
})
