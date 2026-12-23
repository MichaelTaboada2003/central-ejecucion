import { useCallback, useEffect, useRef, useState } from 'react'

export type NoticeKind = 'success' | 'error' | 'info'
export interface NoticeAction {
  label: string
  run: () => void
}
export interface Notice {
  id: number
  kind: NoticeKind
  text: string
  action?: NoticeAction
}

/** Avisos a la vez en pantalla. Al llegar otro se va el más antiguo. */
const VISIBLE_LIMIT = 3
/** Hay que poder leer un error, y pulsar el botón de un aviso que lo trae. */
const lifetime = (notice: Notice) => (notice.action ? 12_000 : notice.kind === 'error' ? 9_000 : 5_000)

/** Un error atrapado en cualquier parte llega al aviso global sin tener que
 *  pasar el `notify` por media docena de props. */
export function reportError(error: unknown): void {
  const text = error instanceof Error ? error.message : String(error)
  window.dispatchEvent(new CustomEvent('dev-command-error', { detail: text }))
  console.error(error)
}

/**
 * Avisos de la interfaz. Había sitio para uno solo: el «Detenido» de un proyecto
 * borraba el error del anterior antes de que diera tiempo a leerlo.
 */
export function useNotices() {
  const [notices, setNotices] = useState<Notice[]>([])
  const nextId = useRef(0)
  const timers = useRef(new Map<number, number>())

  const dismiss = useCallback((id: number) => {
    window.clearTimeout(timers.current.get(id))
    timers.current.delete(id)
    setNotices(current => current.filter(notice => notice.id !== id))
  }, [])

  const notify = useCallback(
    (text: string, kind: NoticeKind = 'success', action?: NoticeAction) => {
      const notice: Notice = { id: nextId.current++, kind, text, action }
      // Un aviso repetido se renueva en vez de apilarse.
      setNotices(current => [...current.filter(other => other.text !== text), notice].slice(-VISIBLE_LIMIT))
      timers.current.set(notice.id, window.setTimeout(() => dismiss(notice.id), lifetime(notice)))
    },
    [dismiss]
  )

  useEffect(() => {
    const handler = (event: Event) => notify((event as CustomEvent<string>).detail, 'error')
    window.addEventListener('dev-command-error', handler)
    return () => window.removeEventListener('dev-command-error', handler)
  }, [notify])

  return { notices, notify, dismiss }
}
