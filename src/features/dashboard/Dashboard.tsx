import { Archive, ArchiveRestore, ArrowDown, ArrowUp, ArrowUpRight, ChevronRight, ChevronsUpDown, CircleStop, GitBranch, History, Pin, Play, RefreshCw, Trash2 } from 'lucide-react'
import { memo, useMemo, useState } from 'react'
import { Sparkline } from '../../components/MetricChart'
import { openUrl } from '../../lib/openUrl'
import { formatBytes, getStackClass } from '../../lib/format'
import { METRICS_HISTORY, useProjectMetrics } from '../../lib/metricsStore'
import { kindMeta } from '../../lib/kindMeta'
import { EXTERNAL_HINT, projectKind, sortProjects, type ProjectSort, type SortKey, type StatusFilter } from '../../lib/projects'
import { shortPath } from '../../lib/stack'
import { ProjectAvatar } from '../../components/ProjectAvatar'
import { statusLabels } from '../../lib/labels'
import type { GitOverview, Project } from '../../types'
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

/** Un proyecto en marcha, con su consumo al lado. */
function LiveTile({
  project,
  stopping,
  onSelect,
  onStop,
}: {
  project: Project
  stopping: boolean
  onSelect: (id: string) => void
  onStop: (project: Project, e?: React.MouseEvent) => void
}) {
  const metrics = useProjectMetrics(project.id)
  const url = project.localUrl ?? (project.port ? `http://localhost:${project.port}` : null)
  const cpu = metrics ? `${metrics.latest.cpu.toFixed(0)} %` : ''
  return (
    <article className="live-tile" onClick={() => onSelect(project.id)} title={`Abrir el detalle de ${project.name}`}>
      <span className="live-name">{project.name}</span>
      {url ? (
        <button
          type="button"
          className="live-address"
          title={`Abrir ${url} en el navegador`}
          onClick={e => {
            e.stopPropagation()
            void openUrl(url)
          }}
        >
          {url.replace(/^https?:\/\//, '')} <ArrowUpRight size={12} />
        </button>
      ) : (
        <span className="live-address plain" title="El proceso está vivo, pero no escucha en ningún puerto. Si no cambia, mira su salida.">
          sin puerto todavía
        </span>
      )}
      <button
        type="button"
        className="live-stop"
        title={project.external ? EXTERNAL_HINT : `Detener ${project.name}`}
        aria-label={`Detener ${project.name}`}
        disabled={stopping || project.external}
        onClick={e => onStop(project, e)}
      >
        <CircleStop size={15} />
      </button>
      {metrics && (
        <span className="live-usage">
          <Sparkline values={metrics.cpu} slots={METRICS_HISTORY} ceiling={25} label={`CPU de los últimos dos minutos, ahora ${cpu}`} />
          <span>
            <small>CPU</small> {cpu}
          </span>
          <span>
            <small>RAM</small> {formatBytes(metrics.latest.memoryBytes)}
          </span>
        </span>
      )}
    </article>
  )
}

function GitCell({ git }: { git?: GitOverview }) {
  if (!git) return <span className="cell-git"><span className="cell-empty">—</span></span>
  const detail = [
    git.branch ? `Rama ${git.branch}` : 'HEAD desacoplado',
    git.changes ? `${git.changes} sin confirmar` : 'sin cambios pendientes',
    git.ahead ? `${git.ahead} por subir` : '',
    git.behind ? `${git.behind} por bajar` : '',
    git.hasRemote ? '' : 'sin remoto',
  ]
  return (
    <span className="cell-git" title={detail.filter(Boolean).join(' · ')}>
      <span className="git-branch-name">
        <GitBranch size={12} /> <span>{git.branch ?? 'desacoplado'}</span>
      </span>
      {(git.changes > 0 || git.ahead > 0 || git.behind > 0) && (
        <span className="git-counts">
          {git.changes > 0 && <span className="pending">{git.changes} {git.changes === 1 ? 'cambio' : 'cambios'}</span>}
          {git.ahead > 0 && <span>↑{git.ahead}</span>}
          {git.behind > 0 && <span>↓{git.behind}</span>}
        </span>
      )}
    </span>
  )
}

interface ProjectRowProps {
  project: Project
  onGithub: boolean
  git?: GitOverview
  working: boolean
  onSelect: (id: string) => void
  onQuickRun: (project: Project, e?: React.MouseEvent) => void
  onQuickStop: (project: Project, e?: React.MouseEvent) => void
  onDeleteProject: (project: Project) => void
  onTogglePin: (project: Project, e?: React.MouseEvent) => void
  onToggleArchive: (project: Project, e?: React.MouseEvent) => void
}

/** Memoizada: un cambio de estado repinta su fila, no la tabla. */
const ProjectRow = memo(function ProjectRow({
  project,
  onGithub,
  git,
  working,
  onSelect,
  onQuickRun,
  onQuickStop,
  onDeleteProject,
  onTogglePin,
  onToggleArchive,
}: ProjectRowProps) {
  const isRunning = project.status === 'running'
  const startable = !!project.devCommand && projectKind(project) === 'service'
  return (
    <div
      className={`table-row${isRunning ? ' running' : ''}`}
      role="row"
      tabIndex={0}
      aria-label={`Abrir ${project.name}`}
      onClick={() => onSelect(project.id)}
      onKeyDown={e => {
        // Solo la propia fila: Enter sobre un botón interior es de ese botón.
        if (e.target !== e.currentTarget || e.metaKey || e.ctrlKey || e.altKey) return
        const sibling = e.key === 'ArrowDown' ? e.currentTarget.nextElementSibling : e.key === 'ArrowUp' ? e.currentTarget.previousElementSibling : null
        if (sibling instanceof HTMLElement && sibling.tabIndex === 0) sibling.focus()
        else if (e.key === 'Enter' || e.key === ' ') onSelect(project.id)
        else if (e.key.toLowerCase() === 'p') onTogglePin(project)
        else if (e.key.toLowerCase() === 's' && !working && isRunning && !project.external) onQuickStop(project)
        else if (e.key.toLowerCase() === 's' && !working && startable && !isRunning) onQuickRun(project)
        else return
        e.preventDefault()
      }}
      style={{ opacity: project.isArchived ? 0.75 : 1 }}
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

      <span className="stack-list cell-stack">
        {project.frameworks.length ? (
          <>
            {project.frameworks.slice(0, 2).map(item => (
              <em key={item} className={`stack-badge ${getStackClass(item)}`}>
                {item}
              </em>
            ))}
            {project.frameworks.length > 2 && (
              <em className="stack-more" title={project.frameworks.slice(2).join(', ')}>
                +{project.frameworks.length - 2}
              </em>
            )}
          </>
        ) : (
          <em className="stack-badge">{project.projectType}</em>
        )}
      </span>

      <GitCell git={git} />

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
            title={project.external ? EXTERNAL_HINT : 'Detener servidor'}
            disabled={working || project.external}
            onClick={e => onQuickStop(project, e)}
          >
            <CircleStop size={13} />
          </button>
        ) : startable ? (
          <button
            className="secondary quick-run"
            title="Iniciar servidor"
            disabled={working}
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
              void openUrl(project.localUrl ?? `http://localhost:${project.port}`)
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

      <span className="cell-mono cell-disk">{formatBytes(project.diskSizeBytes)}</span>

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
})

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
  gitOverview,
  resumable = [],
  onResume,
  onDismissResume,
  onStopAll,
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
  onQuickRun: (project: Project, e?: React.MouseEvent) => void
  onQuickStop: (project: Project, e?: React.MouseEvent) => void
  onDeleteProject: (project: Project) => void
  onTogglePin: (project: Project, e?: React.MouseEvent) => void
  onToggleArchive: (project: Project, e?: React.MouseEvent) => void
  busy: string | null
  gitOverview?: ReadonlyMap<string, GitOverview>
  /** Lo que estaba en marcha al cerrar la app y ahora está parado. */
  resumable?: Project[]
  onResume?: () => void
  onDismissResume?: () => void
  onStopAll?: () => void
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

      {resumable.length > 0 && (
        <section className="resume-session" aria-label="Retomar la sesión anterior">
          <History size={16} />
          <p>
            <strong>La última vez tenías {resumable.length === 1 ? 'un servidor' : `${resumable.length} servidores`} en marcha</strong>
            <span>{resumable.map(project => project.name).join(', ')}</span>
          </p>
          <button className="secondary" onClick={onDismissResume}>
            Descartar
          </button>
          <button className="primary" onClick={onResume} disabled={!!busy}>
            <Play size={13} fill="currentColor" /> {busy === 'resume' ? 'Retomando…' : 'Retomar'}
          </button>
        </section>
      )}

      {/* Lo que está en marcha es la razón de abrir el panel: va arriba, con la
          dirección a un clic y el botón de parar al lado. Las cifras que había
          aquí ya están en los filtros de la tabla. */}
      {running.length > 0 ? (
        <section aria-label="En marcha ahora">
          <div className="live-heading">
            <StatusDot status="running" />
            {running.length === 1 ? '1 proyecto en marcha' : `${running.length} proyectos en marcha`}
            {running.length > 1 && onStopAll && (
              <button type="button" className="link-button" onClick={onStopAll} disabled={!!busy}>
                {busy === 'stop-all' ? 'Deteniendo…' : 'Detener todo'}
              </button>
            )}
          </div>
          <div className="live-deck">
            {running.map(project => (
              <LiveTile key={project.id} project={project} stopping={busy === `stop:quick:${project.id}`} onSelect={onSelect} onStop={onQuickStop} />
            ))}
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
              <span role="columnheader" className="cell-stack">Stack</span>
              <span role="columnheader">Git</span>
              <SortHeader label="Estado" sortKey="status" sort={sort} onSort={handleSort} />
              <SortHeader label="Puerto" sortKey="port" sort={sort} onSort={handleSort} />
              <SortHeader label="Disco" sortKey="disk" sort={sort} onSort={handleSort} />
              <span />
            </div>
            {projects.map(project => (
              <ProjectRow
                key={project.id}
                project={project}
                onGithub={isGitHubConnected(project)}
                git={gitOverview?.get(project.id)}
                working={busy === `stop:quick:${project.id}` || busy === `run:quick:${project.id}`}
                onSelect={onSelect}
                onQuickRun={onQuickRun}
                onQuickStop={onQuickStop}
                onDeleteProject={onDeleteProject}
                onTogglePin={onTogglePin}
                onToggleArchive={onToggleArchive}
              />
            ))}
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
