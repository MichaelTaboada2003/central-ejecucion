import type { CSSProperties } from 'react'
import { stackIdentity } from '../lib/stack'
import type { Project } from '../types'

/** Sigla y color de la tecnología principal del proyecto. */
export function ProjectAvatar({
  project,
  size = 'md',
}: {
  project: Pick<Project, 'name' | 'projectType' | 'frameworks'>
  size?: 'sm' | 'md' | 'lg'
}) {
  const { glyph, color, label } = stackIdentity(project)
  return (
    <span
      className={`project-avatar ${size}`}
      style={color ? ({ '--avatar-color': color } as CSSProperties) : undefined}
      title={label}
      aria-hidden="true"
    >
      {glyph}
    </span>
  )
}
