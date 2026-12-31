import { test } from 'node:test'
import assert from 'node:assert/strict'
import { AccountGuard, ENV_OFFLINE_UNTIL, ENV_PLAYER_ID, ENV_PRODUCT, ENV_TOKEN, readLaunchContext, resolveBaseUrl } from '../src/index.ts'
import type { GuardOptions, LaunchContext } from '../src/index.ts'

const PRODUCT = 'grimoire.ashen-crown'
const TOKEN = 'A'.repeat(43)
const PLAYER = 'ab'.repeat(16)
const NOW0 = 1_800_000_000_000
const OK = { productId: PRODUCT, playerId: PLAYER, recheckSeconds: 900, offlineGraceSeconds: 1800 }
const LAUNCH: LaunchContext = { token: TOKEN, productId: PRODUCT, playerId: PLAYER, offlineUntil: null }

const reply = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

function guard(responses: Array<Response | Error>, over: Partial<GuardOptions> = {}) {
  let t = NOW0
  const calls: Array<{ url: string; init: RequestInit }> = []
  const queue = [...responses]
  const g = new AccountGuard({
    productId: PRODUCT,
    launch: LAUNCH,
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
  return { g, calls, advance: (ms: number) => (t += ms) }
}
const denied = (reason: string) => ({ status: 'denied', reason })

test('readLaunchContext: valid values are read, malformed ones count as absent, consume deletes them', () => {
  const env: Record<string, string | undefined> = { [ENV_TOKEN]: TOKEN, [ENV_PRODUCT]: PRODUCT, [ENV_PLAYER_ID]: PLAYER, [ENV_OFFLINE_UNTIL]: '1800000000000', OTHER: 'x' }
  assert.deepEqual(readLaunchContext(env), { token: TOKEN, productId: PRODUCT, playerId: PLAYER, offlineUntil: NOW0 })
  const none = { token: null, productId: null, playerId: null, offlineUntil: null }
  assert.deepEqual(readLaunchContext({ [ENV_TOKEN]: 'short', [ENV_PRODUCT]: 'Not Valid!', [ENV_PLAYER_ID]: 'xyz', [ENV_OFFLINE_UNTIL]: 'soon' }), none)
  assert.deepEqual(readLaunchContext({}), none)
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

test('signed in: sends only the bearer token, refuses redirects and cookies, state carries no token', async () => {
  const { g, calls } = guard([reply(200, OK)])
  assert.equal(g.playerId, PLAYER) // known from the launcher before the first answer
  assert.equal(g.canPlay, false) // but not playable before the server confirmed (pending)
  const s = await g.check()
  assert.equal(s.status, 'signedIn')
  assert.equal(g.canPlay, true)
  assert.equal(g.canPurchase, true)
  assert.equal(g.playerId, PLAYER)
  assert.equal(calls[0]!.url, 'https://grimoire-interactive.de/api/account/game-session')
  const init = calls[0]!.init
  assert.deepEqual(init.headers, { Authorization: `Bearer ${TOKEN}`, Accept: 'application/json' })
  assert.equal(init.redirect, 'error')
  assert.equal(init.credentials, 'omit')
  assert.equal(init.cache, 'no-store')
  assert.ok(!JSON.stringify(g.state).includes(TOKEN))
})

test('no guest mode: without token and without a valid offline start the game is locked, with no request', async () => {
  const { g, calls } = guard([], { launch: { token: null, productId: null, playerId: null, offlineUntil: null } })
  assert.deepEqual(await g.check(), denied('not_launched'))
  assert.equal(g.canPlay, false)
  assert.equal(g.playerId, null)
  assert.equal(calls.length, 0)
})

test('a launcher-granted offline start works until its deadline, only for the right product and with a player id', async () => {
  const mk = (over: Partial<LaunchContext>) => guard([], { launch: { token: null, productId: PRODUCT, playerId: PLAYER, offlineUntil: NOW0 + 60_000, ...over } })
  const a = mk({})
  const s = await a.g.check()
  assert.equal(s.status, 'offline')
  assert.equal(a.g.canPlay, true)
  assert.equal(a.g.canPurchase, false) // never offline
  assert.equal(a.g.playerId, PLAYER)
  a.advance(61_000)
  assert.deepEqual(a.g.state, denied('grace_expired'))
  assert.equal(a.g.canPlay, false)
  assert.equal(a.g.playerId, null)
  assert.deepEqual(await mk({ productId: 'grimoire.other' }).g.check(), denied('product_mismatch'))
  assert.deepEqual(await mk({ productId: null }).g.check(), denied('not_launched'))
  assert.deepEqual(await mk({ playerId: null }).g.check(), denied('not_launched'))
  assert.deepEqual(await mk({ offlineUntil: NOW0 - 1 }).g.check(), denied('not_launched'))
  assert.equal(a.calls.length, 0)
})

test('start(): an offline start without a token reports the end of its deadline through onChange', async (ctx) => {
  ctx.mock.timers.enable({ apis: ['setTimeout'] })
  const seen: string[] = []
  const { g, calls, advance } = guard([], {
    launch: { token: null, productId: PRODUCT, playerId: PLAYER, offlineUntil: NOW0 + 90_000 },
    onChange: (s) => seen.push(s.status === 'denied' ? s.reason : s.status),
  })
  const run = async (ms: number) => {
    advance(ms)
    ctx.mock.timers.tick(ms)
    await new Promise((r) => setImmediate(r))
  }
  await g.start()
  assert.equal(g.canRecover, false)
  await run(30_000)
  await run(30_000)
  assert.equal(seen.at(-1), 'offline')
  await run(30_000)
  assert.equal(seen.at(-1), 'grace_expired')
  assert.equal(g.canPlay, false)
  assert.deepEqual(await g.check(), denied('grace_expired')) // "retry" keeps the reason
  assert.equal(calls.length, 0)
  g.stop()
})

test('server verdicts: invalid token, wrong product, malformed answers all lock the game', async () => {
  assert.deepEqual(await guard([reply(401, { error: 'invalid_token' })]).g.check(), denied('invalid_token'))
  assert.deepEqual(await guard([reply(200, { ...OK, productId: 'grimoire.other' })]).g.check(), denied('product_mismatch'))
  assert.deepEqual(await guard([reply(200, { ...OK, playerId: 'nope' })]).g.check(), denied('bad_response'))
  assert.deepEqual(await guard([reply(200, {})]).g.check(), denied('bad_response'))
  assert.deepEqual(await guard([reply(404, {})]).g.check(), denied('bad_response'))
  assert.deepEqual(await guard([new Response('<html>', { status: 200 })]).g.check(), denied('bad_response'))
})

test('logging out in the launcher (invalid_token) stops a session that was signed in before', async () => {
  const { g } = guard([reply(200, OK), reply(401, { error: 'invalid_token' })])
  await g.check()
  assert.equal(g.canPlay, true)
  assert.deepEqual(await g.check(), denied('invalid_token'))
  assert.equal(g.canPlay, false)
  assert.equal(g.playerId, null)
  assert.equal(g.bearer, null)
})

test('an expired token after a successful start keeps the session alive and stops further checks; before a start it locks', async () => {
  const a = guard([reply(200, OK), reply(401, { error: 'token_expired' })])
  await a.g.check()
  const s = await a.g.check()
  assert.equal(s.status, 'signedIn')
  if (s.status === 'signedIn') assert.equal(s.nextCheckAt, null)
  assert.equal(a.g.canPlay, true)
  assert.deepEqual(await guard([reply(401, { error: 'token_expired' })]).g.check(), denied('token_expired'))
})

test('offline: inside the server-given grace the game goes on, after it the game stops; recovery signs in again', async () => {
  const { g, advance } = guard([reply(200, OK), new TypeError('network'), reply(503, {}), new TypeError('network'), reply(200, OK)])
  await g.check()
  advance(15 * 60_000)
  const off = await g.check()
  assert.equal(off.status, 'offline')
  assert.equal(g.canPlay, true)
  assert.equal(g.canPurchase, false)
  assert.equal(g.playerId, PLAYER)
  advance(10 * 60_000)
  assert.equal((await g.check()).status, 'offline') // 503 counts as unreachable, not as a verdict
  advance(10 * 60_000) // 35 minutes after the last success, grace is 30
  assert.deepEqual(await g.check(), denied('grace_expired'))
  assert.equal(g.canPlay, false)
  assert.equal((await g.check()).status, 'signedIn')
  assert.equal(g.canPlay, true)
})

test('first check offline without a launcher grant locks the game so it can offer "retry"; 429 behaves the same', async () => {
  assert.deepEqual(await guard([new TypeError('network')]).g.check(), denied('offline'))
  assert.deepEqual(await guard([reply(429, {})]).g.check(), denied('offline'))
})

test('the server cannot stretch the policy: recheck and grace are clamped', async () => {
  const a = guard([reply(200, { ...OK, recheckSeconds: 10 ** 9, offlineGraceSeconds: 10 ** 9 }), new TypeError('x')])
  const s = await a.g.check()
  if (s.status === 'signedIn') assert.equal(s.nextCheckAt! - s.verifiedAt, 3600 * 1000)
  a.advance(3600 * 1000 + 1)
  assert.deepEqual(await a.g.check(), denied('grace_expired')) // grace capped at one hour
  const b = guard([reply(200, { ...OK, recheckSeconds: 1, offlineGraceSeconds: 1 })])
  const t = await b.g.check()
  if (t.status === 'signedIn') assert.equal(t.nextCheckAt! - t.verifiedAt, 60 * 1000)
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
  assert.deepEqual(seen, ['signedIn'])
})

test('bearer: handed out only while signed in, for the game\'s own shop or cloud-save calls; stop() drops it from memory', async () => {
  const { g, calls } = guard([reply(200, OK)])
  assert.equal(g.bearer, null) // not before the server confirmed
  await g.check()
  assert.equal(g.bearer, TOKEN)
  g.stop()
  assert.equal(g.bearer, null)
  assert.deepEqual(await g.check(), denied('not_launched'))
  assert.equal(calls.length, 1)
})

test('a product id that is compiled in must be well formed', () => {
  assert.throws(() => new AccountGuard({ productId: 'Bad Id', launch: { token: null, productId: null, playerId: null, offlineUntil: null } }))
})
