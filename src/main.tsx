import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App'

// Fuera del HTML para no bloquear el primer pintado: sin red, la ventana
// esperaba en blanco a que llegara la tipografía.
const fonts = document.createElement('link')
fonts.rel = 'stylesheet'
fonts.href =
  'https://fonts.googleapis.com/css2?family=Geist+Mono:wght@400;500;600&family=Instrument+Sans:ital,wght@0,400..700;1,400..700&display=swap'
document.head.append(fonts)

createRoot(document.getElementById('root')!).render(
  <StrictMode><App /></StrictMode>,
)
