import { CircleStop, LoaderCircle, RotateCcw } from 'lucide-react'
import { useEffect, useState } from 'react'
import { api } from '../../api'
import { Modal } from '../../components/Modal'
import type { ExternalServer, Project } from '../../types'

/** Lo que no arrancó el panel puede estar usándolo alguien más: antes de
 *  cerrarlo se enseña qué es. */
export function StopExternalModal({
  project,
  restart,
  busy,
  onClose,
  onConfirm,
}: {
  project: Project
  restart: boolean
  busy: boolean
  onClose: () => void
  onConfirm: () => void
}) {
  const [servers, setServers] = useState<ExternalServer[]>([])
  useEffect(() => {
    let cancelled = false
    void api
      .listExternalServers(project.id)
      .then(found => {
        if (!cancelled) setServers(found)
      })
      // Sin el detalle se puede confirmar igual: el puerto ya se conoce.
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [project.id])

  return (
    <Modal title={`${restart ? 'Reiniciar' : 'Detener'} ${project.name}`} onClose={onClose}>
      <p>
        Se inició fuera del panel, por ejemplo desde una terminal u otra herramienta. Se cerrará allí también
        {restart ? ' y volverá a arrancar desde aquí.' : '.'}
      </p>
      {servers.length > 0 && (
        <ul className="external-servers">
          {servers.map(server => (
            <li key={`${server.port}:${server.pid}`}>
              <strong>:{server.port}</strong> {server.command} · PID {server.pid}
            </li>
          ))}
        </ul>
      )}
      <div className="modal-actions">
        <button className="secondary" onClick={onClose}>
          Cancelar
        </button>
        <button className={restart ? 'primary' : 'danger'} disabled={busy} onClick={onConfirm}>
          {busy ? <LoaderCircle className="spin" size={16} /> : restart ? <RotateCcw size={16} /> : <CircleStop size={16} />}
          {restart ? 'Reiniciar aquí' : 'Detener'}
        </button>
      </div>
    </Modal>
  )
}
