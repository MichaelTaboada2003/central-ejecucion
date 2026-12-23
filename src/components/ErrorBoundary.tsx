import { Component, type ErrorInfo, type ReactNode } from 'react'

/** Un fallo al pintar una vista dejaba la ventana entera en blanco. Aquí se
 *  queda en esa vista, y `resetKey` la recupera al navegar a otra. */
export class ErrorBoundary extends Component<{ children: ReactNode; resetKey?: string }, { error: Error | null }> {
  state = { error: null as Error | null }

  static getDerivedStateFromError(error: Error) {
    return { error }
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('Fallo al pintar la vista', error, info.componentStack)
  }

  componentDidUpdate(previous: { resetKey?: string }) {
    if (this.state.error && previous.resetKey !== this.props.resetKey) this.setState({ error: null })
  }

  render() {
    if (!this.state.error) return this.props.children
    return (
      <div className="view-error" role="alert">
        <h2>Esta vista no se pudo mostrar</h2>
        <p>Tus proyectos y servidores siguen como estaban.</p>
        <code>{this.state.error.message}</code>
        <button className="secondary" onClick={() => this.setState({ error: null })}>
          Volver a intentarlo
        </button>
      </div>
    )
  }
}
