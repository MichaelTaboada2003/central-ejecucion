import { beforeEach, describe, expect, it } from 'vitest'
import { METRICS_HISTORY, getMetrics, pushMetrics, resetMetrics } from '../metricsStore'

const muestra = (cpu: number, startedAt = 1) => [{ projectId: 'a', cpu, memoryBytes: 10, processes: 1, startedAt }]

describe('metricsStore', () => {
  beforeEach(() => resetMetrics())

  it('acota la historia y conserva lo último', () => {
    for (let i = 0; i < METRICS_HISTORY + 5; i++) pushMetrics(muestra(i))
    expect(getMetrics('a')?.cpu).toHaveLength(METRICS_HISTORY)
    expect(getMetrics('a')?.cpu.slice(-1)[0]).toBe(METRICS_HISTORY + 4)
  })
  it('un reinicio empieza otra historia', () => {
    pushMetrics(muestra(50, 1))
    pushMetrics(muestra(2, 2))
    expect(getMetrics('a')?.cpu).toEqual([2])
  })
  it('lo que deja de ejecutarse desaparece', () => {
    pushMetrics(muestra(1))
    pushMetrics([])
    expect(getMetrics('a')).toBeUndefined()
  })
})
