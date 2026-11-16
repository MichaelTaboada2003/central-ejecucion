import { describe, expect, it } from 'vitest'
import { sortProjects } from '../projects'
import { shortPath, stackIdentity } from '../stack'
import { proyecto } from '../../test/fixtures'

describe('stackIdentity', () => {
  it('prefiere la tecnología más específica de la pila', () => {
    const tauri = stackIdentity({ name: 'x', projectType: 'Tauri Desktop App', frameworks: ['React', 'Vite', 'Tauri', 'Rust'] })
    expect(tauri.label).toBe('Tauri')
    expect(stackIdentity({ name: 'x', projectType: 'Python', frameworks: ['Python', 'Django'] }).label).toBe('Django')
  })

  it('sin tecnología reconocida usa las iniciales del nombre y ningún color', () => {
    expect(stackIdentity({ name: 'gestor-prestamos', projectType: 'Desconocido', frameworks: [] })).toMatchObject({
      glyph: 'Gp',
      color: null,
    })
    expect(stackIdentity({ name: 'shainy', projectType: '', frameworks: [] }).glyph).toBe('Sh')
  })
})

describe('shortPath', () => {
  it('abrevia la carpeta personal y deja intacto lo demás', () => {
    expect(shortPath('/Users/ana/Desktop/app')).toBe('~/Desktop/app')
    expect(shortPath('/home/ana')).toBe('~')
    expect(shortPath('/opt/homebrew/var')).toBe('/opt/homebrew/var')
    expect(shortPath('/Users')).toBe('/Users')
  })
})

describe('sortProjects', () => {
  const lista = [
    proyecto({ id: 'a', name: 'beta', status: 'stopped', port: 3000, diskSizeBytes: 10 }),
    proyecto({ id: 'b', name: 'Alfa', status: 'running', port: null, diskSizeBytes: 300 }),
    proyecto({ id: 'c', name: 'gamma', status: 'error', port: 80, diskSizeBytes: 20 }),
  ]
  const ids = (sort: Parameters<typeof sortProjects>[1]) => sortProjects(lista, sort).map(p => p.id)

  it('sin criterio devuelve la misma lista', () => {
    expect(sortProjects(lista, null)).toBe(lista)
  })

  it('ordena por nombre sin distinguir mayúsculas y por disco', () => {
    expect(ids({ key: 'name', dir: 'asc' })).toEqual(['b', 'a', 'c'])
    expect(ids({ key: 'disk', dir: 'desc' })).toEqual(['b', 'c', 'a'])
  })

  it('por estado pone primero lo que está en marcha', () => {
    expect(ids({ key: 'status', dir: 'asc' })).toEqual(['b', 'c', 'a'])
  })

  it('los proyectos sin puerto quedan al final en ambos sentidos', () => {
    expect(ids({ key: 'port', dir: 'asc' })).toEqual(['c', 'a', 'b'])
    expect(ids({ key: 'port', dir: 'desc' })).toEqual(['a', 'c', 'b'])
  })
})
