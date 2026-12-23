import { ArrowDownToLine, Copy, Search, Terminal, Trash2, WrapText, X } from 'lucide-react'
import { memo, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react'
import { MetricChart } from '../../../components/MetricChart'
import { Meta } from '../../../components/Primitives'
import { TerminalLine } from '../../../components/TerminalLine'
import { stripAnsi } from '../../../lib/ansi'
import { copyText } from '../../../lib/clipboard'
import { formatBytes, formatDate } from '../../../lib/format'
import type { TerminalEntry } from '../../../lib/logs'
import { METRICS_HISTORY, useProjectMetrics } from '../../../lib/metricsStore'
import type { ProcessInfo, Project } from '../../../types'

type LineFilter = 'all' | 'problems' | 'stderr'

/** Líneas por bloque. Cada bloque se salta el maquetado y el pintado mientras
 *  está fuera de la vista, y al llegar salida nueva solo cambia el último. */
const CHUNK_SIZE = 100

interface Chunk {
  id: number
  lines: TerminalEntry[]
}

function toChunks(entries: TerminalEntry[]): Chunk[] {
  const chunks: Chunk[] = []
  for (const entry of entries) {
    const id = Math.floor(entry.seq / CHUNK_SIZE)
    const last = chunks[chunks.length - 1]
    if (last?.id === id) last.lines.push(entry)
    else chunks.push({ id, lines: [entry] })
  }
  return chunks
}

const LogChunk = memo(
  function LogChunk({ lines, query }: { lines: TerminalEntry[]; query: string }) {
    return (
      <div className="log-chunk" style={{ containIntrinsicSize: `auto ${lines.length * 20}px` }}>
        {lines.map(entry => (
          <TerminalLine key={entry.seq} entry={entry} query={query} />
        ))}
      </div>
    )
  },
  (before, after) =>
    before.query === after.query &&
    before.lines.length === after.lines.length &&
    before.lines[0].seq === after.lines[0].seq &&
    before.lines[before.lines.length - 1].seq === after.lines[after.lines.length - 1].seq
)

function Metrics({ projectId }: { projectId: string }) {
  const metrics = useProjectMetrics(projectId)
  if (!metrics) return <p className="empty-inline">Midiendo consumo…</p>
  return (
    <div className="metric-pair">
      <MetricChart title="CPU" values={metrics.cpu} slots={METRICS_HISTORY} ceiling={25} secondsPerSample={2} format={value => `${value.toFixed(value < 10 ? 1 : 0)} %`} />
      <MetricChart title="Memoria" values={metrics.memory} slots={METRICS_HISTORY} ceiling={64 * 1024 * 1024} secondsPerSample={2} format={formatBytes} />
    </div>
  )
}

export function ProcessesTab({
  project,
  logs,
  onClearLogs,
  process,
  onNotify,
}: {
  project: Project
  logs: TerminalEntry[]
  onClearLogs: () => void
  process: ProcessInfo | null
  onNotify: (text: string, kind: 'success' | 'error' | 'info') => void
}) {
  const [filter, setFilter] = useState<LineFilter>('all')
  const [search, setSearch] = useState('')
  const [wrap, setWrap] = useState(true)
  const [following, setFollowing] = useState(true)
  const bodyRef = useRef<HTMLDivElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  // Buscar entre miles de líneas no debe frenar lo que se está escribiendo.
  const query = useDeferredValue(search.trim().toLowerCase())

  const problems = useMemo(() => logs.reduce((count, line) => count + (line.problem ? 1 : 0), 0), [logs])
  const visible = useMemo(() => {
    if (filter === 'all' && !query) return logs
    return logs.filter(
      line =>
        (filter === 'all' || (filter === 'problems' ? line.problem : line.stream === 'stderr')) &&
        (!query || stripAnsi(line.line).toLowerCase().includes(query))
    )
  }, [logs, filter, query])
  const chunks = useMemo(() => toChunks(visible), [visible])

  const scrollToEnd = () => {
    const body = bodyRef.current
    if (body) body.scrollTop = body.scrollHeight
  }

  useEffect(() => {
    if (following) scrollToEnd()
  }, [visible, following])

  // Con la consola delante, ⌘F busca en ella y no en la lista de proyectos.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== 'f') return
      event.preventDefault()
      event.stopImmediatePropagation()
      searchRef.current?.focus()
      searchRef.current?.select()
    }
    window.addEventListener('keydown', onKeyDown, true)
    return () => window.removeEventListener('keydown', onKeyDown, true)
  }, [])

  const copyVisible = () => {
    void copyText(visible.map(line => stripAnsi(line.line)).join('\n'))
    onNotify(`${visible.length} ${visible.length === 1 ? 'línea copiada' : 'líneas copiadas'} al portapapeles`, 'success')
  }

  const filters: Array<[LineFilter, string]> = [
    ['all', 'Todo'],
    ['problems', problems ? `Errores (${problems})` : 'Errores'],
    ['stderr', 'stderr'],
  ]

  return (
    <div className="process-layout">
      {process && (
        <section className="card process-card" aria-label="Proceso en marcha">
          <div className="process-data">
            <Meta label="PID" value={String(process.pid)} />
            <Meta label="Hora de inicio" value={formatDate(process.startedAt)} />
            <Meta label="Comando en ejecución" value={process.command} />
          </div>
          <Metrics projectId={project.id} />
        </section>
      )}

      <section className="terminal-log" aria-label="Salida del proceso">
        <div className="terminal-header">
          <div className="terminal-title">
            <Terminal size={14} />
            <span>Salida</span>
            {logs.length > 0 && <small>{visible.length === logs.length ? logs.length : `${visible.length} de ${logs.length}`} líneas</small>}
          </div>
          <div className="terminal-actions">
            <label className="terminal-search">
              <Search size={12} />
              <input
                ref={searchRef}
                value={search}
                onChange={event => setSearch(event.target.value)}
                onKeyDown={event => {
                  if (event.key !== 'Escape') return
                  event.preventDefault()
                  event.stopPropagation()
                  setSearch('')
                  event.currentTarget.blur()
                }}
                placeholder="Buscar en la salida"
                aria-label="Buscar en la salida"
              />
              {search ? (
                <button type="button" onClick={() => setSearch('')} aria-label="Limpiar búsqueda en la salida">
                  <X size={12} />
                </button>
              ) : (
                <kbd>⌘F</kbd>
              )}
            </label>
            <div className="terminal-stream-filters">
              {filters.map(([id, label]) => (
                <button
                  key={id}
                  className={`${filter === id ? 'active' : ''}${id === 'problems' && problems ? ' has-problems' : ''}`}
                  aria-pressed={filter === id}
                  onClick={() => setFilter(id)}
                >
                  {label}
                </button>
              ))}
            </div>
            <button className={`icon-button ${wrap ? 'on' : ''}`} title="Ajustar líneas largas" aria-pressed={wrap} onClick={() => setWrap(value => !value)}>
              <WrapText size={13} />
            </button>
            <button className="icon-button" title="Copiar lo que se ve" disabled={!visible.length} onClick={copyVisible}>
              <Copy size={13} />
            </button>
            <button className="icon-button" title="Limpiar vista de logs" disabled={!logs.length} onClick={onClearLogs}>
              <Trash2 size={13} />
            </button>
          </div>
        </div>

        <div
          className={`terminal-body ${wrap ? '' : 'no-wrap'}`}
          ref={bodyRef}
          tabIndex={0}
          onScroll={event => {
            const body = event.currentTarget
            setFollowing(body.scrollHeight - body.scrollTop - body.clientHeight < 48)
          }}
        >
          {chunks.length ? (
            chunks.map(chunk => <LogChunk key={chunk.id} lines={chunk.lines} query={query} />)
          ) : (
            <p className="muted-log">
              {logs.length
                ? 'Ninguna línea coincide con el filtro.'
                : project.status === 'running'
                  ? 'Esperando salida. Si el proceso se lanzó fuera del panel, su salida no llega aquí.'
                  : 'Inicia el servidor o un script para ver aquí su salida en tiempo real.'}
            </p>
          )}
        </div>
        {!following && chunks.length > 0 && (
          <button
            type="button"
            className="terminal-follow"
            onClick={() => {
              setFollowing(true)
              scrollToEnd()
            }}
          >
            <ArrowDownToLine size={12} /> Ir al final
          </button>
        )}
      </section>
    </div>
  )
}
