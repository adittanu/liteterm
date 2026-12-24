import { useState } from 'react'
import { Play, Square } from 'lucide-react'
import { Pv, reducedMotion, useTimers } from './shared'

const KINDS = [
  { id: 'local', flag: '-L', name: 'Local', from: ['localhost:5432', 'on this computer'], to: ['db.internal', ':5432, seen from the server'], up: 'Listening' },
  { id: 'remote', flag: '-R', name: 'Remote', from: ['localhost:8080', 'on the server'], to: ['localhost:3000', 'on this computer'], up: 'Server listening' },
  { id: 'socks', flag: '-D', name: 'SOCKS', from: ['localhost:1080', 'on this computer'], to: ['any address', 'the server can reach'], up: 'Listening' },
] as const

/** Start a tunnel and see which way it carries */
export default function Forward() {
  const [kind, setKind] = useState(0)
  const [state, setState] = useState<'stopped' | 'starting' | 'up'>('stopped')
  const { after, clear } = useTimers()
  const k = KINDS[kind]

  const toggle = () => {
    clear()
    if (state !== 'stopped') return setState('stopped')
    setState('starting')
    after(reducedMotion() ? 0 : 600, () => setState('up'))
  }

  return (
    <div className="d-fwd">
      <div className="d-seg" role="group" aria-label="Kind of forward">
        {KINDS.map((x, i) => (
          <button
            type="button"
            key={x.id}
            aria-pressed={i === kind}
            onClick={() => {
              clear()
              setKind(i)
              setState('stopped')
            }}
          >
            {x.name}
          </button>
        ))}
      </div>
      <div className="d-route" data-state={state}>
        <div>
          <code>{k.from[0]}</code> <span>{k.from[1]}</span>
        </div>
        <span className="d-track" data-up={state === 'up' || undefined} aria-hidden />
        <div>
          <code>{k.to[0] === 'db.internal' ? <Pv>db.internal</Pv> : k.to[0]}</code> <span>{k.to[1]}</span>
        </div>
      </div>
      <div className="d-fwd-foot">
        <span className="d-status" data-state={state} aria-live="polite">
          <i aria-hidden /> {state === 'up' ? k.up : state === 'starting' ? 'Starting…' : 'Stopped'}
        </span>
        <button type="button" className="d-btn" onClick={toggle}>
          {state === 'stopped' ? <Play size={12} strokeWidth={2} aria-hidden /> : <Square size={11} strokeWidth={2} aria-hidden />}
          {state === 'stopped' ? 'Start' : 'Stop'}
        </button>
      </div>
    </div>
  )
}
