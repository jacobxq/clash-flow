export class Channel<T = unknown> {
  onmessage: ((response: T) => void) | null

  constructor(onmessage?: (response: T) => void) {
    this.onmessage = onmessage ?? null
  }
}

export function convertFileSrc(filePath: string): string {
  if (!filePath) return ''
  if (
    filePath.startsWith('http://') ||
    filePath.startsWith('https://') ||
    filePath.startsWith('data:') ||
    filePath.startsWith('/api/')
  ) {
    return filePath
  }
  const normalized = filePath.replaceAll('\\', '/')
  const parts = normalized.split('/')
  const basename = parts[parts.length - 1]
  if (!basename) return ''
  return `/api/files/icons/${encodeURIComponent(basename)}`
}

const WEB_DOWNLOAD_PREFIX = '__web_download__:'

function triggerBrowserDownload(url: string, filename: string) {
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = filename
  anchor.rel = 'noopener'
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
}

export async function invoke<T = unknown>(
  cmd: string,
  args?: Record<string, unknown>,
): Promise<T> {
  if (
    cmd === 'export_local_backup' &&
    typeof args?.destination === 'string' &&
    args.destination.startsWith(WEB_DOWNLOAD_PREFIX) &&
    typeof args.filename === 'string'
  ) {
    const filename = args.filename
    triggerBrowserDownload(
      `/api/backup/download/${encodeURIComponent(filename)}`,
      filename,
    )
    return null as T
  }

  const bodyArgs: Record<string, unknown> = args ? { ...args } : {}
  let unlockChannel: Channel<unknown> | null = null

  if (cmd === 'check_media_unlock' && bodyArgs.onComplete instanceof Channel) {
    unlockChannel = bodyArgs.onComplete
    delete bodyArgs.onComplete
  }

  const response = await fetch(`/api/invoke/${encodeURIComponent(cmd)}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(bodyArgs),
  })

  if (!response.ok) {
    const text = await response.text()
    if (text) {
      try {
        throw JSON.parse(text)
      } catch (err) {
        if (err instanceof SyntaxError) {
          throw text
        }
        throw err
      }
    }
    throw `${response.status} ${response.statusText}`
  }

  if (response.status === 204) {
    return null as T
  }

  const raw = await response.text()
  const data = (raw ? JSON.parse(raw) : null) as T

  if (unlockChannel?.onmessage && Array.isArray(data)) {
    for (const item of data) {
      try {
        unlockChannel.onmessage(item)
      } catch (err) {
        console.error('[web-shim] check_media_unlock channel failed:', err)
      }
    }
  }

  return data
}
