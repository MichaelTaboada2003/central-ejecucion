import { Modal } from '../../components/Modal'

const GROUPS: Array<[string, Array<[string[], string]>]> = [
  ['En cualquier sitio', [
    [['⌘', 'K'], 'Buscar proyectos y acciones'],
    [['⌘', 'N'], 'Registrar un proyecto'],
    [['⌘', 'F'], 'Buscar en la lista, o en la salida del proceso'],
    [['⌘', 'R'], 'Reescanear lo que tienes delante'],
    [['⌘', ','], 'Ajustes'],
    [['⌘', '/'], 'Esta ayuda'],
  ]],
  ['Vistas', [
    [['⌘', '1'], 'Panel local'],
    [['⌘', '2'], 'GitHub'],
    [['⌘', '3'], 'Radar de puertos'],
    [['⌘', '4'], 'Bóveda de entorno'],
  ]],
  ['En la lista de proyectos', [
    [['↑', '↓'], 'Moverse entre proyectos'],
    [['↵'], 'Abrir el proyecto'],
    [['S'], 'Iniciar o detener'],
    [['P'], 'Fijar o desfijar'],
  ]],
  ['Dentro de un proyecto', [
    [['⌘', '↵'], 'Iniciar o detener'],
    [['esc'], 'Volver al panel'],
  ]],
]

export function ShortcutsModal({ onClose }: { onClose: () => void }) {
  return (
    <Modal title="Atajos de teclado" onClose={onClose}>
      <div className="shortcuts">
        {GROUPS.map(([title, rows]) => (
          <section key={title}>
            <h3>{title}</h3>
            <dl>
              {rows.map(([keys, label]) => (
                <div key={label}>
                  <dt>{label}</dt>
                  <dd>{keys.map(key => <kbd key={key}>{key}</kbd>)}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Modal>
  )
}
