/**
 * CPU y memoria de lo que está en marcha, fuera del árbol de React: llegan cada
 * dos segundos y solo deben repintar la cifra que cambia, no la aplicación.
 */
import { useSyncExternalStore } from 'react'
import type { ProjectMetrics } from '../types'

/** Dos minutos de historia a una muestra cada dos segundos. */
export const METRICS_HISTORY = 60

export interface MetricsSeries {
  latest: ProjectMetrics
  cpu: number[]
  memory: number[]
}

const series = new Map<string, MetricsSeries>()
const listeners = new Set<() => void>()

const push = (values: number[], value: number) => [...values.slice(-(METRICS_HISTORY - 1)), value]

/** Aplica una muestra completa: lo que no viene en ella dejó de ejecutarse. */
export function pushMetrics(sample: ProjectMetrics[]): void {
  const present = new Set(sample.map(metrics => metrics.projectId))
  for (const projectId of [...series.keys()]) if (!present.has(projectId)) series.delete(projectId)
  for (const metrics of sample) {
    const previous = series.get(metrics.projectId)
    // Otro arranque es otra historia: no se mezcla con la del proceso anterior.
    const same = previous && previous.latest.startedAt === metrics.startedAt
    series.set(metrics.projectId, {
      latest: metrics,
      cpu: push(same ? previous.cpu : [], metrics.cpu),
      memory: push(same ? previous.memory : [], metrics.memoryBytes),
    })
  }
  listeners.forEach(listener => listener())
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export const getMetrics = (projectId: string): MetricsSeries | undefined => series.get(projectId)

export function useProjectMetrics(projectId: string): MetricsSeries | undefined {
  return useSyncExternalStore(subscribe, () => series.get(projectId))
}

/** Solo para pruebas. */
export function resetMetrics(): void {
  series.clear()
  listeners.clear()
}
