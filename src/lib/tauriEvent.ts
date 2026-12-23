import { listen } from '@tauri-apps/api/event'
import { useEffect, useRef } from 'react'
import { isTauri } from '../api'

/**
 * Escucha un evento del backend mientras el componente viva. El manejador puede
 * cambiar en cada render sin volver a suscribirse: durante el cambio —que cruza
 * el puente de IPC— se perdían eventos.
 */
export function useTauriEvent<T>(name: string, handler: (payload: T) => void): void {
  const latest = useRef(handler)
  latest.current = handler
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let disposed = false
    void listen<T>(name, ({ payload }) => latest.current(payload)).then(stop => {
      if (disposed) stop()
      else unlisten = stop
    })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [name])
}
