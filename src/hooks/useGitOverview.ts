import { useCallback, useEffect, useRef, useState } from 'react'
import { api } from '../api'
import type { GitOverview } from '../types'

const REFRESH_MS = 45_000

/** Rama y cambios pendientes de cada proyecto, para la tabla del panel. Solo se
 *  consulta mientras el panel está a la vista. */
export function useGitOverview(active: boolean, projectCount: number) {
  const [overview, setOverview] = useState<ReadonlyMap<string, GitOverview>>(new Map())
  const signature = useRef('')
  const inFlight = useRef(false)

  const load = useCallback(async () => {
    if (inFlight.current) return
    inFlight.current = true
    try {
      const rows = await api.getGitOverview()
      const next = JSON.stringify([...rows].sort((a, b) => a.projectId.localeCompare(b.projectId)))
      if (next !== signature.current) {
        signature.current = next
        setOverview(new Map(rows.map(row => [row.projectId, row])))
      }
    } catch (error) {
      // Es información de apoyo: sin ella la columna queda vacía.
      console.warn('No se pudo leer el estado de git:', error)
    } finally {
      inFlight.current = false
    }
  }, [])

  useEffect(() => {
    if (!active || !projectCount) return
    void load()
    const refresh = () => {
      if (!document.hidden) void load()
    }
    const interval = setInterval(refresh, REFRESH_MS)
    window.addEventListener('focus', refresh)
    return () => {
      clearInterval(interval)
      window.removeEventListener('focus', refresh)
    }
  }, [active, projectCount, load])

  return overview
}
