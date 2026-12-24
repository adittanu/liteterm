import { useState } from 'react'
import { Play, StickyNote } from 'lucide-react'
import { Pv, reducedMotion, useTimers } from './shared'

const BLOCKS = [
  { cmd: 'sudo nginx -t', out: 'nginx: configuration file /etc/nginx/nginx.conf test is successful' },
  { cmd: 'sudo systemctl reload nginx', out: '' },
  { cmd: 'systemctl is-active nginx', out: 'active' },
]

/** A runbook: Run types the block into the host's terminal */
export default function NoteRun() {
  const [typed, setTyped] = useState('')
  const [ran, setRan] = useState<number | null>(null)
  const [out, setOut] = useState(false)
  const { after, clear } = useTimers()

  const run = (i: number) => {
    clear()
    setRan(i)
    setOut(false)
    const { cmd } = BLOCKS[i]
    if (reducedMotion()) {
      setTyped(cmd)
      return setOut(true)
    }
    // Sent in one go, as the app does; the pause is the server's
    setTyped('')
    after(120, () => setTyped(cmd))
    after(480, () => setOut(true))
  }

  return (
    <div className="d-note">
      <div className="d-note-title">
        <StickyNote size={16} strokeWidth={1.5} aria-hidden /> Reload nginx
        <span className="d-tag">#runbook</span>
      </div>
      {BLOCKS.map((b, i) => (
        <div className="d-code" key={b.cmd} data-ran={ran === i || undefined}>
          <code>{b.cmd}</code>
          <button type="button" className="d-run" onClick={() => run(i)} aria-label={`Run ${b.cmd}`}>
            <Play size={11} strokeWidth={2} aria-hidden /> Run
          </button>
        </div>
      ))}
      <div className="d-term d-term-note" aria-live="polite">
        <div>
          <span className="d-ps1">
            ubuntu@<Pv>prod-api</Pv>
          </span>
          :<span className="d-path">~</span>$ {typed}
          {!out && <span className="d-caret" aria-hidden />}
        </div>
        {out && ran !== null && BLOCKS[ran].out && <div className="d-out">{BLOCKS[ran].out}</div>}
        {out && (
          <div>
            <span className="d-ps1">
              ubuntu@<Pv>prod-api</Pv>
            </span>
            :<span className="d-path">~</span>$ <span className="d-caret" aria-hidden />
          </div>
        )}
      </div>
    </div>
  )
}
