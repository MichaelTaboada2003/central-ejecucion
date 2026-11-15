/**
 * Almacén de logs por proyecto, fuera del árbol de React.
 *
 * Los logs vivían en un `useState` de `App`: cada lote del backend (hasta ocho
 * por segundo con un servidor hablador) volvía a renderizar la aplicación
 * entera —barra lateral, cabecera y pestañas incluidas— aunque solo la consola
 * los mostrase. Además el búfer era único y se vaciaba al cambiar de proyecto,
 * así que la salida de un servidor en marcha se perdía con solo mirar otro.
 *
 * Aquí cada proyecto conserva su propio búfer circular y solo se enteran los
 * componentes suscritos a ese proyecto concreto.
 */
import { useSyncExternalStore } from 'react'
import type { LogEntry } from '../types'
import { appendTerminalEntries, toTerminalEntries, type TerminalEntry } from './logs'

const EMPTY: TerminalEntry[] = []
const buffers = new Map<string, TerminalEntry[]>()
const listeners = new Map<string, Set<() => void>>()

function emit(projectId: string): void {
  listeners.get(projectId)?.forEach(listener => listener())
}

/** Reparte un lote —puede mezclar proyectos— entre los búferes que toque. */
export function pushLogEntries(entries: LogEntry[]): void {
  const grouped = new Map<string, LogEntry[]>()
  for (const entry of entries) {
    const group = grouped.get(entry.projectId)
    if (group) group.push(entry)
    else grouped.set(entry.projectId, [entry])
  }
  for (const [projectId, group] of grouped) {
    buffers.set(projectId, appendTerminalEntries(buffers.get(projectId) ?? EMPTY, toTerminalEntries(group)))
    emit(projectId)
  }
}

export function getProjectLogs(projectId: string): TerminalEntry[] {
  return buffers.get(projectId) ?? EMPTY
}

export function clearProjectLogs(projectId: string): void {
  if (!buffers.has(projectId)) return
  buffers.delete(projectId)
  emit(projectId)
}

/** Siembra un búfer solo si está vacío (datos de demostración sin Tauri). */
export function seedProjectLogs(projectId: string, entries: LogEntry[]): void {
  if (buffers.has(projectId) || !entries.length) return
  pushLogEntries(entries)
}

function subscribe(projectId: string, listener: () => void): () => void {
  let set = listeners.get(projectId)
  if (!set) {
    set = new Set()
    listeners.set(projectId, set)
  }
  set.add(listener)
  return () => {
    set.delete(listener)
    if (!set.size) listeners.delete(projectId)
  }
}

/** Logs del proyecto indicado; el componente solo se repinta con los suyos. */
export function useProjectLogs(projectId: string): TerminalEntry[] {
  return useSyncExternalStore(
    listener => subscribe(projectId, listener),
    () => getProjectLogs(projectId)
  )
}

/** Solo para pruebas. */
export function resetLogStore(): void {
  buffers.clear()
  listeners.clear()
}
