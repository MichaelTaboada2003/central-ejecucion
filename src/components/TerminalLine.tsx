import { memo } from 'react'
import { parseAnsi, splitUrls } from '../lib/ansi'
import { openUrl } from '../lib/openUrl'
import type { TerminalEntry } from '../lib/logs'

const logTimeFormatter = new Intl.DateTimeFormat(undefined, {
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  // Con «PM» la hora no cabía en su columna y cada línea ocupaba dos.
  hourCycle: 'h23',
})
const logTimeCache = new Map<string, string>()

/** `toLocaleTimeString` es costoso y las marcas de tiempo se repiten mucho
 *  dentro de un mismo lote, así que se memoiza el formateo. */
function formatLogTime(timestamp: string): string {
  const cached = logTimeCache.get(timestamp)
  if (cached) return cached
  const formatted = logTimeFormatter.format(new Date(timestamp))
  if (logTimeCache.size > 4000) logTimeCache.clear()
  logTimeCache.set(timestamp, formatted)
  return formatted
}

/** Marca las apariciones de `query` (ya en minúsculas). */
function highlight(text: string, query: string): React.ReactNode {
  if (!query) return text
  const lower = text.toLowerCase()
  const parts: React.ReactNode[] = []
  let from = 0
  for (let at = lower.indexOf(query); at !== -1; at = lower.indexOf(query, from)) {
    if (at > from) parts.push(text.slice(from, at))
    parts.push(<mark key={at}>{text.slice(at, at + query.length)}</mark>)
    from = at + query.length
  }
  if (!parts.length) return text
  parts.push(text.slice(from))
  return parts
}

export const TerminalLine = memo(function TerminalLine({ entry, query = '' }: { entry: TerminalEntry; query?: string }) {
  return (
    <p className={`${entry.stream}${entry.problem ? ' problem' : ''}`}>
      <time>{formatLogTime(entry.timestamp)}</time>
      <span className="terminal-line-content">
        {parseAnsi(entry.line).map((span, index) => (
          <span key={index} className={span.className}>
            {splitUrls(span.text).map((part, position) =>
              part.url ? (
                <button
                  key={position}
                  type="button"
                  className="terminal-link"
                  title={`Abrir ${part.url}`}
                  onClick={() => void openUrl(part.url as string)}
                >
                  {highlight(part.text, query)}
                </button>
              ) : (
                <span key={position}>{highlight(part.text, query)}</span>
              )
            )}
          </span>
        ))}
      </span>
    </p>
  )
})
