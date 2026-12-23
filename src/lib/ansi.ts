/**
 * Códigos de color de terminal. Los servidores colorean su salida y aquí se
 * veía «[32m➜[39m» en crudo.
 */
export interface AnsiSpan {
  text: string
  className?: string
}

const ESC = '\x1b'
// CSI («ESC [ … letra»), OSC («ESC ] … BEL») y escapes sueltos de un carácter.
const SEQUENCE = /\x1b(?:\[([0-9;?]*)([ -/]*[@-~])|\][^\x07\x1b]*(?:\x07|\x1b\\)?|[@-Z\\^_=>])/g
const COLORS = ['black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white']

export function stripAnsi(line: string): string {
  return line.includes(ESC) ? line.replace(SEQUENCE, '') : line
}

export function parseAnsi(line: string): AnsiSpan[] {
  if (!line.includes(ESC)) return [{ text: line }]
  const spans: AnsiSpan[] = []
  let color = ''
  let bold = false
  let dim = false
  let from = 0
  const emit = (text: string) => {
    if (!text) return
    const className = [color && `ansi-${color}`, bold && 'ansi-bold', dim && 'ansi-dim'].filter(Boolean).join(' ')
    spans.push(className ? { text, className } : { text })
  }
  for (const match of line.matchAll(SEQUENCE)) {
    emit(line.slice(from, match.index))
    from = match.index + match[0].length
    if (match[2] !== 'm') continue
    const codes = (match[1] || '0').split(';').map(Number)
    for (let i = 0; i < codes.length; i++) {
      const code = codes[i]
      if (code === 0) {
        color = ''
        bold = dim = false
      } else if (code === 1) bold = true
      else if (code === 2) dim = true
      else if (code === 22) bold = dim = false
      else if (code === 39) color = ''
      else if (code >= 30 && code <= 37) color = COLORS[code - 30]
      else if (code >= 90 && code <= 97) color = COLORS[code - 90]
      // Colores de 256 y de 24 bits: se saltan sus argumentos, o se leerían
      // como si fueran otros códigos.
      else if (code === 38 || code === 48) i += codes[i + 1] === 5 ? 2 : codes[i + 1] === 2 ? 4 : 0
    }
  }
  emit(line.slice(from))
  return spans
}

const URL_PATTERN = /https?:\/\/[^\s"'<>()[\]{}]+[^\s"'<>()[\]{}.,;:]/g

export interface LinePart {
  text: string
  url?: string
}

export function splitUrls(text: string): LinePart[] {
  if (!text.includes('http')) return [{ text }]
  const parts: LinePart[] = []
  let from = 0
  for (const match of text.matchAll(URL_PATTERN)) {
    if (match.index > from) parts.push({ text: text.slice(from, match.index) })
    parts.push({ text: match[0], url: match[0] })
    from = match.index + match[0].length
  }
  if (from < text.length) parts.push({ text: text.slice(from) })
  return parts
}

const PROBLEM = /\b(error|errors|exception|traceback|fatal|panic|panicked|failed|unhandled|EADDRINUSE|ECONNREFUSED)\b/i
/** «0 errors» y «sin errores» son buenas noticias. */
const NOT_A_PROBLEM = /\b(0|no|sin)\s+(errors?|errores|failed)\b/i

export function looksLikeProblem(line: string): boolean {
  const text = stripAnsi(line)
  return PROBLEM.test(text) && !NOT_A_PROBLEM.test(text)
}
