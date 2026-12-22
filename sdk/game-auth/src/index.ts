/**
 * @grimoire/game-auth: lets a game ask "does the account that started me through the Grimoire Launcher own me?".
 *
 * Engine-independent on purpose: no dependencies, only `fetch`. Runs in a browser, a Tauri/Electron webview, Node and Deno/Bun.
 * Engines without JavaScript (Unity, Godot, Unreal) implement the same tiny protocol (see docs/GAME_LOGIN.md, section "Protokoll").
 *
 * What the game receives from the launcher is a GAME TOKEN: short-lived, bound to this one game, able to do exactly one thing
 * (ask the server whether the game is owned). It is not the launcher's access or refresh token, and it never carries the password.
 *
 * This is a convenience check, not copy protection (decision L-7): the game's files are on the player's disk.
 */

export const ENV_TOKEN = 'GRIMOIRE_GAME_TOKEN'
export const ENV_PRODUCT = 'GRIMOIRE_PRODUCT_ID'
export const ENV_OFFLINE_UNTIL = 'GRIMOIRE_OFFLINE_UNTIL'
export const DEFAULT_BASE_URL = 'https://grimoire-interactive.de'
export const ENTITLEMENT_PATH = '/api/account/game-entitlement'

export interface LaunchContext {
  /** Game token from the launcher, or null if the game was not started by the launcher. */
  token: string | null
  /** Product the launcher believes it started (cross-check against the game's own id). */
  productId: string | null
  /** Epoch ms until which the launcher allows an offline start (it could not reach the server, but the last check is recent). */
  offlineUntil: number | null
}

const TOKEN_SHAPE = /^[A-Za-z0-9_-]{43}$/
const PRODUCT_SHAPE = /^[a-z0-9][a-z0-9._-]{2,63}$/

/**
 * Reads what the launcher put into the process environment. With `consume: true` (Node/Deno style `process.env`) the variables are
 * deleted afterwards, so child processes of the game do not inherit the token.
 * Anything malformed is treated as absent: the game then simply counts as "not started by the launcher".
 */
export function readLaunchContext(env: Record<string, string | undefined>, options: { consume?: boolean } = {}): LaunchContext {
  const token = env[ENV_TOKEN]
  const product = env[ENV_PRODUCT]
  const until = env[ENV_OFFLINE_UNTIL]
  if (options.consume) for (const k of [ENV_TOKEN, ENV_PRODUCT, ENV_OFFLINE_UNTIL]) delete env[k]
  const untilMs = until !== undefined && /^[0-9]{10,16}$/.test(until) ? Number(until) : null
  return {
    token: token !== undefined && TOKEN_SHAPE.test(token) ? token : null,
    productId: product !== undefined && PRODUCT_SHAPE.test(product) ? product : null,
    offlineUntil: untilMs,
  }
}

export type DenyReason =
  | 'not_launched' //     no token from the launcher (and no valid offline start)
  | 'product_mismatch' // the launcher started a different product than this game's id
  | 'not_entitled' //     the account does not own this game (any more)
  | 'invalid_token' //    token unknown or revoked: the launcher login ended
  | 'token_expired' //    the token ran out before the first successful check: start the game through the launcher again
  | 'offline' //          first check could not reach the server
  | 'grace_expired' //    the server could not be reached for longer than the offline grace
  | 'bad_response' //     the server answered something this library does not understand

export type GuardState =
  | { status: 'pending' }
  | { status: 'verified'; productId: string; playerId: string; verifiedAt: number; nextCheckAt: number | null }
  | { status: 'offline'; productId: string; playerId: string | null; graceUntil: number; cause: 'network' | 'launcher-offline' }
  | { status: 'denied'; reason: DenyReason }

export interface GuardOptions {
  /** This game's product id, e.g. "grimoire.ashen-crown". Compiled into the game; never read from the environment. */
  productId: string
  launch: LaunchContext
  /** Fixed to the Grimoire server by default. Only https is accepted (plain http only for 127.0.0.1 and only with allowInsecureLoopback). */
  baseUrl?: string
  allowInsecureLoopback?: boolean
  /** Tauri games without CORS access can pass a fetch that runs in the native layer. */
  fetch?: typeof fetch
  /** Epoch ms clock; replaceable for tests. */
  now?: () => number
  timeoutMs?: number
  onChange?: (state: GuardState) => void
}

const MIN_RECHECK_S = 60
const MAX_RECHECK_S = 3600
const MIN_GRACE_S = 60
const MAX_GRACE_S = 3600

function clamp(v: unknown, min: number, max: number, fallback: number): number {
  return typeof v === 'number' && Number.isFinite(v) ? Math.min(max, Math.max(min, Math.floor(v))) : fallback
}

export function resolveBaseUrl(baseUrl: string | undefined, allowInsecureLoopback = false): string {
  const url = new URL(baseUrl ?? DEFAULT_BASE_URL)
  const loopback = url.protocol === 'http:' && url.hostname === '127.0.0.1' && allowInsecureLoopback
  if (url.protocol !== 'https:' && !loopback) throw new Error('Grimoire: only https is accepted for the entitlement server')
  if (url.username || url.password || url.search || url.hash || url.pathname !== '/') throw new Error('Grimoire: baseUrl must be a plain origin')
  return url.origin
}

export class EntitlementGuard {
  readonly productId: string
  private readonly launch: LaunchContext
  private token: string | null
  private readonly base: string
  private readonly doFetch: typeof fetch
  private readonly now: () => number
  private readonly timeoutMs: number
  private readonly listeners = new Set<(s: GuardState) => void>()
  private current: GuardState = { status: 'pending' }
  private lastOkAt: number | null = null
  private lastPlayerId: string | null = null
  private graceMs = MAX_GRACE_S * 1000 / 2
  private timer: ReturnType<typeof setTimeout> | null = null
  private inflight: Promise<GuardState> | null = null
  private stopped = false

  constructor(options: GuardOptions) {
    if (!PRODUCT_SHAPE.test(options.productId)) throw new Error('Grimoire: invalid productId')
    this.productId = options.productId
    this.launch = options.launch
    this.token = options.launch.token
    this.base = resolveBaseUrl(options.baseUrl, options.allowInsecureLoopback)
    this.doFetch = options.fetch ?? ((...a) => globalThis.fetch(...a))
    this.now = options.now ?? Date.now
    this.timeoutMs = options.timeoutMs ?? 8000
    if (options.onChange) this.listeners.add(options.onChange)
  }

  /** Current state. An offline grace that has run out is reported as denied('grace_expired') even before the next check. */
  get state(): GuardState {
    const s = this.current
    if (s.status === 'offline' && this.now() >= s.graceUntil) return { status: 'denied', reason: 'grace_expired' }
    return s
  }

  /** True while the game may run: verified, or offline inside the grace period. */
  get canPlay(): boolean {
    const s = this.state.status
    return s === 'verified' || s === 'offline'
  }

  onChange(listener: (s: GuardState) => void): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  /** First check plus periodic re-checks (interval chosen by the server, clamped to 1 to 60 minutes). Resolves with the first result. */
  async start(): Promise<GuardState> {
    this.stopped = false
    const first = await this.check()
    this.schedule()
    return first
  }

  stop(): void {
    this.stopped = true
    if (this.timer) clearTimeout(this.timer)
    this.timer = null
    this.token = null // the token is not needed any more; do not keep it in memory
  }

  /** One check against the server. Concurrent calls share one request. Never throws. */
  check(): Promise<GuardState> {
    this.inflight ??= this.run().finally(() => {
      this.inflight = null
    })
    return this.inflight
  }

  private set(next: GuardState): GuardState {
    this.current = next
    for (const l of this.listeners) {
      try {
        l(next)
      } catch {
        /* a broken listener must not break the check */
      }
    }
    return next
  }

  private schedule(): void {
    if (this.timer) clearTimeout(this.timer)
    this.timer = null
    if (this.stopped) return
    const s = this.current
    let at: number | null = null
    if (s.status === 'verified') at = s.nextCheckAt
    else if (s.status === 'offline') at = this.now() + 30_000 // offline: look again soon, the grace is ticking
    if (at === null) return
    const t = setTimeout(() => void this.check().then(() => this.schedule()), Math.max(1000, at - this.now()))
    ;(t as { unref?: () => void }).unref?.()
    this.timer = t
  }

  private async run(): Promise<GuardState> {
    const { launch } = this
    if (launch.productId !== null && launch.productId !== this.productId) return this.set({ status: 'denied', reason: 'product_mismatch' })
    if (this.token === null) {
      // No token. The only way in is a launcher-granted offline start (the launcher saw a recent successful check but had no network).
      if (launch.offlineUntil !== null && launch.productId === this.productId && launch.offlineUntil > this.now()) {
        return this.set({ status: 'offline', productId: this.productId, playerId: null, graceUntil: launch.offlineUntil, cause: 'launcher-offline' })
      }
      return this.set({ status: 'denied', reason: 'not_launched' })
    }

    let res: Response
    try {
      const ctl = new AbortController()
      const timer = setTimeout(() => ctl.abort(), this.timeoutMs)
      try {
        res = await this.doFetch(this.base + ENTITLEMENT_PATH, {
          method: 'GET',
          headers: { Authorization: `Bearer ${this.token}`, Accept: 'application/json' },
          redirect: 'error',
          credentials: 'omit',
          cache: 'no-store',
          signal: ctl.signal,
        })
      } finally {
        clearTimeout(timer)
      }
    } catch {
      return this.unreachable()
    }

    let body: unknown = null
    try {
      body = await res.json()
    } catch {
      /* handled by status below */
    }
    const error = body !== null && typeof body === 'object' ? (body as Record<string, unknown>).error : undefined

    if (res.status === 200) return this.accept(body)
    if (res.status === 403 && error === 'not_entitled') return this.set({ status: 'denied', reason: 'not_entitled' })
    if (res.status === 401 && error === 'token_expired') {
      // The start was proven earlier in this session: keep playing, just stop asking (the token cannot be renewed from here).
      if (this.lastOkAt !== null && this.current.status === 'verified') return this.set({ ...this.current, nextCheckAt: null })
      return this.set({ status: 'denied', reason: 'token_expired' })
    }
    if (res.status === 401) return this.set({ status: 'denied', reason: 'invalid_token' })
    if (res.status === 429 || res.status >= 500) return this.unreachable() // the server is struggling: same as offline, never a verdict
    return this.set({ status: 'denied', reason: 'bad_response' })
  }

  private accept(body: unknown): GuardState {
    const b = body !== null && typeof body === 'object' ? (body as Record<string, unknown>) : {}
    if (b.owned !== true || b.productId !== this.productId || typeof b.playerId !== 'string' || !/^[0-9a-f]{32}$/.test(b.playerId)) {
      return this.set({ status: 'denied', reason: b.owned === true && b.productId !== this.productId ? 'product_mismatch' : 'bad_response' })
    }
    const now = this.now()
    const recheck = clamp(b.recheckSeconds, MIN_RECHECK_S, MAX_RECHECK_S, 900)
    this.graceMs = clamp(b.offlineGraceSeconds, MIN_GRACE_S, MAX_GRACE_S, 1800) * 1000
    this.lastOkAt = now
    this.lastPlayerId = b.playerId
    return this.set({ status: 'verified', productId: this.productId, playerId: b.playerId, verifiedAt: now, nextCheckAt: now + recheck * 1000 })
  }

  /** The server could not be asked (network, timeout, 429, 5xx). Never a reason to deny by itself, only the grace running out is. */
  private unreachable(): GuardState {
    const now = this.now()
    if (this.lastOkAt !== null) {
      const graceUntil = this.lastOkAt + this.graceMs
      if (now < graceUntil) return this.set({ status: 'offline', productId: this.productId, playerId: this.lastPlayerId, graceUntil, cause: 'network' })
      return this.set({ status: 'denied', reason: 'grace_expired' })
    }
    return this.set({ status: 'denied', reason: 'offline' })
  }
}
