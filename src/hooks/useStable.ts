import { useCallback, useRef } from 'react'

/** Función de identidad fija que siempre ejecuta la versión más reciente. Es lo
 *  que permite memoizar filas sin arrastrar listas de dependencias. */
export function useStable<Args extends unknown[], Result>(callback: (...args: Args) => Result): (...args: Args) => Result {
  const latest = useRef(callback)
  latest.current = callback
  return useCallback((...args: Args) => latest.current(...args), [])
}
