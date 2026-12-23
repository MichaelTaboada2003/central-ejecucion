import { useEffect } from 'react'
import { isTauri } from '../api'
import { pushMetrics } from '../lib/metricsStore'
import { useTauriEvent } from '../lib/tauriEvent'
import type { CrashReport, Project, ProjectMetrics } from '../types'

/** Red de seguridad. El backend avisa de cada cambio de estado, así que esto
 *  solo recoge lo que se edite por fuera (el servidor MCP, por ejemplo). */
export const POLL_INTERVAL_MS = 30_000

interface Options {
  projects: Project[]
  loadProjects: (preserveSelection?: boolean) => Promise<void>
  loadDetail: (id: string) => Promise<void>
  selectedIdRef: React.MutableRefObject<string | null>
  onCrash: (report: CrashReport) => void
}

/**
 * Mantiene la interfaz al día a partir de los eventos del backend. Al recuperar
 * el foco se sincroniza de inmediato, por si algo cambió con la ventana oculta.
 */
export function useProjectSync({ projects, loadProjects, loadDetail, selectedIdRef, onCrash }: Options) {
  useTauriEvent('project://status', () => {
    void loadProjects()
    const current = selectedIdRef.current
    if (current) void loadDetail(current)
  })
  useTauriEvent<ProjectMetrics[]>('project://metrics', pushMetrics)
  useTauriEvent<CrashReport>('project://crashed', onCrash)

  useEffect(() => {
    const interval = setInterval(() => {
      if (!document.hidden) void loadProjects(true)
    }, POLL_INTERVAL_MS)
    const onFocus = () => {
      void loadProjects(true)
      const current = selectedIdRef.current
      if (current) void loadDetail(current)
    }
    window.addEventListener('focus', onFocus)
    return () => {
      clearInterval(interval)
      window.removeEventListener('focus', onFocus)
    }
  }, [loadProjects, loadDetail, selectedIdRef])

  // Modo navegador: consumo simulado para poder ver las gráficas.
  useEffect(() => {
    if (isTauri) return
    const tick = () =>
      pushMetrics(
        projects
          .filter(project => project.status === 'running')
          .map((project, index) => ({
            projectId: project.id,
            cpu: 8 + index * 12 + Math.sin(Date.now() / 6000 + index) * 6 + Math.random() * 5,
            memoryBytes: (180 + index * 140 + Math.sin(Date.now() / 15000) * 20) * 1024 * 1024,
            processes: 3 + index,
            startedAt: 1,
          }))
      )
    tick()
    const interval = setInterval(tick, 2000)
    return () => clearInterval(interval)
  }, [projects])
}
