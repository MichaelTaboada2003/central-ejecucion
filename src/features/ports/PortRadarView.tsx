import { ArrowUpRight, CircleStop, FolderOpen, Radar, RefreshCw, Search, ShieldAlert } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api } from '../../api'
import { reportError } from '../../hooks/useNotices'
import { LoadingInline } from '../../components/Primitives'
import type { ListeningPort } from '../../types'

type Filter = 'all' | 'mine' | 'conflicts' | 'system'

const REFRESH_MS = 4000
/** Marcas de referencia del espectro. */
const LANDMARKS = [80, 1024, 3000, 8000, 49152]

/** Posición (0–1) de un puerto en el espectro. Escala logarítmica: casi todo
 *  lo interesante vive entre 3000 y 9000, y en lineal quedaría amontonado en
 *  el primer 15 % de la barra. */
export function spectrumPosition(port: number): number {
  const min = Math.log10(20)
  const max = Math.log10(65535)
  return Math.min(1, Math.max(0, (Math.log10(Math.max(port, 20)) - min) / (max - min)))
}

export function classifyPort(row: ListeningPort): 'conflict' | 'mine' | 'system' {
  if (row.blockedProjects.length) return 'conflict'
  return row.projectId ? 'mine' : 'system'
}

export function PortRadarView({
  onOpenProject,
  onNotify,
}: {
  onOpenProject: (projectId: string) => void
  onNotify: (text: string, kind?: 'success' | 'error' | 'info') => void
}) {
  const [ports, setPorts] = useState<ListeningPort[] | null>(null)
  const [filter, setFilter] = useState<Filter>('all')
  const [query, setQuery] = useState('')
  const [refreshing, setRefreshing] = useState(false)
  const [stopping, setStopping] = useState<string | null>(null)
  const [hovered, setHovered] = useState<string | null>(null)
  const signature = useRef('')

  const load = useCallback(async (manual = false) => {
    if (manual) setRefreshing(true)
    try {
      const next = await api.listListeningPorts()
      const nextSignature = JSON.stringify(next)
      if (nextSignature !== signature.current) {
        signature.current = nextSignature
        setPorts(next)
      }
    } catch (error) {
      if (manual) reportError(error)
      setPorts(current => current ?? [])
    } finally {
      if (manual) setRefreshing(false)
    }
  }, [])

  useEffect(() => {
    void load()
    const interval = window.setInterval(() => {
      if (!document.hidden) void load()
    }, REFRESH_MS)
    return () => window.clearInterval(interval)
  }, [load])

  const counts = useMemo(() => {
    const result = { all: 0, mine: 0, conflicts: 0, system: 0 }
    for (const row of ports ?? []) {
      result.all++
      const kind = classifyPort(row)
      if (kind === 'conflict') result.conflicts++
      else if (kind === 'mine') result.mine++
      else result.system++
    }
    return result
  }, [ports])

  const visible = useMemo(() => {
    const needle = query.trim().toLowerCase()
    return (ports ?? []).filter(row => {
      const kind = classifyPort(row)
      if (filter === 'mine' && !row.projectId) return false
      if (filter === 'conflicts' && kind !== 'conflict') return false
      if (filter === 'system' && row.projectId) return false
      if (!needle) return true
      return [String(row.port), row.command, row.projectName ?? '', row.cwd ?? '', String(row.pid)]
        .join(' ')
        .toLowerCase()
        .includes(needle)
    })
  }, [ports, filter, query])

  const stop = async (row: ListeningPort) => {
    if (!row.projectId) return
    setStopping(row.projectId)
    try {
      await api.stopProject(row.projectId)
      onNotify(`«${row.projectName}» detenido: el puerto :${row.port} queda libre.`)
      await load()
    } catch (error) {
      reportError(error)
    } finally {
      setStopping(null)
    }
  }

  const open = (port: number) => void api.openExternalUrl(`http://localhost:${port}`).catch(reportError)
  const key = (row: ListeningPort) => `${row.port}:${row.pid}`

  return (
    <>
      <div className="dashboard-title">
        <div>
          <p className="eyebrow">TIEMPO REAL</p>
          <h1>Radar de puertos</h1>
          <p>Quién escucha en cada puerto de tu Mac, de qué proyecto es y a quién le está pisando el sitio.</p>
        </div>
        <button className="secondary" onClick={() => void load(true)} disabled={refreshing}>
          <RefreshCw size={15} className={refreshing ? 'spin' : ''} /> Actualizar
        </button>
      </div>

      {ports === null ? (
        <LoadingInline />
      ) : (
        <>
          <section className="port-spectrum" aria-label="Espectro de puertos en escucha">
            <div className="port-spectrum-head">
              <span>
                <Radar size={13} /> Espectro TCP
              </span>
              <span className="port-spectrum-legend">
                <i className="mine" /> Tus proyectos <i className="conflict" /> Conflicto <i className="system" /> Sistema y otros
              </span>
            </div>
            <div className="port-spectrum-track">
              <div className="port-spectrum-sweep" aria-hidden="true" />
              {LANDMARKS.map(mark => (
                <span key={mark} className="port-spectrum-mark" style={{ left: `${spectrumPosition(mark) * 100}%` }}>
                  {mark}
                </span>
              ))}
              {ports.map(row => (
                <button
                  key={key(row)}
                  type="button"
                  className={`port-blip ${classifyPort(row)} ${hovered === key(row) ? 'hot' : ''}`}
                  style={{ left: `${spectrumPosition(row.port) * 100}%` }}
                  title={`:${row.port} · ${row.projectName ?? row.command}`}
                  aria-label={`Puerto ${row.port}, ${row.projectName ?? row.command}`}
                  onMouseEnter={() => setHovered(key(row))}
                  onMouseLeave={() => setHovered(null)}
                  onClick={() => {
                    setFilter('all')
                    setQuery(String(row.port))
                  }}
                />
              ))}
            </div>
          </section>

          <div className="section-title port-toolbar">
            <div className="filter-group">
              {(
                [
                  ['all', 'Todos'],
                  ['mine', 'Tus proyectos'],
                  ['conflicts', 'Conflictos'],
                  ['system', 'Sistema y otros'],
                ] as const
              ).map(([id, label]) => (
                <button key={id} className={filter === id ? 'active' : ''} onClick={() => setFilter(id)}>
                  {label} ({counts[id]})
                </button>
              ))}
            </div>
            <div className="search port-search">
              <Search size={15} />
              <input
                value={query}
                onChange={event => setQuery(event.target.value)}
                placeholder="Puerto, proceso o proyecto…"
                aria-label="Filtrar puertos"
              />
            </div>
          </div>

          {visible.length ? (
            <div className="port-table" role="table">
              <div className="port-row port-head" role="row">
                <span>Puerto</span>
                <span>Proceso</span>
                <span>Pertenece a</span>
                <span>Directorio</span>
                <span />
              </div>
              {visible.map(row => {
                const kind = classifyPort(row)
                return (
                  <div
                    key={key(row)}
                    role="row"
                    className={`port-row ${kind} ${hovered === key(row) ? 'hot' : ''}`}
                    onMouseEnter={() => setHovered(key(row))}
                    onMouseLeave={() => setHovered(null)}
                  >
                    <span className="port-number">:{row.port}</span>
                    <span className="port-process">
                      <strong>{row.command}</strong>
                      <small>PID {row.pid}</small>
                    </span>
                    <span className="port-owner">
                      {row.projectId ? (
                        <button type="button" className="port-owner-link" onClick={() => onOpenProject(row.projectId as string)}>
                          <FolderOpen size={13} /> {row.projectName}
                          {row.managed && <em title="Lanzado desde el panel">panel</em>}
                        </button>
                      ) : (
                        <span className="port-owner-none">Proceso externo</span>
                      )}
                      {row.blockedProjects.length > 0 && (
                        <span className="port-conflict" title="Un proceso ajeno ocupa el puerto que estos proyectos declaran">
                          <ShieldAlert size={12} /> Ocupa el puerto de «{row.blockedProjects.join('», «')}»
                        </span>
                      )}
                    </span>
                    <code className="port-cwd" title={row.cwd ?? undefined}>
                      {row.cwd ?? '—'}
                    </code>
                    <span className="port-actions">
                      <button className="row-action" title={`Abrir http://localhost:${row.port}`} aria-label={`Abrir el puerto ${row.port} en el navegador`} onClick={() => open(row.port)}>
                        <ArrowUpRight size={15} />
                      </button>
                      {row.managed && row.projectId && (
                        <button
                          className="row-action rose"
                          title="Detener el proceso (lo lanzó el panel)"
                          aria-label={`Detener ${row.projectName}`}
                          disabled={stopping === row.projectId}
                          onClick={() => void stop(row)}
                        >
                          <CircleStop size={15} />
                        </button>
                      )}
                    </span>
                  </div>
                )
              })}
            </div>
          ) : (
            <div className="empty-state">
              <div className="empty-icon">
                <Radar size={26} />
              </div>
              <h3>{ports.length ? 'Ningún puerto coincide' : 'Nada escuchando'}</h3>
              <p>
                {ports.length
                  ? 'Prueba con otro filtro o limpia la búsqueda.'
                  : 'No hay ningún proceso con un puerto TCP abierto ahora mismo.'}
              </p>
            </div>
          )}
        </>
      )}
    </>
  )
}
