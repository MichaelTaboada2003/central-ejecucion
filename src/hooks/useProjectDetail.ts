import { listen } from '@tauri-apps/api/event'
import { useCallback, useEffect, useRef, useState } from 'react'
import { api, isTauri, mockLogs } from '../api'
import { pushLogEntries, seedProjectLogs } from '../lib/logStore'
import type { CleanupPreview, DiskReport, LogEntry, ProjectDetail } from '../types'
import type { NoticeKind } from './useNotices'

export type Tab = 'summary' | 'git' | 'processes' | 'dependencies' | 'disk' | 'scripts' | 'environment'

interface Options {
  selectedId: string | null
  clearSelection: () => void
  loadProjects: (preserveSelection?: boolean) => Promise<void>
  notify: (text: string, kind?: NoticeKind) => void
}

/**
 * Detalle del proyecto abierto: escaneo, proceso, historial, logs y disco.
 * Se recarga al cambiar de proyecto y compara firmas para no repintar el árbol
 * cuando el sondeo devuelve exactamente lo mismo.
 */
export function useProjectDetail({ selectedId, clearSelection, loadProjects, notify }: Options) {
  const [detail, setDetail] = useState<ProjectDetail | null>(null)
  const [tab, setTab] = useState<Tab>('summary')
  const [disk, setDisk] = useState<DiskReport | null>(null)
  const [cleanup, setCleanup] = useState<CleanupPreview | null>(null)
  const signature = useRef('')
  const selectedIdRef = useRef<string | null>(null)
  selectedIdRef.current = selectedId

  const loadDetail = useCallback(
    async (id: string) => {
      try {
        const next = await api.getProjectDetail(id)
        const nextSignature = JSON.stringify(next)
        if (nextSignature !== signature.current) {
          signature.current = nextSignature
          setDetail(next)
        }
      } catch (error) {
        // La carpeta puede haber desaparecido: se cierra el detalle y se avisa
        // con el motivo, sin tratarlo como un fallo de la aplicación.
        signature.current = ''
        setDetail(null)
        clearSelection()
        await loadProjects(true)
        notify(error instanceof Error ? error.message : String(error), 'info')
      }
    },
    [clearSelection, loadProjects, notify]
  )

  useEffect(() => {
    signature.current = ''
    if (selectedId) {
      setTab('summary')
      setDisk(null)
      void loadDetail(selectedId)
    } else {
      setDetail(null)
      setDisk(null)
    }
  }, [selectedId, loadDetail])

  // Una única suscripción para toda la vida de la app. Los lotes van al almacén
  // de logs, que guarda un búfer por proyecto: la salida de un servidor ya no
  // se pierde por estar mirando otro proyecto cuando llega.
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let disposed = false
    void listen<LogEntry[] | LogEntry>('project://log', ({ payload }) => {
      pushLogEntries(Array.isArray(payload) ? payload : [payload])
    }).then(value => {
      if (disposed) value()
      else unlisten = value
    })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    if (isTauri) return
    if (selectedId && mockLogs[selectedId]) seedProjectLogs(selectedId, mockLogs[selectedId])
  }, [selectedId])

  return { detail, setDetail, tab, setTab, disk, setDisk, cleanup, setCleanup, loadDetail, selectedIdRef }
}
