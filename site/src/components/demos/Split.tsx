import { useRef, useState } from 'react'
import { Columns2, Rows2 } from 'lucide-react'
import { Pv } from './shared'

const LOG = ['GET /health 200 2ms', 'GET /api/hosts 200 14ms', 'POST /api/login 200 61ms', 'GET /api/notes 304 5ms', 'GET /health 200 1ms', 'PUT /api/notes/7 200 22ms', 'GET /api/hosts 200 12ms']

/** Two panes with a line between them that can be dragged, or moved with the arrow keys */
export default function Split() {
  const [down, setDown] = useState(false)
  const [at, setAt] = useState(50)
  const box = useRef<HTMLDivElement>(null)
  const dragging = useRef(false)
  // Below this a pane is too small for its lines
  const [min, max] = down ? [34, 66] : [22, 78]
  const fit = (v: number) => Math.round(Math.min(max, Math.max(min, v)))

  const move = (x: number, y: number) => {
    const r = box.current?.getBoundingClientRect()
    if (!r) return
    const v = down ? ((y - r.top) / r.height) * 100 : ((x - r.left) / r.width) * 100
    setAt(fit(v))
  }

  return (
    <div className="d-splitwrap">
      <div className="d-split" ref={box} data-down={down || undefined} style={{ '--at': `${at}%` } as React.CSSProperties}>
        <div className="d-spane">
          <span className="d-spane-host">
            <Pv>prod-api</Pv> · app.log
          </span>
          {LOG.map((l, i) => (
            <code key={i}>{l}</code>
          ))}
        </div>
        <div
          className="d-divider"
          role="separator"
          tabIndex={0}
          aria-label="Size of the panes"
          aria-orientation={down ? 'horizontal' : 'vertical'}
          aria-valuenow={at}
          aria-valuemin={min}
          aria-valuemax={max}
          onPointerDown={(e) => {
            dragging.current = true
            e.currentTarget.setPointerCapture(e.pointerId)
          }}
          onPointerMove={(e) => dragging.current && move(e.clientX, e.clientY)}
          onPointerUp={() => (dragging.current = false)}
          onPointerCancel={() => (dragging.current = false)}
          onDoubleClick={() => setAt(50)}
          onKeyDown={(e) => {
            const step = { ArrowLeft: -4, ArrowUp: -4, ArrowRight: 4, ArrowDown: 4 }[e.key]
            if (!step) return
            e.preventDefault()
            setAt((v) => fit(v + step))
          }}
        />
        <div className="d-spane d-spane-focus">
          <span className="d-spane-host">
            <Pv>prod-api</Pv> · shell
          </span>
          <code>$ systemctl restart api</code>
          <code>
            $ <span className="d-caret" aria-hidden />
          </code>
        </div>
      </div>
      <div className="d-seg" role="group" aria-label="Split direction">
        <button type="button" aria-pressed={!down} onClick={() => {
            setDown(false)
            setAt(50)
          }}>
          <Columns2 size={14} strokeWidth={1.5} aria-hidden /> Right
        </button>
        <button type="button" aria-pressed={down} onClick={() => {
            setDown(true)
            setAt(50)
          }}>
          <Rows2 size={14} strokeWidth={1.5} aria-hidden /> Down
        </button>
      </div>
    </div>
  )
}
