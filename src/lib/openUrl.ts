import { api } from '../api'
import { reportError } from '../hooks/useNotices'

/** Abre una dirección en el navegador del sistema y avisa si no se puede. */
export async function openUrl(url: string): Promise<void> {
  try {
    await api.openExternalUrl(url)
  } catch (error) {
    reportError(error)
  }
}
