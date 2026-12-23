import { useId, useState } from 'react'

const WIDTH = 240

/** Ruta de una serie. El eje parte de cero: una variación mínima no debe
 *  parecer un pico. */
function geometry(values: number[], height: number, slots: number, ceiling: number) {
  const top = Math.max(ceiling, ...values) || 1
  const step = WIDTH / Math.max(1, slots - 1)
  // La serie entra por la derecha: lo último siempre está en el borde.
  const offset = (slots - values.length) * step
  const points = values.map((value, index) => ({
    x: offset + index * step,
    y: height - 2 - (value / top) * (height - 6),
  }))
  return { points, line: points.map(({ x, y }, i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join('') }
}

/** Trazo sin ejes para acompañar a una cifra. */
export function Sparkline({ values, slots, ceiling, label }: { values: number[]; slots: number; ceiling: number; label: string }) {
  if (values.length < 2) return <svg className="sparkline" viewBox={`0 0 ${WIDTH} 28`} aria-hidden="true" />
  return (
    <svg className="sparkline" viewBox={`0 0 ${WIDTH} 28`} preserveAspectRatio="none" role="img" aria-label={label}>
      <path d={geometry(values, 28, slots, ceiling).line} vectorEffect="non-scaling-stroke" />
    </svg>
  )
}

/** Cifra actual con su historia y lectura al pasar el ratón. */
export function MetricChart({
  title,
  values,
  slots,
  ceiling,
  secondsPerSample,
  format,
}: {
  title: string
  values: number[]
  slots: number
  /** Escala mínima del eje: por debajo de ella la línea no se estira. */
  ceiling: number
  secondsPerSample: number
  format: (value: number) => string
}) {
  const clip = useId()
  const [hover, setHover] = useState<number | null>(null)
  const height = 56
  const { points, line } = geometry(values, height, slots, ceiling)
  const index = hover !== null && hover < values.length ? hover : null
  const active = index === null ? null : points[index]
  const ago = index === null ? 0 : (values.length - 1 - index) * secondsPerSample

  return (
    <figure className="metric">
      <figcaption>
        <span>{title}</span>
        <strong>{values.length ? format(values[index ?? values.length - 1]) : '—'}</strong>
        <small>{index === null ? `máx. ${values.length ? format(Math.max(...values)) : '—'}` : ago ? `hace ${ago} s` : 'ahora'}</small>
      </figcaption>
      <svg
        viewBox={`0 0 ${WIDTH} ${height}`}
        preserveAspectRatio="none"
        role="img"
        aria-label={`${title}: ${values.length ? format(values[values.length - 1]) : 'sin datos'}`}
        onPointerLeave={() => setHover(null)}
        onPointerMove={event => {
          if (!points.length) return
          const box = event.currentTarget.getBoundingClientRect()
          const x = ((event.clientX - box.left) / box.width) * WIDTH
          const step = WIDTH / Math.max(1, slots - 1)
          setHover(Math.min(points.length - 1, Math.max(0, Math.round((x - points[0].x) / step))))
        }}
      >
        <line className="metric-base" x1="0" x2={WIDTH} y1={height - 1} y2={height - 1} vectorEffect="non-scaling-stroke" />
        {points.length > 1 && (
          <>
            <clipPath id={clip}>
              <rect width={WIDTH} height={height} />
            </clipPath>
            <path className="metric-area" clipPath={`url(#${clip})`} d={`${line}L${WIDTH} ${height}L${points[0].x} ${height}Z`} />
            <path className="metric-line" d={line} vectorEffect="non-scaling-stroke" />
          </>
        )}
        {active && <line className="metric-cursor" x1={active.x} x2={active.x} y1="0" y2={height} vectorEffect="non-scaling-stroke" />}
      </svg>
    </figure>
  )
}
