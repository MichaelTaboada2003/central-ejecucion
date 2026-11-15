import { Archive, ArchiveRestore, ChevronRight, CircleStop, HardDrive, Layers, Pin, Play, Plus, RefreshCw, Terminal, Trash2 } from 'lucide-react'
import { formatBytes, getStackClass } from '../../lib/format'
import { kindMeta } from '../../lib/kindMeta'
import { projectKind, type StatusFilter } from '../../lib/projects'
import { statusLabels } from '../../lib/labels'
import type { Project } from '../../types'
import { GitHubLogo } from '../../components/GitHubLogo'
import { EmptyState, NoResultsState, StatCard } from '../../components/Primitives'
import { StatusPill } from '../../components/Status'

export function Dashboard({
  projects,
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
  return (
    <>
      <div className="dashboard-title">
        <div>
          <p className="eyebrow">CENTRO DE MANDO</p>
          <h1>Panel Local</h1>
          <p>Supervisa, ejecuta y optimiza tus entornos locales de desarrollo.</p>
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
          <button className="primary" onClick={onRegister}>
            <Plus size={16} /> Registrar proyecto
          </button>
        </div>
      </div>

      <section className="stat-grid">
        <StatCard
          label="En ejecución"
          value={stats.running}
          status="running"
          icon={<Play size={18} />}
          active={statusFilter === 'running'}
          onClick={() => setStatusFilter(statusFilter === 'running' ? 'all' : 'running')}
        />
        <StatCard
          label="Fijados"
          value={stats.pinned}
          status="neutral"
          icon={<Pin size={18} color="var(--accent-amber)" />}
          active={statusFilter === 'pinned'}
          onClick={() => setStatusFilter(statusFilter === 'pinned' ? 'all' : 'pinned')}
        />
        <StatCard
          label="Detenidos"
          value={stats.stopped}
          status="stopped"
          icon={<CircleStop size={18} />}
          active={statusFilter === 'stopped'}
          onClick={() => setStatusFilter(statusFilter === 'stopped' ? 'all' : 'stopped')}
        />
        <StatCard
          label="Archivados"
          value={stats.archived}
          status="neutral"
          icon={<Archive size={18} color="var(--accent-indigo)" />}
          active={statusFilter === 'archived'}
          onClick={() => setStatusFilter(statusFilter === 'archived' ? 'all' : 'archived')}
        />
        <StatCard
          label="Total activos"
          value={stats.total}
          status="neutral"
          icon={<Layers size={18} />}
          active={statusFilter === 'all'}
          onClick={() => setStatusFilter('all')}
        />
      </section>

      <section className="dashboard-section">
        <div className="section-title">
          <div>
            <h2>Proyectos en tu Mac</h2>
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
              <span>Proyecto</span>
              <span>Stack / Frameworks</span>
              <span>Estado</span>
              <span>Puerto</span>
              <span>Disco</span>
              <span />
            </div>
            {projects.map(project => {
              const isRunning = project.status === 'running'
              const onGithub = isGitHubConnected(project)
              return (
                <div
                  className="table-row"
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
                    <span className="mini-icon">
                      <Terminal size={17} />
                    </span>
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
                        {onGithub ? (
                          <span className="github-tag-badge" title="Proyecto vinculado a GitHub">
                            <GitHubLogo size={11} color="var(--accent-cyan)" /> GitHub
                          </span>
                        ) : (
                          <span className="local-tag-badge" title="Proyecto únicamente en disco local">
                            <HardDrive size={10} /> Local
                          </span>
                        )}
                      </span>
                      <small title={project.path}>{project.path}</small>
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

                  <span className="cell-mono">{project.port ? `:${project.port}` : '—'}</span>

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
