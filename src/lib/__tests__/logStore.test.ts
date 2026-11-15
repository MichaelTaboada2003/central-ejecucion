import { beforeEach, describe, expect, it, vi } from 'vitest'
import { clearProjectLogs, getProjectLogs, pushLogEntries, resetLogStore, seedProjectLogs } from '../logStore'
import { LOG_BUFFER_LIMIT } from '../logs'
import type { LogEntry } from '../../types'

const entry = (projectId: string, line: string): LogEntry => ({
  projectId,
  stream: 'stdout',
  line,
  timestamp: '2026-01-01T00:00:00Z',
})

describe('logStore', () => {
  beforeEach(() => resetLogStore())

  it('reparte un lote mezclado entre los búferes de cada proyecto', () => {
    pushLogEntries([entry('a', 'uno'), entry('b', 'dos'), entry('a', 'tres')])
    expect(getProjectLogs('a').map(l => l.line)).toEqual(['uno', 'tres'])
    expect(getProjectLogs('b').map(l => l.line)).toEqual(['dos'])
  })

  it('conserva los logs de un proyecto aunque lleguen los de otro', () => {
    pushLogEntries([entry('a', 'servidor arriba')])
    pushLogEntries([entry('b', 'otra cosa')])
    expect(getProjectLogs('a')).toHaveLength(1)
  })

  it('devuelve la misma referencia mientras no cambie nada', () => {
    pushLogEntries([entry('a', 'x')])
    expect(getProjectLogs('a')).toBe(getProjectLogs('a'))
    expect(getProjectLogs('vacio')).toBe(getProjectLogs('otro-vacio'))
  })

  it('acota cada búfer por separado', () => {
    pushLogEntries(Array.from({ length: LOG_BUFFER_LIMIT + 20 }, (_, i) => entry('a', String(i))))
    expect(getProjectLogs('a')).toHaveLength(LOG_BUFFER_LIMIT)
    expect(getProjectLogs('a')[0].line).toBe('20')
  })

  it('limpiar afecta solo al proyecto indicado', () => {
    pushLogEntries([entry('a', 'x'), entry('b', 'y')])
    clearProjectLogs('a')
    expect(getProjectLogs('a')).toHaveLength(0)
    expect(getProjectLogs('b')).toHaveLength(1)
  })

  it('sembrar no pisa un búfer que ya tiene salida real', () => {
    pushLogEntries([entry('a', 'real')])
    seedProjectLogs('a', [entry('a', 'demo')])
    expect(getProjectLogs('a').map(l => l.line)).toEqual(['real'])
  })
})

describe('radar de puertos', () => {
  it('clasifica y coloca los puertos en el espectro', async () => {
    vi.resetModules()
    const { classifyPort, spectrumPosition } = await import('../../features/ports/PortRadarView')
    const base = { port: 3000, pid: 1, command: 'node', cwd: null, managed: false }
    expect(classifyPort({ ...base, projectId: 'p', projectName: 'p', blockedProjects: [] })).toBe('mine')
    expect(classifyPort({ ...base, projectId: null, projectName: null, blockedProjects: [] })).toBe('system')
    expect(classifyPort({ ...base, projectId: null, projectName: null, blockedProjects: ['app'] })).toBe('conflict')
    expect(spectrumPosition(1)).toBe(0)
    expect(spectrumPosition(65535)).toBe(1)
    expect(spectrumPosition(3000)).toBeLessThan(spectrumPosition(8000))
  })
})
