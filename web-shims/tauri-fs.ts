export const webSelectedFiles = new Map<string, File>()

let fileCounter = 1

export function registerWebFile(file: File): string {
  const key = `__web_file__:${fileCounter++}`
  webSelectedFiles.set(key, file)
  return key
}

export async function readTextFile(path: string): Promise<string> {
  const file = webSelectedFiles.get(path)
  if (!file) {
    throw new Error(`File not available in browser session: ${path}`)
  }
  return file.text()
}

export async function exists(_path: string): Promise<boolean> {
  return false
}
