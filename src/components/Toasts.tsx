import { AlertTriangle, Check, Radio, X } from 'lucide-react'
import type { Notice } from '../hooks/useNotices'

const ICONS = { success: Check, info: Radio, error: AlertTriangle }
const COLORS = { success: 'var(--accent-primary)', info: 'var(--accent-cyan)', error: 'var(--accent-rose)' }

export function Toasts({ notices, onDismiss }: { notices: Notice[]; onDismiss: (id: number) => void }) {
  return (
    <div className="toast-stack" role="status" aria-live="polite">
      {notices.map(notice => {
        const Icon = ICONS[notice.kind]
        return (
          <div key={notice.id} className={`toast ${notice.kind}`}>
            <Icon size={16} color={COLORS[notice.kind]} />
            <span>{notice.text}</span>
            {notice.action && (
              <button
                className="toast-action"
                onClick={() => {
                  notice.action?.run()
                  onDismiss(notice.id)
                }}
              >
                {notice.action.label}
              </button>
            )}
            <button aria-label="Cerrar mensaje" onClick={() => onDismiss(notice.id)}>
              <X size={15} />
            </button>
          </div>
        )
      })}
    </div>
  )
}
