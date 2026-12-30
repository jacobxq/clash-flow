export interface CheckOptions {
  timeout?: number
  proxy?: string
  headers?: Record<string, string>
}

export interface Update {
  version: string
  currentVersion: string
  date?: string
  body?: string
  downloadAndInstall: () => Promise<void>
  close: () => Promise<void>
}

export async function check(_options?: CheckOptions): Promise<Update | null> {
  return null
}
