import { Archive, ArchiveRestore, ArrowDown, ArrowUp, ArrowUpRight, ChevronRight, ChevronsUpDown, CircleStop, Pin, Play, RefreshCw, Trash2 } from 'lucide-react'
import { useMemo, useState } from 'react'
import { api } from '../../api'
import { formatBytes, getStackClass } from '../../lib/format'
import { kindMeta } from '../../lib/kindMeta'
import { projectKind, sortProjects, type ProjectSort, type SortKey, type StatusFilter } from '../../lib/projects'
import { shortPath } from '../../lib/stack'
import { ProjectAvatar } from '../../components/ProjectAvatar'
import { statusLabels } from '../../lib/labels'
import type { Project } from '../../types'
import { GitHubLogo } from '../../components/GitHubLogo'
import { EmptyState, NoResultsState } from '../../components/Primitives'
import { StatusDot, StatusPill } from '../../components/Status'

const SORT_STORAGE_KEY = 'dcc.dashboard.sort'
const SORT_KEYS: SortKey[] = ['name', 'status', 'port', 'disk']

function readStoredSort(): ProjectSort | null {
  try {
    const parsed = JSON.parse(localStorage.getItem(SORT_STORAGE_KEY) ?? 'null') as ProjectSort | null
    return parsed && SORT_KEYS.includes(parsed.key) && (parsed.dir === 'asc' || parsed.dir === 'desc') ? parsed : null
  } catch {
    return null
  }
}

/** Cabecera de columna ordenable: primer clic, segundo invierte, tercero quita. */
function SortHeader({
  label,
  sortKey,
  sort,
  onSort,
}: {
  label: string
  sortKey: SortKey
  sort: ProjectSort | null
  onSort: (key: SortKey) => void
}) {
  const active = sort?.key === sortKey
  const Icon = !active ? ChevronsUpDown : sort.dir === 'asc' ? ArrowUp : ArrowDown
  return (
    <span role="columnheader" aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : 'none'}>
      <button
        type="button"
        className={`th-sort ${active ? 'active' : ''}`}
        onClick={() => onSort(sortKey)}
        title={`Ordenar por ${label.toLowerCase()}`}
      >
        {label} <Icon size={11} />
      </button>
    </span>
  )
}

export function Dashboard({
  projects: unsortedProjects,
  allProjectsCount = 0,
  query = '',
  onClearSearch,
  stats,
  onRefreshAll,
  statusFilter,
  setStatusFilter,
  isGitHubConnected,
  onSelect,
  onRegister,
  onQuickRun,
  onQuickStop,
  onDeleteProject,
  onTogglePin,
  onToggleArchive,
  busy,
}: {
  projects: Project[]
  allProjectsCount?: number
  query?: string
  onClearSearch?: () => void
  stats: { total: number; pinned: number; running: number; stopped: number; error: number; archived: number }
  onRefreshAll: () => void
  statusFilter: StatusFilter
  setStatusFilter: (value: StatusFilter) => void
  isGitHubConnected: (project: Project) => boolean
  onSelect: (id: string) => void
  onRegister: () => void
  onQuickRun: (project: Project, e: React.MouseEvent) => void
  onQuickStop: (project: Project, e: React.MouseEvent) => void
  onDeleteProject: (project: Project) => void
  onTogglePin: (project: Project, e?: React.MouseEvent) => void
  onToggleArchive: (project: Project, e?: React.MouseEvent) => void
  busy: string | null
}) {
  const [sort, setSort] = useState<ProjectSort | null>(readStoredSort)
  const projects = useMemo(() => sortProjects(unsortedProjects, sort), [unsortedProjects, sort])
  const running = useMemo(() => unsortedProjects.filter(p => p.status === 'running' && !p.isArchived), [unsortedProjects])
  const handleSort = (key: SortKey) => {
    // El disco interesa de mayor a menor; el resto, de menor a mayor.
    const first = key === 'disk' ? 'desc' : 'asc'
    const next: ProjectSort | null =
      sort?.key !== key ? { key, dir: first } : sort.dir === first ? { key, dir: first === 'asc' ? 'desc' : 'asc' } : null
    setSort(next)
    try {
      if (next) localStorage.setItem(SORT_STORAGE_KEY, JSON.stringify(next))
      else localStorage.removeItem(SORT_STORAGE_KEY)
    } catch {
      /* sin almacenamiento, el orden dura lo que la sesión */
    }
  }
  return (
    <>
      <div className="dashboard-title">
        <div>
          <h1>Panel local</h1>
        </div>
        <div style={{ display: 'flex', gap: 8 }}>
          <button
            className="secondary"
            onClick={onRefreshAll}
            disabled={!!busy}
            title="Reescanear todos los proyectos del registro"
          >
            <RefreshCw size={15} className={busy === 'refresh-all' ? 'spin' : ''} /> Reescanear
          </button>
        </div>
      </div>

      {/* Lo que está en marcha es la razón de abrir el panel: va arriba, con la
          dirección a un clic y el botón de parar al lado. Las cifras que había
          aquí ya están en los filtros de la tabla. */}
      {running.length > 0 ? (
        <section aria-label="En marcha ahora">
          <p className="live-heading">
            <StatusDot status="running" />
            {running.length === 1 ? '1 proyecto en marcha' : `${running.length} proyectos en marcha`}
          </p>
          <div className="live-deck">
            {running.map(project => {
              const url = project.localUrl ?? (project.port ? `http://localhost:${project.port}` : null)
              return (
                <article
                  className="live-tile"
                  key={project.id}
                  onClick={() => onSelect(project.id)}
                  title={`Abrir el detalle de ${project.name}`}
                >
                  <span className="live-name">{project.name}</span>
                  {url ? (
                    <button
                      type="button"
                      className="live-address"
                      title={`Abrir ${url} en el navegador`}
                      onClick={e => {
                        e.stopPropagation()
                        void api.openExternalUrl(url)
                      }}
                    >
                      {url.replace(/^https?:\/\//, '')} <ArrowUpRight size={12} />
                    </button>
                  ) : (
                    <span className="live-address plain">{project.devCommand ?? 'sin puerto'}</span>
                  )}
                  <button
                    type="button"
                    className="live-stop"
                    title={`Detener ${project.name}`}
                    aria-label={`Detener ${project.name}`}
                    disabled={busy === `stop:quick:${project.id}`}
                    onClick={e => onQuickStop(project, e)}
                  >
                    <CircleStop size={15} />
                  </button>
                </article>
              )
            })}
          </div>
        </section>
      ) : allProjectsCount > 0 && statusFilter === 'all' && !query ? (
        <p className="live-idle">
          Nada en marcha. Arranca un proyecto con el botón de su fila o desde la paleta (<kbd>⌘K</kbd>).
        </p>
      ) : null}

      <section className="dashboard-section">
        <div className="section-title">
          <div>
            <h2>Proyectos</h2>
            <p>
              {projects.length
                ? `${projects.length} proyecto(s) listados`
                : 'Sin proyectos que coincidan con los filtros'}
            </p>
          </div>
          <div className="filter-group">
            {(['all', 'pinned', 'running', 'stopped', 'archived', 'error'] as const).map(status => {
              const count =
                status === 'all'
                  ? stats.total
                  : status === 'pinned'
                  ? stats.pinned
                  : status === 'running'
                  ? stats.running
                  : status === 'stopped'
                  ? stats.stopped
                  : status === 'archived'
                  ? stats.archived
                  : stats.error
              return (
                <button
                  className={statusFilter === status ? 'active' : ''}
                  key={status}
                  onClick={() => setStatusFilter(status)}
                >
                  {status === 'all' ? `Todos (${count})` : `${statusLabels[status]} (${count})`}
                </button>
              )
            })}
          </div>
        </div>

        {projects.length ? (
          <div className="project-table" role="table">
            <div className="table-head" role="row">
              <SortHeader label="Proyecto" sortKey="name" sort={sort} onSort={handleSort} />
              <span role="columnheader">Stack</span>
              <SortHeader label="Estado" sortKey="status" sort={sort} onSort={handleSort} />
              <SortHeader label="Puerto" sortKey="port" sort={sort} onSort={handleSort} />
              <SortHeader label="Disco" sortKey="disk" sort={sort} onSort={handleSort} />
              <span />
            </div>
            {projects.map(project => {
              const isRunning = project.status === 'running'
              const onGithub = isGitHubConnected(project)
              return (
                <div
                  className={`table-row${isRunning ? ' running' : ''}`}
                  key={project.id}
                  role="row"
                  tabIndex={0}
                  aria-label={`Abrir ${project.name}`}
                  onClick={() => onSelect(project.id)}
                  onKeyDown={e => {
                    // Solo la propia fila: Enter sobre un botón interior es de ese botón.
                    if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
                      e.preventDefault()
                      onSelect(project.id)
                    }
                  }}
                  style={{ cursor: 'pointer', opacity: project.isArchived ? 0.75 : 1 }}
                >
                  <span className="project-cell">
                    <ProjectAvatar project={project} />
                    <span className="project-info">
                      <span style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap' }}>
                        <strong>{project.name}</strong>
                        {project.isPinned && (
                          <span className="pinned-badge" title="Proyecto fijado">
                            <Pin size={10} fill="currentColor" /> Fijado
                          </span>
                        )}
                        {project.isArchived && (
                          <span className="archived-badge" title="Proyecto archivado">
                            <Archive size={10} /> Archivado
                          </span>
                        )}
                        {/* «Local» es lo normal en un panel local: solo se marca la excepción. */}
                        {onGithub && (
                          <span className="github-tag-badge" title="Proyecto vinculado a GitHub">
                            <GitHubLogo size={11} color="var(--accent-cyan)" /> GitHub
                          </span>
                        )}
                      </span>
                      <small title={project.path}>{shortPath(project.path)}</small>
                    </span>
                  </span>

                  <span className="stack-list">
                    {project.frameworks.length ? (
                      project.frameworks.map(item => (
                        <em key={item} className={`stack-badge ${getStackClass(item)}`}>
                          {item}
                        </em>
                      ))
                    ) : (
                      <em className="stack-badge">{project.projectType}</em>
                    )}
                  </span>

                  <span style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                    {/* «Detenido» solo significa algo en lo que se puede
                        arrancar. Un script o un repo sin ejecutable no están
                        detenidos: es que no se ejecutan desde aquí. */}
                    {projectKind(project) === 'script' || projectKind(project) === 'inert' ? (
                      <span className="estado-no-ejecutable" title={kindMeta[projectKind(project)].hint}>
                        {kindMeta[projectKind(project)].label}
                      </span>
                    ) : (
                      <StatusPill status={project.status} />
                    )}
                    {isRunning ? (
                      <button
                        className="danger-outline quick-run"
                        title="Detener servidor"
                        disabled={busy === `stop:quick:${project.id}`}
                        onClick={e => onQuickStop(project, e)}
                      >
                        <CircleStop size={13} />
                      </button>
                    ) : project.devCommand && projectKind(project) === 'service' ? (
                      <button
                        className="secondary quick-run"
                        title="Iniciar servidor"
                        disabled={busy === `run:quick:${project.id}`}
                        onClick={e => onQuickRun(project, e)}
                      >
                        <Play size={13} fill="currentColor" />
                      </button>
                    ) : null}
                  </span>

                  <span className="cell-mono">
                    {project.port && isRunning ? (
                      // Con el servidor arriba, el puerto es un enlace: abrirlo
                      // era entrar al proyecto y buscar el botón.
                      <button
                        type="button"
                        className="port-link"
                        title={`Abrir ${project.localUrl ?? `http://localhost:${project.port}`} en el navegador`}
                        onClick={e => {
                          e.stopPropagation()
                          void api.openExternalUrl(project.localUrl ?? `http://localhost:${project.port}`)
                        }}
                      >
                        :{project.port} <ArrowUpRight size={11} />
                      </button>
                    ) : project.port ? (
                      `:${project.port}`
                    ) : (
                      <span className="cell-empty">—</span>
                    )}
                  </span>

                  <span className="cell-mono">{formatBytes(project.diskSizeBytes)}</span>

                  <span className="row-actions">
                    <button
                      className={`row-action amber ${project.isPinned ? 'on' : ''}`}
                      title={project.isPinned ? 'Desfijar proyecto' : 'Fijar proyecto al inicio'}
                      aria-label={`${project.isPinned ? 'Desfijar' : 'Fijar'} ${project.name}`}
                      onClick={e => onTogglePin(project, e)}
                    >
                      <Pin size={15} fill={project.isPinned ? 'currentColor' : 'none'} />
                    </button>
                    <button
                      className={`row-action indigo ${project.isArchived ? 'on' : ''}`}
                      title={project.isArchived ? 'Restaurar de archivados' : 'Archivar proyecto'}
                      aria-label={`${project.isArchived ? 'Restaurar' : 'Archivar'} ${project.name}`}
                      onClick={e => onToggleArchive(project, e)}
                    >
                      {project.isArchived ? <ArchiveRestore size={15} /> : <Archive size={15} />}
                    </button>
                    <button
                      className="row-action rose"
                      title="Eliminar o desregistrar proyecto"
                      aria-label={`Eliminar ${project.name}`}
                      onClick={e => {
                        e.stopPropagation()
                        onDeleteProject(project)
                      }}
                    >
                      <Trash2 size={15} />
                    </button>
                    <ChevronRight size={18} className="row-chevron" />
                  </span>
                </div>
              )
            })}
          </div>
        ) : allProjectsCount === 0 ? (
          <EmptyState onRegister={onRegister} />
        ) : (
          <NoResultsState
            query={query}
            statusFilter={statusFilter}
            onClear={() => {
              setStatusFilter('all')
              onClearSearch?.()
            }}
          />
        )}
      </section>
    </>
  )
}
