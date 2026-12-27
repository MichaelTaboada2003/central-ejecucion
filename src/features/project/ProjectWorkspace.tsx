import { AlertTriangle, AppWindow, Archive, ArchiveRestore, ArrowLeft, ArrowUpRight, Bot, ChevronRight, CircleStop, Copy, FileCode2, FolderOpen, GitFork, HardDrive, KeyRound, LayoutDashboard, LoaderCircle, PackageOpen, Pin, Play, RefreshCw, RotateCcw, Sparkles, SquareTerminal, Terminal, Trash2 } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { api } from '../../api'
import { formatDate, formatRelative } from '../../lib/format'
import { copyText } from '../../lib/clipboard'
import { shortPath } from '../../lib/stack'
import { ProjectAvatar } from '../../components/ProjectAvatar'
import { kindMeta } from '../../lib/kindMeta'
import { projectKind } from '../../lib/projects'
import type { Tab } from '../../hooks/useProjectDetail'
import { clearProjectLogs, useProjectLogs } from '../../lib/logStore'
import type { DiskReport, GitHubRepo, Project, ProjectDetail } from '../../types'
import { GitHubLogo } from '../../components/GitHubLogo'
import { InstallStrip } from '../../components/InstallProgress'
import { StatusPill } from '../../components/Status'
import { useEnvVars } from '../../hooks/useEnvVars'
import { useInstallActivity } from '../../hooks/useInstallActivity'
import { formatDurationText } from '../../lib/format'
import { DependenciesTab } from './tabs/DependenciesTab'
import { EnvironmentTab } from './tabs/EnvironmentTab'
import { DiskTab } from './tabs/DiskTab'
import { GitTab } from './tabs/GitTab'
import { ProcessesTab } from './tabs/ProcessesTab'
import { ScriptsTab } from './tabs/ScriptsTab'
import { SummaryTab } from './tabs/SummaryTab'

/** Pestañas del detalle, en el orden en que se muestran. */
/** Pestañas que solo tienen sentido en algo que se ejecuta desde el panel. */
const TABS_DE_EJECUCION: Tab[] = ['processes', 'scripts']

const tabs: Array<{ id: Tab; label: string; icon: typeof LayoutDashboard }> = [
  { id: 'summary', label: 'Resumen', icon: LayoutDashboard },
  { id: 'git', label: 'Git & GitHub', icon: GitFork },
  { id: 'processes', label: 'Procesos y logs', icon: Terminal },
  { id: 'dependencies', label: 'Dependencias', icon: PackageOpen },
  { id: 'disk', label: 'Disco y limpieza', icon: HardDrive },
  { id: 'scripts', label: 'Scripts', icon: FileCode2 },
  { id: 'environment', label: 'Entorno', icon: KeyRound },
]

export function ProjectWorkspace({
  detail,
  gitHubRepo,
  tab,
  setTab,
  disk,
  busy,
  onBack,
  onRun,
  onStop,
  onRestart,
  onRefresh,
  onDisk,
  onPreviewCleanup,
  onLaunchTool,
  onOpenUrl,
  onNotify,
  onDeleteProject,
  onTogglePin,
  onToggleArchive,
}: {
  detail: ProjectDetail
  gitHubRepo?: GitHubRepo
  tab: Tab
  setTab: (tab: Tab) => void
  disk: DiskReport | null
  busy: string | null
  onBack: () => void
  onRun: (
    action: 'dev' | 'build' | 'test' | 'lint' | 'format' | 'typecheck' | 'install' | 'script' | 'notebook',
    script?: string
  ) => Promise<void> | undefined
  onStop: () => void
  onRestart: () => void
  onRefresh: () => void
  onDisk: () => void
  onPreviewCleanup: () => void
  onLaunchTool: (tool: string) => void
  onOpenUrl: () => void
  onNotify: (text: string, kind: 'success' | 'error' | 'info') => void
  onDeleteProject: (project: Project) => void
  onTogglePin: (project: Project) => void
  onToggleArchive: (project: Project) => void
}) {
  const { project, scan, process, recentCommands } = detail
  const logs = useProjectLogs(project.id)
  // La bóveda se carga con el proyecto abierto, no al pisar la pestaña: la
  // insignia de «claves sin proteger» tiene que poder avisar antes de que nadie
  // entre a mirar.
  const env = useEnvVars({ projectId: project.id, notify: onNotify })
  const [gitReloadToken, setGitReloadToken] = useState(0)

  /**
   * «Actualizar» reescanea el proyecto y recarga, además, el estado de la
   * pestaña que se está viendo.
   *
   * El reescaneo siempre ocurrió, pero cada pestaña guarda su propio estado
   * —bóveda, git, disco— fuera de `loadDetail`, así que desde Entorno o Git el
   * botón no cambiaba nada en pantalla y parecía muerto. Se refresca solo lo
   * visible: traer también git y disco estando en Resumen dispararía llamadas
   * de red y un recorrido del árbol que nadie ha pedido.
   */
  const handleRefresh = () => {
    onRefresh()
    if (tab === 'environment') void env.reload()
    else if (tab === 'git') setGitReloadToken(token => token + 1)
    else if (tab === 'disk') onDisk()
  }
  // La instalación es un proceso largo lanzado a espaldas de la interfaz: el
  // panel la sigue a partir del historial y de la salida del gestor, y avisa
  // cuando termina en vez de dejar que la pantalla cambie sola.
  const install = useInstallActivity({
    detail,
    logs,
    onFinish: outcome => {
      if (outcome.cancelled) {
        onNotify('Instalación cancelada: el entorno quedó a medias.', 'info')
      } else if (outcome.ok) {
        const cuantos = outcome.packages ? `${outcome.packages} paquetes · ` : ''
        const cuanto = outcome.durationMs !== null ? formatDurationText(outcome.durationMs) : ''
        onNotify(`Dependencias instaladas. ${cuantos}${cuanto}`.trim(), 'success')
      } else {
        onNotify(outcome.message || 'La instalación falló. Revisa la salida del gestor.', 'error')
      }
    },
  })
  const isRunning = project.status === 'running'
  const isMissingDeps = !scan.installedDependencies && scan.declaredDependencies > 0
  const kind = projectKind(project)
  // Un script se lanza como la tarea que es, con su propio nombre; sólo un
  // servicio tiene un `dev` que arrancar.
  const primaryAction = useMemo<{ action: 'dev' | 'script' | 'notebook'; script?: string; label: string; title: string } | null>(() => {
    // Un script se gestiona, no se arranca: el panel es para controlar
    // aplicaciones. Ejecutarlo es cosa de la terminal, y el comando se muestra
    // en el Resumen para copiarlo.
    if (kind === 'inert' || kind === 'script') return null
    if (kind === 'notebook') {
      const hasNotebook = scan.scripts.some(script => script.name === 'notebook')
      return hasNotebook
        ? { action: 'notebook', label: 'Abrir Jupyter Lab', title: 'jupyter lab' }
        : null
    }
    return scan.devCommand ? { action: 'dev', label: 'Iniciar', title: scan.devCommand } : null
  }, [kind, scan.scripts, scan.devCommand])
  const servesOverHttp = kind === 'service' || kind === 'notebook'
  // «Procesos y logs» y «Scripts» solo tienen contenido si algo se ejecuta desde
  // el panel; en un proyecto que no se ejecuta son dos pestañas vacías.
  const tabsVisibles = useMemo(
    () => (kind === 'script' || kind === 'inert' ? tabs.filter(t => !TABS_DE_EJECUCION.includes(t.id)) : tabs),
    [kind]
  )

  // Si la pestaña abierta deja de existir al cambiar de naturaleza, se vuelve al
  // resumen en vez de dejar el contenido en blanco.
  useEffect(() => {
    if (!tabsVisibles.some(t => t.id === tab)) setTab('summary')
  }, [tabsVisibles, tab, setTab])
  const KindIcon = kindMeta[kind].icon
  const toolButtons = [
    ['finder', 'Finder', FolderOpen],
    ['terminal', 'Terminal', SquareTerminal],
    ['antigravity', 'Antigravity IDE', AppWindow],
    ['codex', 'Codex', Bot],
    ['claude', 'Claude', Sparkles],
  ] as const

  return (
    <>
      <div className="project-header">
        <div className="breadcrumb">
          <button className="breadcrumb-back" onClick={onBack}>
            <ArrowLeft size={14} /> Panel local
          </button>
          <ChevronRight size={14} />
          <strong>{project.name}</strong>
        </div>
        <div className="header-actions">
          <button
            className="secondary"
            onClick={handleRefresh}
            disabled={!!busy}
            title="Reescanear el proyecto y recargar esta pestaña"
          >
            <RefreshCw size={15} className={busy === 'refresh' ? 'spin' : ''} /> Actualizar
          </button>
          {project.localUrl && servesOverHttp && (
            <button
              className="secondary"
              onClick={onOpenUrl}
              disabled={!isRunning || !!busy}
              title={isRunning ? `Abrir ${project.localUrl}` : 'El proyecto debe estar en ejecución para abrir la URL'}
              aria-label={`Abrir ${project.localUrl}`}
            >
              <ArrowUpRight size={15} /> Abrir {project.localUrl.replace(/^https?:\/\//, '')}
            </button>
          )}
          <button
            className="secondary destructive"
            onClick={() => onDeleteProject(project)}
            disabled={!!busy}
            title="Eliminar o desregistrar proyecto"
          >
            <Trash2 size={15} /> Borrar
          </button>
        </div>
      </div>

      <div className="project-title">
        <div>
          <ProjectAvatar project={project} size="lg" />
          <div className="project-title-text">
            <div className="project-title-line">
              <h1>{project.name}</h1>
              <button
                type="button"
                className={`pin-btn ${project.isPinned ? 'pinned' : ''}`}
                onClick={() => onTogglePin(project)}
                title={project.isPinned ? 'Desfijar proyecto' : 'Fijar proyecto al inicio'}
              >
                <Pin size={13} fill={project.isPinned ? 'currentColor' : 'none'} />
                <span>{project.isPinned ? 'Fijado' : 'Fijar'}</span>
              </button>
              <button
                type="button"
                className={`archive-btn ${project.isArchived ? 'archived' : ''}`}
                // Archivar ya desfija en el backend y en el parche optimista:
                // lanzar además el «desfijar» disparaba dos peticiones en
                // carrera y dos avisos seguidos.
                onClick={() => onToggleArchive(project)}
                title={project.isArchived ? 'Restaurar proyecto de archivados' : 'Archivar proyecto'}
              >
                {project.isArchived ? <ArchiveRestore size={13} /> : <Archive size={13} />}
                <span>{project.isArchived ? 'Archivado' : 'Archivar'}</span>
              </button>
            </div>
            <p className="project-meta">
              <span>{project.projectType}</span>
              <span className={`kind-badge ${kind}`} title={kindMeta[kind].hint}>
                <KindIcon size={11} />
                {kindMeta[kind].label}
              </span>
              {gitHubRepo ? (
                // Dentro del webview de Tauri un enlace con `target="_blank"` no
                // llega al navegador del sistema: hay que delegar en el backend.
                <button
                  type="button"
                  className="github-link-pill"
                  title="Abrir repositorio en GitHub"
                  onClick={() => gitHubRepo.htmlUrl && void api.openExternalUrl(gitHubRepo.htmlUrl)}
                >
                  <GitHubLogo size={13} color="var(--accent-cyan)" />
                  <span>GitHub: {gitHubRepo.fullName || project.name}</span>
                  <ArrowUpRight size={12} />
                </button>
              ) : project.tags.includes('github') ? (
                <span className="github-link-pill" title="Proyecto vinculado a GitHub">
                  <GitHubLogo size={13} color="var(--accent-cyan)" />
                  <span>GitHub</span>
                </span>
              ) : (
                <span className="local-only-pill" title="Proyecto almacenado únicamente en este equipo local">
                  <HardDrive size={13} color="var(--text-tertiary)" />
                  <span>Solo Local</span>
                </span>
              )}
              {/* La ruta es lo que más se copia de esta cabecera: que sea un
                  botón, no un texto que hay que seleccionar con el ratón. */}
              <button
                type="button"
                className="path-chip"
                title={`${project.path} · clic para copiar`}
                onClick={() => {
                  void copyText(project.path)
                  onNotify('Ruta copiada al portapapeles', 'success')
                }}
              >
                <span>{shortPath(project.path)}</span>
                <Copy size={11} />
              </button>
            </p>
          </div>
        </div>

        {/* La acción principal depende de la naturaleza del proyecto: un script
            de una pasada no tiene un «servidor de desarrollo» que arrancar, y un
            repo sin nada ejecutable no tiene acción ninguna. */}
        <div className="run-actions">
          {isRunning ? (
            <>
              <button className="danger-outline" disabled={!!busy} onClick={onStop}>
                <CircleStop size={16} /> Detener
              </button>
              {/* Sin comando de arranque se podría cerrar, pero no volver a abrir. */}
              {kind === 'service' && scan.devCommand && (
                <button className="primary" disabled={!!busy} onClick={onRestart}>
                  <RotateCcw size={16} className={busy === 'restart' ? 'spin' : ''} /> Reiniciar
                </button>
              )}
            </>
          ) : primaryAction ? (
            <button
              className="primary"
              disabled={!!busy || install.running}
              onClick={() => void onRun(primaryAction.action, primaryAction.script)}
              title={install.running ? 'Espera a que terminen de instalarse las dependencias' : primaryAction.title}
            >
              {busy?.startsWith('run:') ? (
                <LoaderCircle size={16} className="spin" />
              ) : (
                <Play size={16} fill="currentColor" />
              )}
              {primaryAction.label}
            </button>
          ) : null}
        </div>
      </div>

      <div className="project-bar">
      <div className="status-strip">
        {/* Un estado que no puede cambiar no es un estado. */}
        {kind === 'script' || kind === 'inert' ? (
          <span className="estado-no-ejecutable" title={kindMeta[kind].hint}>
            {kindMeta[kind].label}
          </span>
        ) : install.running ? (
          // El backend marca «en ejecución» cualquier proceso administrado, así
          // que instalar dependencias hacía creer que el servidor ya estaba en pie.
          <span className="status-pill instalando" title="Se están instalando las dependencias del proyecto">
            <LoaderCircle size={11} className="spin" />
            Instalando dependencias
          </span>
        ) : (
          <StatusPill status={project.status} />
        )}
        {process && (
          <>
            <span className="divider" />
            <span>
              PID: <strong>{process.pid}</strong>
            </span>
          </>
        )}
        {project.port && servesOverHttp && (
          <>
            <span className="divider" />
            <span>
              Puerto: <strong>:{project.port}</strong>
            </span>
          </>
        )}
        {isRunning && !project.port && servesOverHttp && !install.running && (
          <>
            <span className="divider" />
            <span title="El proceso está vivo, pero no escucha en ningún puerto. Si no cambia, mira su salida en «Procesos y logs».">
              Sin puerto todavía
            </span>
          </>
        )}
        {isRunning && project.external && (
          <>
            <span className="divider" />
            <span title="Lo arrancó otro programa. Su salida se ve allí, no en esta ventana.">Iniciado fuera del panel</span>
          </>
        )}
        <span className="divider" />
        <span className="status-activity" title={formatDate(project.lastUsedAt || project.createdAt)}>
          Última actividad: {formatRelative(project.lastUsedAt || project.createdAt)}
        </span>
      </div>
      <div className="tool-row">
        {toolButtons.map(([id, label, Icon]) => (
          <button key={id} onClick={() => onLaunchTool(id)} title={`Abrir en ${label}`}>
            <Icon size={14} /> <span>{label}</span>
          </button>
        ))}
      </div>
      </div>

      {install.running && tab !== 'dependencies' && (
        <InstallStrip activity={install} onOpen={() => setTab('dependencies')} />
      )}

      {isMissingDeps && !isRunning && !install.running && (
        <div className="callout alert" role="status">
          <AlertTriangle size={18} />
          <div>
            <strong>Dependencias pendientes de instalación</strong>
            <span>
              Este proyecto tiene {scan.declaredDependencies} dependencias declaradas. Instálalas primero para desbloquear el servidor de desarrollo.
            </span>
          </div>
          <button className="primary" disabled={!!busy} onClick={() => setTab('dependencies')}>
            <PackageOpen size={15} />
            Ver
          </button>
        </div>
      )}

      <div className="tabs" role="tablist">
        {tabsVisibles.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            className={tab === id ? 'active' : ''}
            onClick={() => setTab(id)}
            role="tab"
            aria-selected={tab === id}
          >
            <Icon size={15} />
            {label}
            {id === 'environment' && !!env.data?.unprotectedKeys && (
              <span
                className="tab-badge warn"
                title={`${env.data.unprotectedKeys} claves están solo en los ficheros del disco y se perderían al borrar el proyecto`}
              >
                {env.data.unprotectedKeys}
              </span>
            )}
          </button>
        ))}
      </div>

      {tab === 'summary' && (
        <SummaryTab
          project={project}
          scan={scan}
          process={process}
          recentCommands={recentCommands}
          onRun={onRun}
          onNotify={onNotify}
        />
      )}
      {tab === 'git' && (
        <GitTab
          project={project}
          gitHubRepo={gitHubRepo}
          onNotify={onNotify}
          onReloadProject={onRefresh}
          reloadToken={gitReloadToken}
        />
      )}
      {tab === 'processes' && (
        <ProcessesTab
          project={project}
          logs={logs}
          onClearLogs={() => clearProjectLogs(project.id)}
          process={process}
          onNotify={onNotify}
        />
      )}
      {tab === 'dependencies' && (
        <DependenciesTab
          project={project}
          scan={scan}
          onRun={onRun}
          busy={busy}
          install={install}
          onCancelInstall={onStop}
          onOpenLogs={tabsVisibles.some(t => t.id === 'processes') ? () => setTab('processes') : undefined}
          onNotify={onNotify}
          onReloadProject={onRefresh}
        />
      )}
      {tab === 'disk' && (
        <DiskTab disk={disk} onLoad={onDisk} onPreviewCleanup={onPreviewCleanup} busy={busy} />
      )}
      {tab === 'scripts' && <ScriptsTab scripts={scan.scripts} onRun={onRun} busy={busy} />}
      {tab === 'environment' && (
        <EnvironmentTab
          data={env.data}
          loading={env.loading}
          busy={env.busy}
          onSave={draft =>
            env.saveVar({
              id: draft.id ?? null,
              projectId: project.id,
              scope: draft.scope.trim() || '.env',
              key: draft.key.trim(),
              value: draft.value,
              isSecret: draft.isSecret,
              isEnabled: draft.isEnabled,
              comment: draft.comment,
            })
          }
          onDelete={env.deleteVars}
          onImport={env.importVars}
          onWrite={env.writeFile}
          onCopy={env.copyAsEnv}
        />
      )}
    </>
  )
}
