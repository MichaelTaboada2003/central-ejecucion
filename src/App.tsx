import {
  Command,
  Database,
  Search,
  Settings2,
  X,
} from 'lucide-react'
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api } from './api'

import { projectKind, type StatusFilter } from './lib/projects'
import { useTauriEvent } from './lib/tauriEvent'
import { useEnvVault } from './hooks/useEnvVault'
import { useGitHub } from './hooks/useGitHub'
import { useGitOverview } from './hooks/useGitOverview'
import { reportError, useNotices } from './hooks/useNotices'
import { useProjectDetail } from './hooks/useProjectDetail'
import { useProjects } from './hooks/useProjects'
import { useProjectSync } from './hooks/useProjectSync'
import { useStable } from './hooks/useStable'
import { ErrorBoundary } from './components/ErrorBoundary'
import { GitHubLogo } from './components/GitHubLogo'
import { LoadingInline, LoadingScreen } from './components/Primitives'
import { Toasts } from './components/Toasts'
import { Dashboard } from './features/dashboard/Dashboard'
import { Palette } from './features/modals/Palette'
import { Sidebar, type ViewMode } from './features/shell/Sidebar'
import type {
  GitHubRepo,
  IdeSettings,
  Project,
} from './types'
import './App.css'

type Modal = 'register' | 'settings' | 'palette' | 'shortcuts' | null

// El arranque solo necesita el panel. El resto se carga en cuanto la ventana
// está pintada y ociosa, así que al pulsar ya está listo.
const views = {
  workspace: () => import('./features/project/ProjectWorkspace'),
  ports: () => import('./features/ports/PortRadarView'),
  github: () => import('./features/github/GitHubHubView'),
  vault: () => import('./features/env/EnvVaultView'),
  register: () => import('./features/modals/RegisterModal'),
  settings: () => import('./features/modals/SettingsModal'),
  shortcuts: () => import('./features/modals/ShortcutsModal'),
  clone: () => import('./features/modals/CloneModal'),
  cleanup: () => import('./features/modals/CleanupModal'),
  remove: () => import('./features/modals/DeleteProjectModal'),
  stopExternal: () => import('./features/modals/StopExternalModal'),
  offload: () => import('./features/modals/SafeOffloadModal'),
}
const ProjectWorkspace = lazy(() => views.workspace().then(module => ({ default: module.ProjectWorkspace })))
const PortRadarView = lazy(() => views.ports().then(module => ({ default: module.PortRadarView })))
const GitHubHubView = lazy(() => views.github().then(module => ({ default: module.GitHubHubView })))
const EnvVaultView = lazy(() => views.vault().then(module => ({ default: module.EnvVaultView })))
const RegisterModal = lazy(() => views.register().then(module => ({ default: module.RegisterModal })))
const SettingsModal = lazy(() => views.settings().then(module => ({ default: module.SettingsModal })))
const ShortcutsModal = lazy(() => views.shortcuts().then(module => ({ default: module.ShortcutsModal })))
const CloneModal = lazy(() => views.clone().then(module => ({ default: module.CloneModal })))
const CleanupModal = lazy(() => views.cleanup().then(module => ({ default: module.CleanupModal })))
const StopExternalModal = lazy(() => views.stopExternal().then(module => ({ default: module.StopExternalModal })))
const DeleteProjectModal = lazy(() => views.remove().then(module => ({ default: module.DeleteProjectModal })))
const SafeOffloadModal = lazy(() => views.offload().then(module => ({ default: module.SafeOffloadModal })))

export default function App() {
  // Estado de la interfaz. Todo lo que es datos vive en su propio hook.
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [filter, setFilter] = useState('')
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all')
  const [modal, setModal] = useState<Modal>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [ideSettings, setIdeSettings] = useState<IdeSettings | null>(null)
  const [viewMode, setViewMode] = useState<ViewMode>('local')
  const [offloadCandidate, setOffloadCandidate] = useState<Project | null>(null)
  const [cloneCandidate, setCloneCandidate] = useState<GitHubRepo | null>(null)
  const [deleteCandidate, setDeleteCandidate] = useState<Project | null>(null)
  const [externalStop, setExternalStop] = useState<{ project: Project; restart: boolean } | null>(null)
  const [defaultCloneDir, setDefaultCloneDir] = useState<string>('')
  const searchRef = useRef<HTMLInputElement>(null)

  const [lastSession, setLastSession] = useState<string[]>([])

  const { notices, notify, dismiss } = useNotices()
  const clearSelection = useCallback(() => setSelectedId(null), [])
  const selectFirst = useCallback((projectId: string) => setSelectedId(projectId), [])

  const {
    projects, loading, loadProjects, togglePin, toggleArchive, refreshAll,
    groups, visibleProjects, stats,
  } = useProjects({ notify, onSelect: selectFirst, query: filter, statusFilter })

  const {
    detail, tab, setTab, disk, setDisk, cleanup, setCleanup, loadDetail, selectedIdRef, openNextOn,
  } = useProjectDetail({ selectedId, clearSelection, loadProjects, notify })

  const showOutput = (projectId: string) => {
    setViewMode('local')
    if (selectedIdRef.current === projectId) setTab('processes')
    else {
      openNextOn('processes')
      setSelectedId(projectId)
    }
  }
  useProjectSync({
    projects,
    loadProjects,
    loadDetail,
    selectedIdRef,
    onCrash: ({ projectId, projectName, action: crashed, exitCode }) => {
      // La instalación ya cuenta su propio final en «Dependencias».
      if (crashed === 'install') return
      notify(`«${projectName}» terminó con error${exitCode === null ? '' : ` (código ${exitCode})`}.`, 'error', {
        label: 'Ver salida',
        run: () => showOutput(projectId),
      })
    },
  })
  useTauriEvent<string>('tray://open-project', projectId => {
    setModal(null)
    openProject(projectId)
  })
  useTauriEvent<string>('tray://confirm-stop', projectId => {
    const project = projects.find(candidate => candidate.id === projectId)
    if (project) setExternalStop({ project, restart: false })
  })
  useTauriEvent<string>('tray://error', reportError)
  const github = useGitHub()
  const vault = useEnvVault(notify)

  useEffect(() => {
    void loadProjects(true)
    void api.getLastSession().then(setLastSession).catch(() => {})
    void api.getDefaultCloneDir().then(dir => setDefaultCloneDir(dir)).catch(() => {})
  }, [loadProjects])

  useEffect(() => {
    if (loading) return
    const timer = window.setTimeout(() => Object.values(views).forEach(load => void load().catch(() => {})), 400)
    return () => window.clearTimeout(timer)
  }, [loading])

  // Estables a propósito: son props de la barra lateral memoizada.
  const navigate = useCallback((view: ViewMode) => {
    setSelectedId(null)
    setViewMode(view)
  }, [])
  const openProject = useCallback((projectId: string) => {
    setSelectedId(projectId)
    setViewMode('local')
  }, [])
  const openRegister = useCallback(() => setModal('register'), [])

  const gitOverview = useGitOverview(!selectedId && viewMode === 'local', projects.length)

  const handleSearchChange = (value: string) => {
    setFilter(value)
    if (value.trim()) {
      if (selectedId) setSelectedId(null)
      if (viewMode !== 'local') setViewMode('local')
    }
  }

  const handleSearchKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'Escape') {
      event.preventDefault()
      setFilter('')
      searchRef.current?.blur()
    } else if (event.key === 'ArrowDown') {
      event.preventDefault()
      document.querySelector<HTMLElement>('.project-table .table-row')?.focus()
    }
  }

  // La lista es la única fuente de verdad de las banderas de un proyecto: el
  // detalle las leía por su cuenta y había que mantener las dos copias de
  // acuerdo a mano en cada acción de fijar, archivar o cambiar la naturaleza.
  const activeDetail = useMemo(() => {
    if (!detail) return null
    const fromList = projects.find(project => project.id === detail.project.id)
    return fromList ? { ...detail, project: fromList } : detail
  }, [detail, projects])

  // Los tres son envoltorios finos sobre el hook: lo único que añade la
  // interfaz es detener la propagación del clic —vienen de botones dentro de
  // filas— y abrir la sección de archivados al archivar.
  const handleTogglePin = useStable((project: Project, e?: React.MouseEvent) => {
    e?.stopPropagation()
    return togglePin(project)
  })

  const handleToggleArchive = useStable((project: Project, e?: React.MouseEvent) => {
    e?.stopPropagation()
    return toggleArchive(project)
  })

  const action = async (name: string, operation: () => Promise<unknown>) => {
    setBusy(name)
    try {
      await operation()
      // Ambos refrescos son independientes: encadenarlos duplicaba la espera.
      await Promise.all([loadProjects(), selectedId ? loadDetail(selectedId) : null])
    } catch (error) {
      reportError(error)
    } finally {
      setBusy(null)
    }
  }

  const handleRun = (
    actionName: 'dev' | 'build' | 'test' | 'lint' | 'format' | 'typecheck' | 'install' | 'script' | 'notebook',
    script?: string
  ) => {
    if (!detail) return
    return action(`run:${actionName}`, async () => {
      await api.runProject({
        projectId: detail.project.id,
        action: actionName,
        script,
      })
      // `runProject` solo devuelve el proceso recién lanzado: la instalación aún
      // está corriendo. Anunciarla como terminada llevaba a intentar arrancar el
      // servidor con las dependencias a medio instalar. El avance se sigue en la
      // pestaña «Dependencias», y allí mismo se avisa cuando termina.
      if (actionName === 'install') {
        notify('Instalación iniciada: el avance se ve en «Dependencias».', 'info')
      } else {
        notify(`Comando '${actionName}' iniciado con éxito.`)
      }
    })
  }

  const handleQuickRun = useStable((project: Project, e?: React.MouseEvent) => {
    e?.stopPropagation()
    return action(`run:quick:${project.id}`, async () => {
      await api.runProject({ projectId: project.id, action: 'dev' })
      notify(`Iniciado ${project.name}`)
    })
  })

  const handleQuickStop = useStable((project: Project, e?: React.MouseEvent) => {
    e?.stopPropagation()
    if (project.external) return setExternalStop({ project, restart: false })
    return action(`stop:quick:${project.id}`, async () => {
      await api.stopProject(project.id)
      notify(`Detenido ${project.name}`)
    })
  })

  const confirmExternalStop = async ({ project, restart }: { project: Project; restart: boolean }) => {
    await action(`external:${project.id}`, async () => {
      if (restart) await api.restartProject(project.id, true)
      else await api.stopProject(project.id, true)
      notify(restart ? `Reiniciado ${project.name}` : `Detenido ${project.name}`)
    })
    setExternalStop(null)
  }

  const handleStopAll = () =>
    action('stop-all', async () => {
      // Lo que arrancó otro programa no es del panel: ni lo intenta.
      const running = projects.filter(project => project.status === 'running' && !project.external)
      if (!running.length) return notify('Lo que está en marcha se inició fuera del panel: deténlo uno a uno para confirmarlo.', 'info')
      const results = await Promise.allSettled(running.map(project => api.stopProject(project.id)))
      const failed = running.filter((_, index) => results[index].status === 'rejected')
      const stopped = running.length - failed.length
      if (stopped) notify(stopped === 1 ? '1 proyecto detenido.' : `${stopped} proyectos detenidos.`)
      if (failed.length) {
        notify(`No se detuvo ${failed.map(project => project.name).join(', ')}.`, 'error')
      }
    })

  // Lo que había en marcha al salir, descontando lo borrado o ya arrancado.
  const resumable = useMemo(
    () => projects.filter(project => lastSession.includes(project.id) && project.status !== 'running' && !project.isArchived),
    [projects, lastSession]
  )
  const dismissSession = () => {
    setLastSession([])
    void api.clearLastSession().catch(() => {})
  }
  const handleResume = () =>
    action('resume', async () => {
      const failures: string[] = []
      // De uno en uno: cada arranque busca un puerto libre, y dos a la vez
      // podrían elegir el mismo.
      for (const project of resumable) {
        try {
          await api.runProject({ projectId: project.id, action: 'dev' })
        } catch (error) {
          failures.push(`${project.name}: ${error instanceof Error ? error.message : String(error)}`)
        }
      }
      const started = resumable.length - failures.length
      if (started) notify(started === 1 ? '1 servidor en marcha de nuevo.' : `${started} servidores en marcha de nuevo.`)
      failures.forEach(failure => notify(failure, 'error'))
      dismissSession()
    })

  // Los metadatos sólo se recalculan al registrar o al pulsar «Actualizar» en un
  // proyecto, así que al cambiar el detector quedaban etiquetas de versiones
  // anteriores. Esto los reescribe todos de una pasada.
  const handleRefreshAll = () =>
    action('refresh-all', async () => {
      const cuantos = await refreshAll()
      notify(`${cuantos} proyecto(s) reescaneados y sus metadatos actualizados.`)
    })

  const handleRefresh = () =>
    detail &&
    action('refresh', async () => {
      await api.refreshProject(detail.project.id)
      notify('Metadatos y uso de disco actualizados.')
    })

  const handleDisk = useCallback(async () => {
    if (!detail) return
    setBusy('disk')
    try {
      const report = await api.getDiskReport(detail.project.id)
      setDisk(report)
    } catch (error) {
      reportError(error)
    } finally {
      setBusy(null)
    }
  }, [detail])

  const previewCleanup = () =>
    detail && action('preview', async () => setCleanup(await api.previewCleanup(detail.project.id)))

  const performCleanup = (targets: string[]) =>
    detail &&
    action('cleanup', async () => {
      const deleted = await api.cleanProject(detail.project.id, targets)
      setCleanup(null)
      setDisk(await api.getDiskReport(detail.project.id))
      notify(`${deleted.length} directorio(s) regenerable(s) eliminado(s).`)
    })

  const launchTool = (tool: string) =>
    detail && action(`tool:${tool}`, () => api.launchTool(detail.project.id, tool))

  const toggleActiveProject = () => {
    if (!activeDetail || busy) return
    const { project } = activeDetail
    if (project.status === 'running') void handleQuickStop(project)
    else if (project.devCommand && projectKind(project) === 'service') void handleQuickRun(project)
  }

  const refreshSettings = useCallback(async () => {
    const [settings, cloneDir] = await Promise.all([
      api.getIdeSettings(),
      api.getDefaultCloneDir().catch(() => ''),
    ])
    setIdeSettings(settings)
    setDefaultCloneDir(cloneDir)
    setModal('settings')
  }, [])
  const openSettings = useCallback(() => void refreshSettings().catch(reportError), [refreshSettings])

  const onShortcut = useStable((event: KeyboardEvent) => {
    if (event.defaultPrevented) return
    const modalOpen = document.querySelector('.modal-backdrop') !== null
    if (event.key === 'Escape') {
      const typing = event.target instanceof HTMLElement && event.target.matches('input, textarea, select')
      if (!modalOpen && !typing && selectedId) setSelectedId(null)
      return
    }
    if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return
    const shortcuts: Record<string, () => void> = {
      k: () => setModal('palette'),
      n: () => setModal('register'),
      '/': () => setModal('shortcuts'),
      ',': openSettings,
      f: () => {
        searchRef.current?.focus()
        searchRef.current?.select()
      },
      r: () => {
        if (busy) return
        if (activeDetail) void handleRefresh()
        else void handleRefreshAll()
      },
      '1': () => navigate('local'),
      '2': () => navigate('github'),
      '3': () => navigate('ports'),
      '4': () => vault.totalCount > 0 && navigate('vault'),
      Enter: toggleActiveProject,
    }
    const run = shortcuts[event.key.length === 1 ? event.key.toLowerCase() : event.key]
    // Con un diálogo abierto solo se puede saltar a la paleta.
    if (!run || (modalOpen && event.key.toLowerCase() !== 'k')) return
    event.preventDefault()
    run()
  })
  useEffect(() => {
    window.addEventListener('keydown', onShortcut)
    return () => window.removeEventListener('keydown', onShortcut)
  }, [onShortcut])

  const register = async (path: string, name: string, tags: string[]) => {
    await action('register', async () => {
      const project = await api.registerProject(path, name, tags)
      setSelectedId(project.id)
      setModal(null)
      notify(`${project.name} quedó registrado localmente.`)
    })
  }

  const handleCloneRepo = (repo: GitHubRepo) => {
    setCloneCandidate(repo)
  }

  const handleConfirmClone = async (repo: GitHubRepo, targetPath: string, makeDefault: boolean) => {
    return action(`clone:${repo.name}`, async () => {
      if (makeDefault) {
        const lastSlash = targetPath.lastIndexOf('/')
        const parentDir = lastSlash > 0 ? targetPath.substring(0, lastSlash) : targetPath
        if (parentDir) {
          const saved = await api.setDefaultCloneDir(parentDir)
          setDefaultCloneDir(saved)
        }
      }
      const project = await api.cloneGitHubRepo({
        repoName: repo.name,
        cloneUrl: repo.cloneUrl,
        isPrivate: repo.isPrivate,
        targetPath,
      })
      setCloneCandidate(null)
      await loadProjects(true)
      void github.load()
      setSelectedId(project.id)
      setViewMode('local')
      notify(`Repositorio «${repo.name}» clonado en «${project.path}» y registrado exitosamente.`)
    })
  }

  // El archivado borra la carpeta del disco, así que solo se acepta una
  // correspondencia inequívoca. Buscar por nombre podía apuntar a otro proyecto
  // que simplemente se llamara igual que el repositorio.
  const handleSafeOffload = (repo: GitHubRepo) => {
    const proj = projects.find(
      p => (repo.localProjectId && p.id === repo.localProjectId) || (repo.localPath && p.canonicalPath === repo.localPath)
    )
    if (proj) {
      setOffloadCandidate(proj)
    } else {
      notify(
`«${repo.name}» está en el disco pero no registrado en el panel. Regístralo primero para poder archivarlo desde aquí.`,
'error')
    }
  }

  const performSafeOffload = (candidate: Project, force: boolean) => {
    return action(`offload:${candidate.id}`, async () => {
      const result = await api.safeOffloadProject(candidate.id, force)
      setOffloadCandidate(null)
      if (selectedId === candidate.id) {
        setSelectedId(null)
      }
      await loadProjects(true)
      void github.load()
      // Las variables del proyecto acaban de quedarse huérfanas: sin recontar,
      // la bóveda no aparecería en la barra lateral hasta reiniciar la app.
      await vault.loadCount()
      notify(result.message)
    })
  }

  const handleDeleteProject = (candidate: Project) => {
    return action(`delete:${candidate.id}`, async () => {
      // Se cuenta ANTES de borrar: después la variable ya no tiene proyecto y no
      // hay forma de saber cuántas eran las de este. El contador global de la
      // bóveda no sirve porque puede haber huérfanas de otros borrados.
      const rescued = await api.getProjectEnvVars(candidate.id).then(env => env.vars.length).catch(() => 0)
      await api.deleteProject(candidate.id, true)
      setDeleteCandidate(null)
      if (selectedId === candidate.id) {
        setSelectedId(null)
      }
      await loadProjects(true)
      void github.load()
      await vault.loadCount()
      notify(
`Proyecto «${candidate.name}» y sus archivos locales eliminados de tu computador.` +
  (rescued
    ? ` Sus ${rescued} ${rescued === 1 ? 'variable de entorno sigue' : 'variables de entorno siguen'} en la bóveda.`
    : ''))
    })
  }

  const handleSaveGitHubToken = (token: string) => github.saveToken(token)

  // Un índice por clave evita recorrer la lista completa de repos una vez por
  // proyecto en cada render de la barra lateral y del dashboard.
  const githubIndex = useMemo(() => {
    const byProjectId = new Map<string, GitHubRepo>()
    const byPath = new Map<string, GitHubRepo>()
    const byName = new Map<string, GitHubRepo>()
    for (const repo of github.repos) {
      if (repo.localProjectId && !byProjectId.has(repo.localProjectId)) byProjectId.set(repo.localProjectId, repo)
      if (repo.localPath && !byPath.has(repo.localPath)) byPath.set(repo.localPath, repo)
      const name = repo.name.toLowerCase()
      if (!byName.has(name)) byName.set(name, repo)
    }
    return { byProjectId, byPath, byName }
  }, [github.repos])

  const getGitHubRepo = useCallback(
    (project: Project) =>
      githubIndex.byProjectId.get(project.id) ??
      githubIndex.byPath.get(project.canonicalPath) ??
      githubIndex.byName.get(project.name.toLowerCase()),
    [githubIndex]
  )

  const isGitHubConnected = useCallback(
    (project: Project) => project.tags.includes('github') || getGitHubRepo(project) !== undefined,
    [getGitHubRepo]
  )

  return (
    <main className="app-shell">
      <Sidebar
        groups={groups}
        totalProjects={projects.length}
        selectedId={selectedId}
        viewMode={viewMode}
        githubRepoCount={github.status?.totalRepos ?? 0}
        vaultTotal={vault.totalCount}
        vaultOrphans={vault.count}
        runningCount={stats.running}
        isGitHubConnected={isGitHubConnected}
        onNavigate={navigate}
        onOpenProject={openProject}
        onTogglePin={togglePin}
        onToggleArchive={toggleArchive}
        onRegister={openRegister}
        onSettings={openSettings}
      />

      <section className="main-area">
        <header className="topbar">
          <div className="topbar-left">
            <div className="system-status-chip">
              <Database size={13} color="var(--accent-primary)" />
              <span>SQLite Conectado</span>
            </div>
            {github.status?.authenticated ? (
              <div
                className="system-status-chip github"
                style={{ cursor: 'pointer' }}
                onClick={() => {
                  setSelectedId(null)
                  setViewMode('github')
                }}
                title="Ver repositorios en GitHub Cloud Hub"
              >
                <GitHubLogo size={13} color="var(--accent-cyan)" />
                <span>GitHub: @{github.status.username} ({github.status.totalRepos} repos)</span>
              </div>
            ) : (
              <div
                className="system-status-chip"
                style={{ cursor: 'pointer', opacity: 0.7 }}
                onClick={() => openSettings()}
                title="Configurar conexión con GitHub"
              >
                <GitHubLogo size={13} />
                <span>Vincular GitHub</span>
              </div>
            )}
          </div>
          <div className="topbar-actions">
            <div className="search">
              <Search size={15} />
              <input
                ref={searchRef}
                value={filter}
                onChange={event => handleSearchChange(event.target.value)}
                onKeyDown={handleSearchKeyDown}
                placeholder="Buscar proyectos, stacks o etiquetas…"
                aria-label="Buscar proyectos"
              />
              {filter ? (
                <button
                  type="button"
                  className="search-clear-btn"
                  onClick={() => {
                    setFilter('')
                    searchRef.current?.focus()
                  }}
                  title="Limpiar búsqueda (Esc)"
                  aria-label="Limpiar búsqueda"
                >
                  <X size={14} />
                </button>
              ) : (
                <kbd>⌘F</kbd>
              )}
            </div>
            <button className="command-button" onClick={() => setModal('palette')}>
              <Command size={14} /> Comandos <kbd>⌘K</kbd>
            </button>
            <button className="avatar" aria-label="Ajustes" onClick={() => openSettings()} style={{ overflow: 'hidden', padding: 0 }}>
              {github.status?.avatarUrl ? (
                <img
                  src={github.status.avatarUrl}
                  alt={github.status.username || 'Ajustes'}
                  referrerPolicy="no-referrer"
                  crossOrigin="anonymous"
                  style={{ width: '100%', height: '100%', objectFit: 'cover' }}
                />
              ) : (
                <Settings2 size={16} />
              )}
            </button>
          </div>
        </header>

        <div className="content">
          <ErrorBoundary resetKey={`${viewMode}:${selectedId}`}>
          <Suspense fallback={<LoadingInline />}>
          {loading ? (
            <LoadingScreen />
          ) : activeDetail ? (
            <ProjectWorkspace
              detail={activeDetail}
              gitHubRepo={getGitHubRepo(activeDetail.project)}
              tab={tab}
              setTab={setTab}
              disk={disk}
              busy={busy}
              onBack={() => setSelectedId(null)}
              onRun={handleRun}
              onStop={() => {
                const { project } = activeDetail
                if (project.external) setExternalStop({ project, restart: false })
                else void action('stop', () => api.stopProject(project.id))
              }}
              onRestart={() => {
                const { project } = activeDetail
                if (project.external) setExternalStop({ project, restart: true })
                else void action('restart', () => api.restartProject(project.id))
              }}
              onRefresh={handleRefresh}
              onDisk={handleDisk}
              onPreviewCleanup={previewCleanup}
              onLaunchTool={launchTool}
              onOpenUrl={() => action('url', () => api.openProjectUrl(activeDetail.project.id))}
              onNotify={(text, kind) => notify(text, kind)}
              onDeleteProject={setDeleteCandidate}
              onTogglePin={handleTogglePin}
              onToggleArchive={handleToggleArchive}
            />
          ) : viewMode === 'ports' ? (
            <PortRadarView onOpenProject={openProject} onNotify={notify} />
          ) : viewMode === 'vault' ? (
            <EnvVaultView
              snapshot={vault.snapshot}
              orphans={vault.orphans}
              projects={projects}
              loading={vault.loading}
              busy={vault.busy}
              onLoad={silencioso => void vault.load(silencioso)}
              onAdopt={(request, projectName) => void vault.adopt(request, projectName)}
              onDiscard={(ids, label) => void vault.discard(ids, label)}
              onCopy={ids => void vault.copyAsEnv(ids)}
            />
          ) : viewMode === 'github' ? (
            <GitHubHubView
              status={github.status}
              repos={github.repos}
              loading={github.loading}
              onRefresh={github.load}
              onClone={handleCloneRepo}
              onOpenLocal={repo => {
                if (!repo.localProjectId) {
                  notify(
`«${repo.name}» ya está en ${repo.localPath ?? 'tu disco'}, pero no está registrado en el panel. Regístralo para gestionarlo desde aquí.`,
'info')
                  return
                }
                setSelectedId(repo.localProjectId)
                setViewMode('local')
              }}
              onSafeOffload={handleSafeOffload}
              onOpenSettings={() => openSettings()}
              busy={busy}
            />
          ) : (
            <Dashboard
              projects={visibleProjects}
              allProjectsCount={projects.length}
              query={filter}
              onClearSearch={() => setFilter('')}
              stats={stats}
              onRefreshAll={handleRefreshAll}
              statusFilter={statusFilter}
              setStatusFilter={setStatusFilter}
              isGitHubConnected={isGitHubConnected}
              onSelect={id => {
                setSelectedId(id)
                setViewMode('local')
              }}
              onRegister={() => setModal('register')}
              onQuickRun={handleQuickRun}
              onQuickStop={handleQuickStop}
              onDeleteProject={setDeleteCandidate}
              onTogglePin={handleTogglePin}
              onToggleArchive={handleToggleArchive}
              busy={busy}
              gitOverview={gitOverview}
              resumable={resumable}
              onResume={() => void handleResume()}
              onDismissResume={dismissSession}
              onStopAll={() => void handleStopAll()}
            />
          )}
          </Suspense>
          </ErrorBoundary>
        </div>
      </section>

      <Toasts notices={notices} onDismiss={dismiss} />

      <Suspense fallback={null}>
      {offloadCandidate && (
        <SafeOffloadModal
          candidate={offloadCandidate}
          onClose={() => setOffloadCandidate(null)}
          onConfirm={performSafeOffload}
          busy={busy === `offload:${offloadCandidate.id}`}
        />
      )}

      {externalStop && (
        <StopExternalModal
          {...externalStop}
          onClose={() => setExternalStop(null)}
          onConfirm={() => void confirmExternalStop(externalStop)}
          busy={busy === `external:${externalStop.project.id}`}
        />
      )}

      {deleteCandidate && (
        <DeleteProjectModal
          candidate={deleteCandidate}
          onClose={() => setDeleteCandidate(null)}
          onConfirm={handleDeleteProject}
          busy={busy === `delete:${deleteCandidate.id}`}
        />
      )}

      {cloneCandidate && (
        <CloneModal
          repo={cloneCandidate}
          defaultCloneDir={defaultCloneDir}
          onClose={() => setCloneCandidate(null)}
          onConfirmClone={handleConfirmClone}
          busy={!!busy && busy.startsWith('clone:')}
        />
      )}

      {modal === 'register' && (
        <RegisterModal
          busy={busy === 'register'}
          onClose={() => setModal(null)}
          onSubmit={register}
        />
      )}

      {modal === 'settings' && (
        <SettingsModal
          settings={ideSettings}
          githubStatus={github.status}
          defaultCloneDir={defaultCloneDir}
          onClose={() => setModal(null)}
          onSaveIde={async settings => {
            await action('settings', async () => {
              const saved = await api.saveIdeSettings(settings)
              setIdeSettings(saved)
              notify('Configuración de herramientas guardada.')
              setModal(null)
            })
          }}
          onSaveGitHubToken={handleSaveGitHubToken}
          onSaveDefaultCloneDir={async path => {
            const saved = await api.setDefaultCloneDir(path)
            setDefaultCloneDir(saved)
            notify('Ruta base de clonación guardada.')
          }}
        />
      )}

      {modal === 'palette' && (
        <Palette
          projects={projects}
          onClose={() => setModal(null)}
          onRegister={() => setModal('register')}
          onSettings={() => openSettings()}
          onDashboard={() => {
            setSelectedId(null)
            setViewMode('local')
            setModal(null)
          }}
          onGitHub={() => {
            navigate('github')
            setModal(null)
          }}
          onPorts={() => {
            navigate('ports')
            setModal(null)
          }}
          onToggleRun={project => {
            setModal(null)
            void (project.status === 'running' ? handleQuickStop(project) : handleQuickRun(project))
          }}
          onVault={
            vault.totalCount > 0
              ? () => {
                  setSelectedId(null)
                  setViewMode('vault')
                  setModal(null)
                }
              : undefined
          }
          onRefreshAll={() => void handleRefreshAll()}
          onStopAll={stats.running > 1 ? () => void handleStopAll() : undefined}
          onShortcuts={() => setModal('shortcuts')}
          onSelectProject={id => {
            setSelectedId(id)
            setViewMode('local')
            setModal(null)
          }}
        />
      )}

      {cleanup && (
        <CleanupModal
          preview={cleanup}
          onClose={() => setCleanup(null)}
          onConfirm={performCleanup}
          busy={busy === 'cleanup'}
        />
      )}

      {modal === 'shortcuts' && <ShortcutsModal onClose={() => setModal(null)} />}
      </Suspense>
    </main>
  )
}
