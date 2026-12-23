import {
  AlertTriangle,
  Archive,
  ArchiveRestore,
  Command,
  KeyRound,
  LayoutDashboard,
  Pin,
  Plus,
  Radar,
  Settings2,
} from 'lucide-react'
import { memo, useState } from 'react'
import { GitHubLogo } from '../../components/GitHubLogo'
import { StatusDot } from '../../components/Status'
import { formatDate } from '../../lib/format'
import type { ProjectGroups } from '../../lib/projects'
import type { Project } from '../../types'

/** El número de versión no cambia en cada compilación: la fecha dice cuál es. */
const BUILD_DAY = new Intl.DateTimeFormat('es-CO', { day: 'numeric', month: 'short' }).format(new Date(__BUILD_DATE__))

export type ViewMode = 'local' | 'github' | 'vault' | 'ports'

interface RowProps {
  project: Project
  selected: boolean
  onGithub: boolean
  onOpen: (projectId: string) => void
  onTogglePin: (project: Project) => void
  onToggleArchive: (project: Project) => void
}

/** Una fila de proyecto. Las tres secciones repetían este bloque entero con
 *  dos o tres atributos distintos; memoizada, el sondeo periódico solo repinta
 *  la fila cuyo proyecto cambió de verdad. */
const ProjectRow = memo(function ProjectRow({ project, selected, onGithub, onOpen, onTogglePin, onToggleArchive }: RowProps) {
  const archived = !!project.isArchived
  return (
    <div
      className={`project-nav-item ${archived ? 'archived ' : ''}${selected ? 'selected' : ''}`}
      title={`${project.name}${archived ? ' (Archivado)' : ''} · ${onGithub ? 'Sincronizado con GitHub' : 'Solo en almacenamiento local'}`}
    >
      <button type="button" className="project-nav-open" onClick={() => onOpen(project.id)}>
        <StatusDot status={project.status} />
        <span className="project-nav-name">{project.name}</span>
      </button>
      {archived ? (
        <button
          type="button"
          className="sidebar-pin-btn active archived"
          onClick={() => onToggleArchive(project)}
          title="Desarchivar proyecto"
          aria-label={`Desarchivar ${project.name}`}
        >
          <ArchiveRestore size={12} />
        </button>
      ) : (
        <button
          type="button"
          className={`sidebar-pin-btn ${project.isPinned ? 'active' : ''}`}
          onClick={() => onTogglePin(project)}
          title={project.isPinned ? 'Desfijar proyecto' : 'Fijar proyecto al inicio'}
          aria-label={`${project.isPinned ? 'Desfijar' : 'Fijar'} ${project.name}`}
        >
          <Pin size={12} fill={project.isPinned ? 'currentColor' : 'none'} />
        </button>
      )}
      {/* Que un proyecto sea «solo local» es lo normal: marcarlo en cada fila
          era ruido. Se señala la excepción (GitHub) y, si está en marcha, el
          puerto, que es el dato que se viene a buscar aquí. */}
      {project.status === 'running' && project.port ? (
        <span className="project-nav-port">:{project.port}</span>
      ) : onGithub ? (
        <GitHubLogo size={13} color="var(--accent-cyan)" className="github-indicator-icon" />
      ) : null}
      {project.status === 'error' && <AlertTriangle size={13} color="var(--accent-rose)" />}
    </div>
  )
})

interface SidebarProps {
  groups: ProjectGroups
  totalProjects: number
  selectedId: string | null
  viewMode: ViewMode
  githubRepoCount: number
  vaultTotal: number
  vaultOrphans: number
  runningCount: number
  isGitHubConnected: (project: Project) => boolean
  onNavigate: (view: ViewMode) => void
  onOpenProject: (projectId: string) => void
  onTogglePin: (project: Project) => void
  onToggleArchive: (project: Project) => void
  onRegister: () => void
  onSettings: () => void
}

export const Sidebar = memo(function Sidebar({
  groups: { pinnedProjects, activeProjects, archivedProjects },
  totalProjects,
  selectedId,
  viewMode,
  githubRepoCount,
  vaultTotal,
  vaultOrphans,
  runningCount,
  isGitHubConnected,
  onNavigate,
  onOpenProject,
  onTogglePin,
  onToggleArchive,
  onRegister,
  onSettings,
}: SidebarProps) {
  const [showArchived, setShowArchived] = useState(false)
  const navClass = (view: ViewMode) => (viewMode === view && !selectedId ? 'nav-item active' : 'nav-item')
  const rows = (list: Project[]) =>
    list.map(project => (
      <ProjectRow
        key={project.id}
        project={project}
        selected={selectedId === project.id}
        onGithub={isGitHubConnected(project)}
        onOpen={onOpenProject}
        onTogglePin={onTogglePin}
        onToggleArchive={onToggleArchive}
      />
    ))

  return (
    <aside className="sidebar">
      <div className="brand-row">
        <div className="brand-mark">
          <Command size={18} />
        </div>
        <div className="brand-text">
          <strong>Dev Command</strong>
          <span>Center</span>
        </div>
      </div>

      <button className="add-project" onClick={onRegister}>
        <Plus size={16} /> Registrar proyecto <kbd>⌘N</kbd>
      </button>

      <nav className="sidebar-nav">
        <button className={navClass('local')} onClick={() => onNavigate('local')}>
          <LayoutDashboard size={16} /> Panel local
          {totalProjects ? <span className="nav-count">{totalProjects}</span> : null}
        </button>
        <button className={navClass('github')} onClick={() => onNavigate('github')}>
          <GitHubLogo size={16} /> GitHub
          {githubRepoCount ? <span className="nav-count cyan">{githubRepoCount}</span> : null}
        </button>
        <button
          className={navClass('ports')}
          onClick={() => onNavigate('ports')}
          title="Todos los puertos en escucha de tu Mac y a qué proyecto pertenecen"
        >
          <Radar size={16} /> Radar de puertos
          {runningCount ? <span className="nav-count live">{runningCount}</span> : null}
        </button>
        {/* La bóveda aparece cuando hay algo guardado: un apartado
            permanentemente vacío es ruido en la barra lateral. La insignia
            cuenta solo las huérfanas, que son las que piden atención. */}
        {vaultTotal > 0 && (
          <button
            className={navClass('vault')}
            onClick={() => onNavigate('vault')}
            title="Todas las variables de entorno guardadas, por proyecto"
          >
            <KeyRound size={16} /> Bóveda de entorno
            {vaultOrphans > 0 && <span className="nav-count amber">{vaultOrphans}</span>}
          </button>
        )}
      </nav>

      <section className="project-nav">
        {pinnedProjects.length > 0 && (
          <div className="project-section">
            <div className="nav-heading">
              <span className="nav-heading-label amber">
                <Pin size={11} fill="currentColor" /> Fijados
              </span>
              <span className="nav-heading-count amber">{pinnedProjects.length}</span>
            </div>
            <div className="project-list">{rows(pinnedProjects)}</div>
          </div>
        )}

        <div className="project-section">
          <div className="nav-heading">
            <span>{pinnedProjects.length > 0 ? 'Otros proyectos' : 'Proyectos'}</span>
            {activeProjects.length > 0 && <span className="nav-heading-count">{activeProjects.length}</span>}
          </div>
          <div className="project-list">{rows(activeProjects)}</div>
        </div>

        {archivedProjects.length > 0 && (
          <div className="project-section archived-section">
            <button
              type="button"
              className="nav-heading nav-heading-toggle"
              onClick={() => setShowArchived(prev => !prev)}
              aria-expanded={showArchived}
              title="Mostrar/ocultar proyectos archivados"
            >
              <span className="nav-heading-label indigo">
                <Archive size={11} /> Archivados {showArchived ? '▾' : '▸'}
              </span>
              <span className="nav-heading-count indigo">{archivedProjects.length}</span>
            </button>
            {showArchived && <div className="project-list">{rows(archivedProjects)}</div>}
          </div>
        )}
      </section>

      <div className="sidebar-footer">
        <button className="nav-item" onClick={onSettings}>
          <Settings2 size={16} /> Ajustes
          <span className="nav-version" title={`Compilada el ${formatDate(__BUILD_DATE__)}`}>
            v{__APP_VERSION__} · {BUILD_DAY}
          </span>
        </button>
      </div>
    </aside>
  )
})
