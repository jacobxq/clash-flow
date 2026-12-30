import { invoke } from './tauri-core'

export type LogLevel = 'DEBUG' | 'INFO' | 'WARNING' | 'ERROR' | 'SILENT'

export interface Traffic {
  up: number
  down: number
  upTotal?: number
  downTotal?: number
}

export interface Memory {
  inuse: number
  oslimit: number
}

export interface Log {
  type: 'debug' | 'info' | 'warning' | 'error'
  payload: string
}

export interface Rule {
  type: string
  payload: string
  proxy: string
  size?: number
}

export interface RuleProvider {
  name: string
  type: string
  vehicleType: string
  behavior: string
  ruleCount: number
  updatedAt: string
}

export interface BaseConfig {
  port?: number
  'socks-port'?: number
  'redir-port'?: number
  'tproxy-port'?: number
  'mixed-port'?: number
  'allow-lan'?: boolean
  'bind-address'?: string
  mode?: string
  'log-level'?: string
  ipv6?: boolean
  tun?: Record<string, unknown>
  [key: string]: unknown
}

export interface ConnectionFrame {
  downloadTotal: number
  uploadTotal: number
  connections?: IConnectionsItem[] | null
  memory?: number
}

export async function updateController(controller: string): Promise<void> {
  const [host, portStr] = controller.trim().split(':')
  const port = parseInt(portStr, 10)
  await invoke('plugin:mihomo|update_controller', { host, port })
}

export async function updateSecret(secret: string): Promise<void> {
  await invoke('plugin:mihomo|update_secret', { secret })
}

export async function getVersion(): Promise<any> {
  return invoke('plugin:mihomo|get_version')
}

export async function flushFakeIp(): Promise<void> {
  await invoke('plugin:mihomo|flush_fakeip')
}

export async function flushDNS(): Promise<void> {
  await invoke('plugin:mihomo|flush_dns')
}

export async function getConnections(): Promise<any> {
  return invoke('plugin:mihomo|get_connections')
}

export async function closeAllConnections(): Promise<void> {
  await invoke('plugin:mihomo|close_all_connections')
}

export async function closeConnection(connectionId: string): Promise<void> {
  await invoke('plugin:mihomo|close_connection', { connectionId })
}

export async function getGroups(): Promise<any> {
  return invoke('plugin:mihomo|get_groups')
}

export async function getGroupByName(groupName: string): Promise<any> {
  return invoke('plugin:mihomo|get_group_by_name', { groupName })
}

export async function delayGroup(
  groupName: string,
  testUrl: string,
  timeout: number,
  keepFixed = false,
): Promise<any> {
  return invoke('plugin:mihomo|delay_group', {
    groupName,
    testUrl,
    timeout,
    keepFixed,
  })
}

export async function getProxyProviders(): Promise<any> {
  return invoke('plugin:mihomo|get_proxy_providers')
}

export async function getProxyProviderByName(
  providerName: string,
): Promise<any> {
  return invoke('plugin:mihomo|get_proxy_provider_by_name', { providerName })
}

export async function updateProxyProvider(providerName: string): Promise<void> {
  await invoke('plugin:mihomo|update_proxy_provider', { providerName })
}

export async function healthcheckProxyProvider(
  providerName: string,
): Promise<void> {
  await invoke('plugin:mihomo|healthcheck_proxy_provider', { providerName })
}

export async function healthcheckNodeInProvider(
  providerName: string,
  proxyName: string,
  testUrl: string,
  timeout: number,
): Promise<any> {
  return invoke('plugin:mihomo|healthcheck_node_in_provider', {
    providerName,
    proxyName,
    testUrl,
    timeout,
  })
}

export async function getProxies(): Promise<any> {
  return invoke('plugin:mihomo|get_proxies')
}

export async function getProxyByName(proxyName: string): Promise<any> {
  return invoke('plugin:mihomo|get_proxy_by_name', { proxiesName: proxyName })
}

export async function selectNodeForGroup(
  groupName: string,
  node: string,
): Promise<void> {
  await invoke('plugin:mihomo|select_node_for_group', { groupName, node })
}

export async function unfixedProxy(groupName: string): Promise<void> {
  await invoke('plugin:mihomo|unfixed_proxy', { groupName })
}

export async function delayProxyByName(
  proxyName: string,
  testUrl: string,
  timeout: number,
): Promise<any> {
  return invoke('plugin:mihomo|delay_proxy_by_name', {
    proxyName,
    testUrl,
    timeout,
  })
}

export async function getRules(): Promise<any> {
  return invoke('plugin:mihomo|get_rules')
}

export async function getRuleProviders(): Promise<any> {
  return invoke('plugin:mihomo|get_rule_providers')
}

export async function updateRuleProvider(providerName: string): Promise<void> {
  await invoke('plugin:mihomo|update_rule_provider', { providerName })
}

export async function getBaseConfig(): Promise<BaseConfig> {
  return invoke<BaseConfig>('plugin:mihomo|get_base_config')
}

export async function reloadConfig(
  force: boolean,
  configPath: string,
): Promise<void> {
  await invoke('plugin:mihomo|reload_config', { force, configPath })
}

export async function patchBaseConfig(
  data: Record<string, unknown>,
): Promise<void> {
  await invoke('plugin:mihomo|patch_base_config', { data })
}

export async function updateGeo(): Promise<void> {
  await invoke('plugin:mihomo|update_geo')
}

export async function restart(): Promise<void> {
  await invoke('plugin:mihomo|restart')
}

export async function upgradeCore(
  channel = 'auto',
  force = false,
): Promise<void> {
  await invoke('plugin:mihomo|upgrade_core', { channel, force })
}

export async function upgradeUi(): Promise<void> {
  await invoke('plugin:mihomo|upgrade_ui')
}

export async function upgradeGeo(): Promise<void> {
  await invoke('plugin:mihomo|upgrade_geo')
}

export async function clearAllWsConnections(): Promise<void> {
  await invoke('plugin:mihomo|clear_all_ws_connections')
}

type WsListener = (data: any) => void
type WsErrorListener = (error: string) => void

let wsIdCounter = 1

function notifyListeners<T>(set: Set<(value: T) => void>, data: T) {
  for (const listener of Array.from(set)) {
    try {
      listener(data)
    } catch (error) {
      console.error('[web-shim] MihomoWebSocket listener failed:', error)
    }
  }
}

export class MihomoWebSocket {
  static instances = new Set<MihomoWebSocket>()

  readonly id: number
  closed = false

  private readonly socket: WebSocket
  private readonly listeners = new Set<WsListener>()
  private readonly errors = new Set<WsErrorListener>()
  private pendingError: string | undefined

  private constructor(id: number, socket: WebSocket, kind: string) {
    this.id = id
    this.socket = socket

    socket.onmessage = (event) => {
      if (this.closed || typeof event.data !== 'string') return
      try {
        const message = JSON.parse(event.data) as unknown
        if (message && typeof message === 'object' && !Array.isArray(message)) {
          if (
            kind === 'connections_count' &&
            (!('count' in message) ||
              typeof (message as { count?: unknown }).count !== 'number')
          ) {
            return
          }
          notifyListeners(this.listeners, message)
        }
      } catch (err) {
        console.warn('[web-shim] invalid mihomo ws frame:', err)
      }
    }

    const emitError = (message: string) => {
      if (this.closed) return
      if (!this.errors.size) {
        this.pendingError = message
      }
      notifyListeners(this.errors, message)
    }

    socket.onerror = () => {
      emitError(`Websocket error: ${kind} connection error`)
    }

    socket.onclose = (ev) => {
      if (!this.closed) {
        emitError(`Websocket error: ${kind} closed (${ev.code})`)
      }
      MihomoWebSocket.instances.delete(this)
    }
  }

  addListener(cb: WsListener): () => void {
    this.listeners.add(cb)
    return () => {
      this.listeners.delete(cb)
    }
  }

  addErrorListener(cb: WsErrorListener): () => void {
    this.errors.add(cb)
    if (this.pendingError !== undefined) {
      const error = this.pendingError
      this.pendingError = undefined
      notifyListeners(this.errors, error)
    }
    return () => {
      this.errors.delete(cb)
    }
  }

  clearListeners(): void {
    this.listeners.clear()
    this.errors.clear()
    this.pendingError = undefined
  }

  private static async open(
    kind: string,
    query = '',
  ): Promise<MihomoWebSocket> {
    const wsProto = window.location.protocol === 'https:' ? 'wss:' : 'ws:'
    const url = `${wsProto}//${window.location.host}/ws/mihomo/${kind}${query}`
    const socket = new WebSocket(url)
    const instance = new MihomoWebSocket(wsIdCounter++, socket, kind)
    MihomoWebSocket.instances.add(instance)
    return instance
  }

  static async connect_traffic(): Promise<MihomoWebSocket> {
    return MihomoWebSocket.open('traffic')
  }

  static async connect_memory(): Promise<MihomoWebSocket> {
    return MihomoWebSocket.open('memory')
  }

  static async connect_connections(): Promise<MihomoWebSocket> {
    return MihomoWebSocket.open('connections')
  }

  static async connect_connections_count(): Promise<MihomoWebSocket> {
    return MihomoWebSocket.open('connections_count')
  }

  static async connect_logs(level?: string): Promise<MihomoWebSocket> {
    const q = level ? `?level=${encodeURIComponent(level)}` : ''
    return MihomoWebSocket.open('logs', q)
  }

  async close(): Promise<void> {
    if (this.closed) return
    this.closed = true
    this.clearListeners()
    MihomoWebSocket.instances.delete(this)
    try {
      this.socket.close()
    } catch {
      // ignore close errors
    }
  }

  static async cleanupAll(): Promise<void> {
    await Promise.all(
      Array.from(MihomoWebSocket.instances).map((instance) => instance.close()),
    )
    MihomoWebSocket.instances.clear()
  }

  static async get_all_instances(): Promise<MihomoWebSocket[]> {
    return Array.from(MihomoWebSocket.instances)
  }
}
