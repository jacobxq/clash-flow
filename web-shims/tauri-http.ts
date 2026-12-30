export interface ProxyFetchInit extends RequestInit {
  proxy?: unknown
  danger?: unknown
  connectTimeout?: number
  maxRedirections?: number
}

interface ProxyFetchResponse {
  status: number
  statusText: string
  headers: Array<[string, string]>
  body: string
}

export async function fetch(
  input: URL | Request | string,
  init?: ProxyFetchInit,
): Promise<Response> {
  const url =
    typeof input === 'string'
      ? input
      : input instanceof URL
        ? input.toString()
        : input.url
  const method =
    init?.method ?? (input instanceof Request ? input.method : 'GET')
  const headers: Record<string, string> = {}
  if (init?.headers) {
    new Headers(init.headers).forEach((value, key) => {
      headers[key] = value
    })
  }
  const body = typeof init?.body === 'string' ? init.body : undefined

  const response = await globalThis.fetch('/api/proxy-fetch', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ url, method, headers, body }),
    signal: init?.signal,
  })

  if (!response.ok) {
    const errText = await response.text()
    throw new Error(errText || `Proxy fetch failed: ${response.status}`)
  }

  const payload = (await response.json()) as ProxyFetchResponse
  const responseHeaders = new Headers()
  for (const [key, value] of payload.headers) {
    try {
      responseHeaders.append(key, value)
    } catch {
      // ignore forbidden headers
    }
  }

  return new Response(payload.body, {
    status: payload.status,
    statusText: payload.statusText,
    headers: responseHeaders,
  })
}
