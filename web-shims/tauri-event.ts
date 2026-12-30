export type UnlistenFn = () => void

export interface Event<T = unknown> {
  event: string
  id: number
  payload: T
}

export type EventCallback<T = unknown> = (event: Event<T>) => void

const listeners = new Map<string, Set<EventCallback<any>>>()
let socket: WebSocket | null = null
let reconnectTimer: ReturnType<typeof setTimeout> | null = null
let nextId = 1

function dispatch(eventName: string, payload: unknown) {
  const callbacks = listeners.get(eventName)
  if (!callbacks?.size) return
  const event: Event<unknown> = { event: eventName, id: nextId++, payload }
  for (const cb of Array.from(callbacks)) {
    try {
      cb(event)
    } catch (error) {
      console.error(`[web-shim] event listener failed for ${eventName}:`, error)
    }
  }
}

function scheduleReconnect() {
  if (reconnectTimer !== null || typeof window === 'undefined') return
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null
    ensureSocket()
  }, 1500)
}

function ensureSocket() {
  if (typeof window === 'undefined') return
  if (
    socket &&
    (socket.readyState === WebSocket.OPEN ||
      socket.readyState === WebSocket.CONNECTING)
  ) {
    return
  }

  const wsProto = window.location.protocol === 'https:' ? 'wss:' : 'ws:'
  const ws = new WebSocket(`${wsProto}//${window.location.host}/ws/events`)
  socket = ws

  ws.onmessage = (msg) => {
    if (typeof msg.data !== 'string') return
    try {
      const parsed = JSON.parse(msg.data) as {
        event?: string
        payload?: unknown
      }
      if (typeof parsed.event === 'string') {
        dispatch(parsed.event, parsed.payload ?? null)
      }
    } catch (error) {
      console.warn('[web-shim] invalid event frame:', error)
    }
  }

  ws.onclose = () => {
    if (socket === ws) {
      socket = null
      scheduleReconnect()
    }
  }

  ws.onerror = () => {
    try {
      ws.close()
    } catch {
      // ignore close errors
    }
  }
}

export async function listen<T = unknown>(
  event: string,
  handler: EventCallback<T>,
): Promise<UnlistenFn> {
  ensureSocket()
  let set = listeners.get(event)
  if (!set) {
    set = new Set()
    listeners.set(event, set)
  }
  set.add(handler)
  return () => {
    set?.delete(handler)
  }
}

export async function once<T = unknown>(
  event: string,
  handler: EventCallback<T>,
): Promise<UnlistenFn> {
  let unlisten: UnlistenFn = () => {}
  unlisten = await listen<T>(event, (ev) => {
    unlisten()
    handler(ev)
  })
  return unlisten
}

export async function emit<T = unknown>(
  event: string,
  payload?: T,
): Promise<void> {
  dispatch(event, payload ?? null)
}
