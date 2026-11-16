/**
 * Identidad visual de un proyecto a partir de su pila.
 *
 * Todas las filas del panel llevaban el mismo icono de terminal, así que el
 * icono no distinguía nada: para encontrar un proyecto había que leer los
 * nombres uno a uno. Con una sigla y un color por tecnología, la lista se
 * recorre de un vistazo.
 */
import type { Project } from '../types'

export interface StackIdentity {
  /** Una o dos letras que caben en el avatar. */
  glyph: string
  /** Color de la tecnología, o `null` si no se reconoce ninguna. */
  color: string | null
  /** Tecnología reconocida, para el `title`. */
  label: string
}

/** De más específico a más general: un proyecto Tauri también es React y Rust. */
const RULES: ReadonlyArray<readonly [match: RegExp, glyph: string, color: string, label: string]> = [
  [/tauri/, 'Ta', '#fbbf24', 'Tauri'],
  [/electron/, 'El', '#9feaf9', 'Electron'],
  [/flutter|dart/, 'Fl', '#54c5f8', 'Flutter'],
  [/next/, 'Nx', '#e2e8f0', 'Next.js'],
  [/astro/, 'As', '#fb7185', 'Astro'],
  [/nuxt|vue/, 'Vu', '#42d392', 'Vue'],
  [/svelte/, 'Sv', '#ff7a45', 'Svelte'],
  [/angular/, 'Ng', '#f87171', 'Angular'],
  [/django/, 'Dj', '#4ade80', 'Django'],
  [/fastapi/, 'Fa', '#2dd4bf', 'FastAPI'],
  [/flask/, 'Fk', '#cbd5e1', 'Flask'],
  [/streamlit/, 'St', '#ff6b6b', 'Streamlit'],
  [/jupyter|notebook/, 'Jp', '#fb923c', 'Jupyter'],
  [/react/, 'Re', '#38bdf8', 'React'],
  [/rust|cargo/, 'Rs', '#fb923c', 'Rust'],
  [/\bgo\b|golang/, 'Go', '#22d3ee', 'Go'],
  [/python|pandas/, 'Py', '#facc15', 'Python'],
  [/vite/, 'Vi', '#a78bfa', 'Vite'],
  [/node|express|typescript|javascript/, 'No', '#84cc16', 'Node.js'],
  [/docker/, 'Dk', '#60a5fa', 'Docker'],
]

function initials(name: string): string {
  const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean)
  if (!words.length) return '·'
  const letters = words.length > 1 ? words[0][0] + words[1][0] : words[0].slice(0, 2)
  return letters[0].toUpperCase() + letters.slice(1).toLowerCase()
}

export function stackIdentity(project: Pick<Project, 'name' | 'projectType' | 'frameworks'>): StackIdentity {
  const haystack = [...(project.frameworks ?? []), project.projectType ?? ''].join(' ').toLowerCase()
  for (const [match, glyph, color, label] of RULES) {
    if (match.test(haystack)) return { glyph, color, label }
  }
  return { glyph: initials(project.name), color: null, label: project.projectType || 'Proyecto' }
}

/**
 * Ruta con la carpeta personal abreviada. `/Users/ana/Desktop/x` ocupaba media
 * columna con un prefijo idéntico en todas las filas y se cortaba justo antes
 * de la parte que las distingue.
 */
export function shortPath(path: string): string {
  return path.replace(/^(\/Users|\/home)\/[^/]+(?=\/|$)/, '~').replace(/^[A-Za-z]:\\Users\\[^\\]+(?=\\|$)/, '~')
}
