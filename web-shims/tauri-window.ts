import type { UnlistenFn } from './tauri-event'

export type Theme = 'light' | 'dark'

const noop = async () => {}
const noopUnlisten = async (): Promise<UnlistenFn> => () => {}

const getMediaTheme = (): Theme => {
  if (
    typeof window === 'undefined' ||
    typeof window.matchMedia !== 'function'
  ) {
    return 'light'
  }
  return window.matchMedia('(prefers-color-scheme: dark)').matches
    ? 'dark'
    : 'light'
}

export class WebWindowAdapter {
  label = 'main'

  async isDecorated(): Promise<boolean> {
    return true
  }

  async isMaximized(): Promise<boolean> {
    return true
  }

  async isVisible(): Promise<boolean> {
    return typeof document === 'undefined'
      ? true
      : document.visibilityState === 'visible'
  }

  async isMinimized(): Promise<boolean> {
    return false
  }

  close = noop
  minimize = noop
  maximize = noop
  unmaximize = noop
  toggleMaximize = noop
  setDecorations = async (_decorated: boolean) => {}
  setMinimizable = async (_minimizable: boolean) => {}
  setTheme = async (_theme: Theme | null) => {}
  setBackgroundColor = async (_color: string) => {}
  startResizeDragging = async (_direction: string) => {}
  show = noop
  hide = noop
  setFocus = noop

  async theme(): Promise<Theme | null> {
    return getMediaTheme()
  }

  async onThemeChanged(
    handler: (event: { payload: Theme }) => void,
  ): Promise<UnlistenFn> {
    if (
      typeof window === 'undefined' ||
      typeof window.matchMedia !== 'function'
    ) {
      return () => {}
    }
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const listener = (ev: MediaQueryListEvent) => {
      handler({ payload: ev.matches ? 'dark' : 'light' })
    }
    mq.addEventListener('change', listener)
    return () => mq.removeEventListener('change', listener)
  }

  async onFocusChanged(
    handler: (event: { payload: boolean }) => void,
  ): Promise<UnlistenFn> {
    if (typeof window === 'undefined') return () => {}
    const onFocus = () => handler({ payload: true })
    const onBlur = () => handler({ payload: false })
    window.addEventListener('focus', onFocus)
    window.addEventListener('blur', onBlur)
    return () => {
      window.removeEventListener('focus', onFocus)
      window.removeEventListener('blur', onBlur)
    }
  }

  async onResized(
    handler: (event: { payload: { width: number; height: number } }) => void,
  ): Promise<UnlistenFn> {
    if (typeof window === 'undefined') return () => {}
    const onResize = () =>
      handler({
        payload: { width: window.innerWidth, height: window.innerHeight },
      })
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }

  onCloseRequested = noopUnlisten
  onDragDropEvent = noopUnlisten
}

const singleton = new WebWindowAdapter()

export function getCurrentWindow(): WebWindowAdapter {
  return singleton
}
