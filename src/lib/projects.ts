/**
 * Lógica pura sobre la lista de proyectos: búsqueda, filtros, agrupación y
 * contadores. Vivía dentro de `App.tsx` y por tanto no se podía probar sin
 * montar la aplicación entera.
 */
import type { Project, ProjectKind, ProjectStatus } from '../types'

export type StatusFilter = ProjectStatus | 'pinned' | 'archived' | 'all'

export interface ProjectStats {
  total: number
  pinned: number
  running: number
  stopped: number
  error: number
  archived: number
}

export interface ProjectGroups {
  pinnedProjects: Project[]
  activeProjects: Project[]
  archivedProjects: Project[]
}

/** Cómo trata el panel a este proyecto. `service` para las filas de bases
 *  anteriores a que el campo existiera. */
export function projectKind(project: Project): ProjectKind {
  return project.kind ?? 'service'
}

export function normalizeSearchText(text: string): string {
  return text
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
}

/**
 * Busca en nombre, ruta, tipo, frameworks, etiquetas, puertos, comandos y gestores.
 * Soporta múltiples palabras (tokens) y es insensible a mayúsculas y acentos/tildes.
 */
export function searchProjects(projects: Project[], query: string): Project[] {
  const normalizedQuery = normalizeSearchText(query.trim())
  if (!normalizedQuery) return projects

  const tokens = normalizedQuery.split(/\s+/).filter(Boolean)
  if (tokens.length === 0) return projects

  return projects.filter(project => {
    const haystack = searchableText(project)
    return tokens.every(token => haystack.includes(token))
  })
}

/** El texto de cada proyecto se normaliza una vez, no en cada pulsación. */
const searchableCache = new WeakMap<Project, string>()
function searchableText(project: Project): string {
  const cached = searchableCache.get(project)
  if (cached !== undefined) return cached
  const text = normalizeSearchText(
      [
        project.name || '',
        project.path || '',
        project.canonicalPath || '',
        project.projectType || '',
        ...(project.frameworks || []),
        ...(project.tags || []),
        project.packageManager || '',
        project.devCommand || '',
        project.buildCommand || '',
        project.port ? String(project.port) : '',
        project.kind || '',
        project.status || '',
      ].join(' ')
  )
  searchableCache.set(project, text)
  return text
}

/** ¿Aparecen las letras de `token` en orden? «cej» encuentra «central-ejecucion». */
function isSubsequence(token: string, text: string): boolean {
  let at = 0
  for (const letter of text) if (letter === token[at]) at++
  return at === token.length
}

/** Qué tan buena es una coincidencia: menos es mejor, `null` es ninguna. */
function matchScore(project: Project, token: string): number | null {
  const name = normalizeSearchText(project.name)
  if (name.startsWith(token)) return 0
  const at = name.indexOf(token)
  if (at > 0) return /[^a-z0-9]/.test(name[at - 1]) ? 1 : 2
  if (searchableText(project).includes(token)) return 3
  return token.length > 1 && isSubsequence(token, name) ? 4 : null
}

/** Como `searchProjects`, pero ordenado por relevancia y tolerante a
 *  abreviaturas: es lo que se espera de la paleta de comandos. */
export function rankProjects(projects: Project[], query: string): Project[] {
  const tokens = normalizeSearchText(query.trim()).split(/\s+/).filter(Boolean)
  if (!tokens.length) return projects
  const scored: Array<{ project: Project; score: number }> = []
  for (const project of projects) {
    let score = 0
    for (const token of tokens) {
      const partial = matchScore(project, token)
      if (partial === null) {
        score = -1
        break
      }
      score += partial
    }
    if (score >= 0) scored.push({ project, score })
  }
  return scored.sort((a, b) => a.score - b.score).map(({ project }) => project)
}

/** Los archivados solo aparecen cuando se piden explícitamente. */
export function filterByStatus(projects: Project[], filter: StatusFilter): Project[] {
  if (filter === 'archived') return projects.filter(project => project.isArchived)
  const activos = projects.filter(project => !project.isArchived)
  if (filter === 'all') return activos
  if (filter === 'pinned') return activos.filter(project => project.isPinned)
  return activos.filter(project => project.status === filter)
}

/** Una sola pasada: fijados, activos y archivados son mutuamente excluyentes. */
export function groupProjects(projects: Project[]): ProjectGroups {
  const pinnedProjects: Project[] = []
  const activeProjects: Project[] = []
  const archivedProjects: Project[] = []
  for (const project of projects) {
    if (project.isArchived) archivedProjects.push(project)
    else if (project.isPinned) pinnedProjects.push(project)
    else activeProjects.push(project)
  }
  return { pinnedProjects, activeProjects, archivedProjects }
}

/**
 * Contadores para las tarjetas del panel. Se calculan sobre el resultado de la
 * búsqueda pero ANTES del filtro de estado: si no, al elegir «En ejecución» el
 * contador de «Todos» pasaba a mostrar solo los proyectos en ejecución.
 */
export function countProjects(projects: Project[]): ProjectStats {
  const stats: ProjectStats = { total: 0, pinned: 0, running: 0, stopped: 0, error: 0, archived: 0 }
  for (const project of projects) {
    if (project.isArchived) {
      stats.archived++
      continue
    }
    stats.total++
    if (project.isPinned) stats.pinned++
    if (project.status === 'running') stats.running++
    else if (project.status === 'stopped') stats.stopped++
    else if (project.status === 'error') stats.error++
  }
  return stats
}

export type SortKey = 'name' | 'status' | 'port' | 'disk'
export interface ProjectSort {
  key: SortKey
  dir: 'asc' | 'desc'
}

const STATUS_RANK: Record<ProjectStatus, number> = { running: 0, starting: 1, error: 2, stopped: 3 }

/**
 * Orden de la tabla del panel. Sin criterio se respeta el orden recibido. Los
 * proyectos sin puerto van siempre al final: «sin dato» no es ni el menor ni el
 * mayor, y al invertir el orden no debe saltar arriba.
 */
export function sortProjects(projects: Project[], sort: ProjectSort | null): Project[] {
  if (!sort) return projects
  const sign = sort.dir === 'asc' ? 1 : -1
  const byName = (a: Project, b: Project) => a.name.localeCompare(b.name, 'es', { sensitivity: 'base', numeric: true })
  return [...projects].sort((a, b) => {
    let diff = 0
    if (sort.key === 'name') diff = byName(a, b)
    else if (sort.key === 'status') diff = STATUS_RANK[a.status] - STATUS_RANK[b.status]
    else if (sort.key === 'disk') diff = a.diskSizeBytes - b.diskSizeBytes
    else {
      if (a.port == null || b.port == null) {
        if (a.port == null && b.port == null) return byName(a, b)
        return a.port == null ? 1 : -1
      }
      diff = a.port - b.port
    }
    return diff ? diff * sign : byName(a, b)
  })
}

/** Por qué no se puede detener ni reiniciar desde aquí. */
export const EXTERNAL_HINT = 'Lo arrancó otro programa: ciérralo donde lo iniciaste'
