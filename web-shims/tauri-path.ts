export async function join(...paths: string[]): Promise<string> {
  return paths.filter(Boolean).join('/').replace(/\/+/g, '/')
}
