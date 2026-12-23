import { describe, expect, it } from 'vitest'
import { proyecto } from '../../test/fixtures'
import { rankProjects } from '../projects'

const lista = [
  proyecto({ id: '1', name: 'panel-radar', path: '/x/panel-radar', canonicalPath: '/x/panel-radar' }),
  proyecto({ id: '2', name: 'central-ejecucion', path: '/x/central-ejecucion', canonicalPath: '/x/central-ejecucion' }),
  proyecto({ id: '3', name: 'radar', path: '/x/radar', canonicalPath: '/x/radar' }),
]
const nombres = (query: string) => rankProjects(lista, query).map(project => project.name)

describe('rankProjects', () => {
  it('pone delante el nombre que empieza por lo escrito', () => {
    expect(nombres('radar')).toEqual(['radar', 'panel-radar'])
  })
  it('entiende abreviaturas', () => {
    expect(nombres('cej')).toEqual(['central-ejecucion'])
  })
  it('exige todas las palabras', () => {
    expect(nombres('radar inexistente')).toEqual([])
  })
})
