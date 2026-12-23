import { useCallback, useEffect, useRef, useState } from 'react'
import { api } from '../api'
import type { GitHubAccountStatus, GitHubRepo } from '../types'

/** Pasado este tiempo la copia guardada se muestra igual, pero se renueva. */
const FRESH_MS = 10 * 60_000
/** Renovar recorre el disco en busca de repositorios: que no compita con el arranque. */
const STARTUP_DELAY_MS = 2_500

/**
 * Cuenta y catálogo de GitHub. Se pinta al instante lo último que se supo y se
 * renueva por detrás. Un fallo aquí no debe romper el panel local: la app
 * funciona entera sin cuenta configurada.
 */
export function useGitHub() {
  const [status, setStatus] = useState<GitHubAccountStatus | null>(null)
  const [repos, setRepos] = useState<GitHubRepo[]>([])
  const [loading, setLoading] = useState(false)
  // Una petición lenta no debe pisar lo que trajo otra posterior.
  const generation = useRef(0)

  const load = useCallback(async () => {
    const current = ++generation.current
    setLoading(true)
    try {
      const next = await api.getGitHubStatus()
      if (current !== generation.current) return
      setStatus(next)
      if (next.authenticated) {
        const list = await api.listGitHubRepos()
        if (current === generation.current) setRepos(list)
      }
    } catch (error) {
      console.warn('No se pudo cargar estado de GitHub:', error)
    } finally {
      if (current === generation.current) setLoading(false)
    }
  }, [])

  useEffect(() => {
    let timer: number | undefined
    let disposed = false
    void api
      .getGitHubCache()
      .catch(() => null)
      .then(cache => {
        if (disposed || generation.current) return
        if (cache) {
          setStatus(cache.status)
          setRepos(cache.repos)
        }
        const age = cache ? Date.now() - Date.parse(cache.savedAt) : Infinity
        if (!(age < FRESH_MS)) {
          timer = window.setTimeout(() => {
            if (!generation.current) void load()
          }, cache ? STARTUP_DELAY_MS : 0)
        }
      })
    return () => {
      disposed = true
      window.clearTimeout(timer)
    }
  }, [load])

  const saveToken = useCallback(async (token: string) => {
    const current = ++generation.current
    const next = await api.saveGitHubToken(token)
    setStatus(next)
    setRepos([])
    if (next.authenticated) {
      const list = await api.listGitHubRepos(token)
      if (current === generation.current) setRepos(list)
    }
    if (current === generation.current) setLoading(false)
  }, [])

  return { status, repos, loading, load, saveToken }
}
