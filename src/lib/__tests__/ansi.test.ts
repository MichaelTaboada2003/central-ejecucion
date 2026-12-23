import { describe, expect, it } from 'vitest'
import { looksLikeProblem, parseAnsi, splitUrls, stripAnsi } from '../ansi'

const E = '\x1b'

describe('códigos de terminal', () => {
  it('convierte colores y negrita en tramos', () => {
    expect(parseAnsi(`${E}[1;32m➜${E}[0m listo`)).toEqual([{ text: '➜', className: 'ansi-green ansi-bold' }, { text: ' listo' }])
  })
  it('un color de 24 bits no se confunde con otros códigos', () => {
    expect(parseAnsi(`${E}[38;2;31;1;2mhola${E}[39m`)).toEqual([{ text: 'hola' }])
  })
  it('quita movimientos de cursor y títulos de ventana', () => {
    expect(stripAnsi(`${E}[2K${E}[1Ga${E}]0;título\x07b`)).toBe('ab')
  })
})

describe('splitUrls', () => {
  it('separa la dirección de la puntuación que la sigue', () => {
    expect(splitUrls('en http://localhost:5173/ y (https://a.dev/x).')).toEqual([
      { text: 'en ' },
      { text: 'http://localhost:5173/', url: 'http://localhost:5173/' },
      { text: ' y (' },
      { text: 'https://a.dev/x', url: 'https://a.dev/x' },
      { text: ').' },
    ])
  })
})

describe('looksLikeProblem', () => {
  it('distingue un error de su ausencia', () => {
    expect(looksLikeProblem(`${E}[31mError${E}[0m: listen EADDRINUSE :::3000`)).toBe(true)
    expect(looksLikeProblem('Found 0 errors. Watching for file changes.')).toBe(false)
    expect(looksLikeProblem('GET /mirrors 200')).toBe(false)
  })
})
