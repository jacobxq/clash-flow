import { registerWebFile } from './tauri-fs'

export interface DialogFilter {
  name: string
  extensions: string[]
}

export interface OpenDialogOptions {
  multiple?: boolean
  directory?: boolean
  filters?: DialogFilter[]
  defaultPath?: string
  title?: string
}

export interface SaveDialogOptions {
  filters?: DialogFilter[]
  defaultPath?: string
  title?: string
}

function buildAccept(filters?: DialogFilter[]): string {
  if (!filters?.length) return ''
  const exts = filters.flatMap((filter) =>
    filter.extensions.map((ext) => (ext.startsWith('.') ? ext : `.${ext}`)),
  )
  return exts.join(',')
}

async function uploadBackupZip(file: File): Promise<string> {
  const response = await fetch(
    `/api/backup/upload?filename=${encodeURIComponent(file.name)}`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/octet-stream' },
      body: await file.arrayBuffer(),
    },
  )
  if (!response.ok) {
    const text = await response.text()
    throw new Error(text || `Backup upload failed: ${response.status}`)
  }
  const data = (await response.json()) as { path: string }
  return data.path
}

export async function open(
  options?: OpenDialogOptions,
): Promise<string | string[] | null> {
  if (typeof document === 'undefined' || options?.directory) {
    return null
  }

  const files = await new Promise<File[]>((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.multiple = Boolean(options?.multiple)
    const accept = buildAccept(options?.filters)
    if (accept) input.accept = accept
    input.style.display = 'none'

    let settled = false
    const finish = (selected: File[]) => {
      if (settled) return
      settled = true
      input.remove()
      resolve(selected)
    }

    input.addEventListener('change', () => {
      finish(Array.from(input.files ?? []))
    })
    input.addEventListener('cancel', () => finish([]))
    document.body.appendChild(input)
    input.click()
  })

  if (!files.length) return null

  const results: string[] = []
  for (const file of files) {
    if (file.name.toLowerCase().endsWith('.zip')) {
      results.push(await uploadBackupZip(file))
    } else {
      results.push(registerWebFile(file))
    }
  }

  return options?.multiple ? results : results[0]
}

export async function save(
  options?: SaveDialogOptions,
): Promise<string | null> {
  const filename = options?.defaultPath?.split(/[/\\]/).pop() || 'backup.zip'
  return `__web_download__:${filename}`
}
