import { useRef, useState } from 'react'
import { File, FileArchive, FileCode, GripVertical, X, type LucideIcon } from 'lucide-react'
import { Pv, reducedMotion, useTimers } from './shared'

interface Item {
  name: string
  mb: number
  icon: LucideIcon
}

const FILES: Item[] = [
  { name: 'app-1.9.0.tar.gz', mb: 48.2, icon: FileArchive },
  { name: 'nginx.conf', mb: 0.1, icon: FileCode },
  { name: 'backup.sql', mb: 12.6, icon: File },
]

const STEPS = 40

/** Two panes: drag a file over, or press it, and watch it go */
export default function Sftp() {
  const [sent, setSent] = useState<string[]>([])
  const [moving, setMoving] = useState<{ item: Item; step: number } | null>(null)
  const [drag, setDrag] = useState<{ name: string; x: number; y: number; over: boolean } | null>(null)
  const target = useRef<HTMLDivElement>(null)
  const start = useRef<{ x: number; y: number; moved: boolean } | null>(null)
  const { after, clear } = useTimers()

  const send = (item: Item) => {
    if (moving || sent.includes(item.name)) return
    // Bigger files take longer, up to about two seconds
    const total = reducedMotion() ? 1 : 500 + Math.min(1500, item.mb * 32)
    setMoving({ item, step: 0 })
    for (let i = 1; i <= STEPS; i++) after((total * i) / STEPS, () => setMoving({ item, step: i }))
    after(total + 120, () => {
      setMoving(null)
      setSent((s) => [...s, item.name])
    })
  }

  const over = (x: number, y: number) => {
    const r = target.current?.getBoundingClientRect()
    return !!r && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
  }

  const done = moving ? moving.step / STEPS : 0
  const left = FILES.length - sent.length

  return (
    <div className="d-sftp">
      <div className="d-panes2">
        <div className="d-pane2">
          <div className="d-pane2-head">This computer</div>
          <ul>
            {FILES.map((f) => {
              const gone = sent.includes(f.name)
              return (
                <li key={f.name}>
                  <button
                    type="button"
                    className="d-file"
                    data-sent={gone || undefined}
                    disabled={gone || !!moving}
                    aria-label={gone ? `${f.name}, uploaded` : `Upload ${f.name}`}
                    onPointerDown={(e) => {
                      if (e.pointerType === 'touch') return
                      start.current = { x: e.clientX, y: e.clientY, moved: false }
                      e.currentTarget.setPointerCapture(e.pointerId)
                    }}
                    onPointerMove={(e) => {
                      const s = start.current
                      if (!s) return
                      if (!s.moved && Math.hypot(e.clientX - s.x, e.clientY - s.y) < 5) return
                      s.moved = true
                      setDrag({ name: f.name, x: e.clientX, y: e.clientY, over: over(e.clientX, e.clientY) })
                    }}
                    onPointerUp={(e) => {
                      if (start.current?.moved && over(e.clientX, e.clientY)) send(f)
                      setDrag(null)
                    }}
                    onPointerCancel={() => {
                      start.current = null
                      setDrag(null)
                    }}
                    onClick={() => {
                      const dragged = start.current?.moved
                      start.current = null
                      if (!dragged) send(f)
                    }}
                  >
                    <f.icon size={14} strokeWidth={1.5} aria-hidden />
                    <span>{f.name}</span>
                    <GripVertical size={13} strokeWidth={1.5} aria-hidden className="d-grip" />
                  </button>
                </li>
              )
            })}
          </ul>
        </div>
        <div className="d-pane2" ref={target} data-over={drag?.over || undefined}>
          <div className="d-pane2-head">
            <Pv>prod-api</Pv>
          </div>
          <ul>
            {sent.map((name) => {
              const f = FILES.find((x) => x.name === name)!
              return (
                <li key={name} className="d-file d-file-new">
                  <f.icon size={14} strokeWidth={1.5} aria-hidden />
                  <span>{name}</span>
                </li>
              )
            })}
            {left > 0 && <li className="d-drop">{drag ? 'Drop here' : 'Drag a file here'}</li>}
          </ul>
        </div>
      </div>

      <div className="d-tray" aria-live="polite">
        {moving ? (
          <>
            <div className="d-tray-row">
              <span>{moving.item.name}</span>
              <span className="d-num">{Math.round(done * 100)}%</span>
              <button
                type="button"
                className="d-icon"
                aria-label="Cancel the upload"
                onClick={() => {
                  clear()
                  setMoving(null)
                }}
              >
                <X size={13} strokeWidth={2} aria-hidden />
              </button>
            </div>
            <div className="d-bar">
              <span style={{ transform: `scaleX(${done})` }} />
            </div>
          </>
        ) : (
          <div className="d-tray-row">
            <span className="d-dim">{sent.length === 0 ? 'No transfers yet' : `${sent.length} uploaded`}</span>
            {sent.length > 0 && (
              <button type="button" className="d-link" onClick={() => setSent([])}>
                Start over
              </button>
            )}
          </div>
        )}
      </div>

      {drag && (
        <span className="d-ghostfile" style={{ transform: `translate(${drag.x + 10}px, ${drag.y + 8}px)` }} aria-hidden>
          {drag.name}
        </span>
      )}
    </div>
  )
}
