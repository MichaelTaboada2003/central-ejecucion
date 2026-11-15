import { X } from 'lucide-react'
import { ReactNode, useEffect, useRef } from 'react'

export function Modal({
  title,
  children,
  onClose,
}: {
  title: string
  children: ReactNode
  onClose: () => void
}) {
  const closeRef = useRef(onClose)
  closeRef.current = onClose
  const dialogRef = useRef<HTMLElement>(null)

  // Ningún modal se cerraba con Escape salvo la paleta, que lo resolvía por su
  // cuenta. Además, al cerrar, el foco se quedaba en el vacío: se devuelve al
  // elemento que abrió el modal para no perder el sitio con el teclado.
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null
    if (dialogRef.current && !dialogRef.current.contains(document.activeElement)) {
      dialogRef.current.focus()
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      event.preventDefault()
      closeRef.current()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      if (previous?.isConnected) previous.focus()
    }
  }, [])

  return (
    <div className="modal-backdrop" role="presentation" onMouseDown={onClose}>
      <section
        className="modal"
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby="modal-title"
        onMouseDown={event => event.stopPropagation()}
      >
        <div className="modal-header">
          <h2 id="modal-title">{title}</h2>
          <button className="icon-button" onClick={onClose} aria-label="Cerrar">
            <X size={17} />
          </button>
        </div>
        {children}
      </section>
    </div>
  )
}

/** Para un script, «detenido» no dice nada: lo que importa es cómo terminó la
 *  última vez. */
