import { getCurrentWindow, WebWindowAdapter } from './tauri-window'

export type WebviewWindow = WebWindowAdapter

export function getCurrentWebviewWindow(): WebviewWindow {
  return getCurrentWindow()
}
