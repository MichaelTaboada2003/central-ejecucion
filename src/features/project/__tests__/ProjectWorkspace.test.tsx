import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ProjectWorkspace } from '../ProjectWorkspace'
import { detalle, proyecto } from '../../../test/fixtures'
import type { ProjectDetail } from '../../../types'

const api = vi.hoisted(() => ({ getProjectGitStatus: vi.fn(), openExternalUrl: vi.fn() }))
vi.mock('../../../api', () => ({ api }))

const onRun = vi.fn()
function montar(over: Partial<ProjectDetail> = {}) {
  const props = {
    detail: detalle(over),
    tab: 'summary' as const,
    setTab: vi.fn(),
    disk: null,
    busy: null,
    onBack: vi.fn(),
    onRun,
    onStop: vi.fn(),
    onRestart: vi.fn(),
    onRefresh: vi.fn(),
    onDisk: vi.fn(),
    onPreviewCleanup: vi.fn(),
    onLaunchTool: vi.fn(),
    onOpenUrl: vi.fn(),
    onNotify: vi.fn(),
    onDeleteProject: vi.fn(),
    onTogglePin: vi.fn(),
    onToggleArchive: vi.fn(),
  }
  render(<ProjectWorkspace {...props} />)
  return props
}

beforeEach(() => vi.clearAllMocks())

describe('ProjectWorkspace: la acción principal depende de la naturaleza', () => {
  it('un servicio ofrece «Iniciar» y arranca el servidor de desarrollo', async () => {
    const usuario = userEvent.setup()
    montar()
    expect(screen.getByText('Servicio')).toBeTruthy()
    await usuario.click(screen.getByRole('button', { name: /^iniciar$/i }))
    expect(onRun).toHaveBeenCalledWith('dev', undefined)
  })

  it('un script NO se ejecuta desde el panel: se gestiona', () => {
    montar({
      project: proyecto({ kind: 'script', port: null, localUrl: null, devCommand: 'python main.py' }),
      scan: {
        kind: 'script',
        devCommand: 'python main.py',
        port: null,
        localUrl: null,
        installedDependencies: true,
        declaredDependencies: 3,
        scripts: [{ name: 'main.py', command: 'python main.py', source: 'main.py' }],
      } as ProjectDetail['scan'],
    })
    expect(document.querySelector('.kind-badge')?.textContent).toContain('Script')
    expect(document.querySelector('.estado-no-ejecutable')?.textContent).toBe('Script')
    expect(screen.queryByRole('button', { name: /ejecutar/i })).toBeNull()
    expect(screen.queryByRole('button', { name: /^iniciar$/i })).toBeNull()
  })

  it('un script no muestra las pestañas de ejecución', () => {
    montar({
      project: proyecto({ kind: 'script', port: null, localUrl: null }),
      scan: { kind: 'script', installedDependencies: true, declaredDependencies: 3, scripts: [] } as unknown as ProjectDetail['scan'],
    })
    const barra = document.querySelector('.tabs') as HTMLElement
    const pestanas = [...barra.querySelectorAll('button')].map(b => (b.textContent ?? '').trim())
    // «Entorno» sigue estando: un script también lee su `.env`, y sus
    // credenciales corren el mismo riesgo al borrar el proyecto.
    expect(pestanas).toEqual(['Resumen', 'Git & GitHub', 'Dependencias', 'Disco y limpieza', 'Entorno'])
  })

  it('un cuaderno abre Jupyter Lab', async () => {
    const usuario = userEvent.setup()
    montar({
      project: proyecto({ kind: 'notebook', port: 8888, localUrl: 'http://localhost:8888' }),
      scan: {
        kind: 'notebook',
        devCommand: 'jupyter lab',
        port: 8888,
        scripts: [{ name: 'notebook', command: 'jupyter lab', source: 'Jupyter' }],
      } as ProjectDetail['scan'],
    })
    await usuario.click(screen.getByRole('button', { name: /abrir jupyter lab/i }))
    expect(onRun).toHaveBeenCalledWith('notebook', undefined)
  })

  it('un proyecto sin nada ejecutable no ofrece ningún botón de arranque', () => {
    montar({
      project: proyecto({ kind: 'inert', port: null, localUrl: null, devCommand: null }),
      scan: { kind: 'inert', devCommand: null, port: null, scripts: [] } as unknown as ProjectDetail['scan'],
    })
    expect(screen.queryByRole('button', { name: /^iniciar$/i })).toBeNull()
  })
})

describe('ProjectWorkspace: puerto y URL solo donde tienen sentido', () => {
  it('un servicio muestra su puerto y el enlace para abrirlo', () => {
    montar()
    // «:3000» aparece también en la URL del enlace: se busca la etiqueta.
    expect(screen.getByText(/Puerto:/)).toBeTruthy()
    expect(screen.getByRole('button', { name: /abrir http/i })).toBeTruthy()
  })

  it('un servicio arrancado por otro programa no se puede detener ni reiniciar desde aquí', () => {
    montar({ project: proyecto({ status: 'running', external: true, port: 8600, localUrl: 'http://localhost:8600' }) })
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /detener/i }).disabled).toBe(true)
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /reiniciar/i }).disabled).toBe(true)
    expect(screen.getByText('Iniciado fuera del panel')).toBeTruthy()
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /abrir http:\/\/localhost:8600/i }).disabled).toBe(false)
  })

  it('un proceso vivo que no escucha no ofrece una dirección que no existe', () => {
    montar({ project: proyecto({ status: 'running', port: null, localUrl: null }) })
    expect(screen.getByText('Sin puerto todavía')).toBeTruthy()
    expect(screen.queryByRole('button', { name: /abrir http/i })).toBeNull()
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /reiniciar/i }).disabled).toBe(false)
  })

  it('un script no muestra puerto ni URL aunque la fila guarde uno viejo', () => {
    montar({
      project: proyecto({ kind: 'script', port: 3000, localUrl: 'http://localhost:3000' }),
      scan: { kind: 'script', scripts: [{ name: 'main.py', command: 'python main.py', source: 'main.py' }] } as ProjectDetail['scan'],
    })
    expect(screen.queryByText(/Puerto:/)).toBeNull()
    expect(screen.queryByRole('button', { name: /abrir http/i })).toBeNull()
  })

  it('la naturaleza que se muestra es la deducida por el detector', () => {
    montar({ project: proyecto({ kind: 'service' }) })
    expect(document.querySelector('.kind-badge')?.textContent).toContain('Servicio')
  })
})

describe('ProjectWorkspace: instalar dependencias no se confunde con estar en marcha', () => {
  const instalando = {
    process: { projectId: 'proj-1', pid: 4242, startedAt: '2026-01-01T10:00:00.000Z', command: 'pnpm install' },
    recentCommands: [
      {
        id: 'cmd-install',
        projectId: 'proj-1',
        action: 'install',
        command: 'pnpm install',
        startedAt: '2026-01-01T10:00:00.000Z',
        endedAt: null,
        exitCode: null,
        status: 'running' as const,
        errorMessage: null,
      },
    ],
  }

  it('el estado dice qué está pasando en vez de heredar el «en ejecución» del backend', () => {
    montar({ project: proyecto({ status: 'running' }), ...instalando })
    // La píldora de la cabecera y el aviso de avance lo dicen a la vez.
    expect(screen.getAllByText('Instalando dependencias').length).toBeGreaterThan(0)
    const tira = document.querySelector('.status-strip')
    expect(tira?.querySelector('.status-pill.instalando')).toBeTruthy()
    expect(tira?.querySelector('.status-pill.running')).toBeNull()
  })

  it('desde otra pestaña el avance sigue a la vista y lleva a la suya', async () => {
    const usuario = userEvent.setup()
    const props = montar({
      project: proyecto({ status: 'running' }),
      scan: { ...detalle().scan, installedDependencies: false, declaredDependencies: 12 },
      ...instalando,
    })
    // El aviso rojo de «faltan dependencias» sobra mientras se están instalando.
    expect(screen.queryByText('Dependencias pendientes de instalación')).toBeNull()
    await usuario.click(screen.getByRole('button', { name: /ver avance/i }))
    expect(props.setTab).toHaveBeenCalledWith('dependencies')
  })

  it('no se arranca el servidor con el entorno a medio instalar', () => {
    montar({ project: proyecto({ status: 'stopped' }), ...instalando })
    expect(screen.getByRole('button', { name: /^iniciar$/i })).toHaveProperty('disabled', true)
  })
})

describe('ProjectWorkspace: pestañas y metadatos integrados en Resumen', () => {
  it('un servicio ofrece las 7 pestañas principales sin la pestaña obsoleta de configuración', () => {
    montar({ project: proyecto({ kind: 'service' }) })
    const barra = document.querySelector('.tabs') as HTMLElement
    const pestanas = [...barra.querySelectorAll('button')].map(b => (b.textContent ?? '').trim())
    expect(pestanas).toEqual([
      'Resumen',
      'Git & GitHub',
      'Procesos y logs',
      'Dependencias',
      'Disco y limpieza',
      'Scripts',
      'Entorno',
    ])
    expect(pestanas).not.toContain('Configuración')
  })

  it('la pestaña Resumen incluye la sección de detalles del proyecto y rutas', () => {
    montar({
      project: proyecto({ path: '/Users/test/mi-proyecto', canonicalPath: '/Users/test/mi-proyecto' }),
    })
    expect(screen.getByText('Detalles del Proyecto')).toBeTruthy()
    expect(screen.getByText('Inmutabilidad de alcance')).toBeTruthy()
    expect(screen.getAllByText('/Users/test/mi-proyecto').length).toBeGreaterThanOrEqual(2)
  })
})

