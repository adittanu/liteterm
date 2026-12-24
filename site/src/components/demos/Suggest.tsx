import { useRef, useState } from 'react'
import { ArrowRight, Bell } from 'lucide-react'
import { Pv, reducedMotion, suggestion, useTimers } from './shared'

// The newest first, as the server's own history file would give them
const HISTORY = [
  'docker compose logs -f api',
  'docker compose up -d --build',
  'git pull --ff-only',
  'sudo systemctl restart api',
  'journalctl -u nginx --since today',
  'tail -f /var/log/nginx/error.log',
  'df -h /',
]

/** A prompt that finishes your sentence from the server's history */
export default function Suggest() {
  const [value, setValue] = useState('docker compose ')
  const [notice, setNotice] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  const { after, clear } = useTimers()
  const rest = suggestion(value, HISTORY)

  const take = () => {
    setValue(value + rest)
    input.current?.focus()
  }
  const run = () => {
    if (!value.trim()) return
    clear()
    setValue('')
    setNotice(false)
    after(reducedMotion() ? 0 : 700, () => setNotice(true))
  }

  return (
    <div className="d-suggest">
      <form
        className="d-prompt"
        onSubmit={(e) => {
          e.preventDefault()
          run()
        }}
      >
        <span className="d-ps1" aria-hidden>
          $
        </span>
        <span className="d-ghostfield">
          <span aria-hidden>
            <i>{value}</i>
            {rest}
          </span>
          <input
            ref={input}
            value={value}
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => {
              const atEnd = e.currentTarget.selectionStart === value.length
              if (e.key === 'ArrowRight' && atEnd && rest) {
                e.preventDefault()
                take()
              }
            }}
            aria-label="Try the suggestions: type the start of a command"
            spellCheck={false}
            autoComplete="off"
            autoCapitalize="off"
          />
        </span>
        <button type="button" className="d-icon" onClick={take} disabled={!rest} aria-label="Take the suggestion">
          <ArrowRight size={14} strokeWidth={2} aria-hidden />
        </button>
      </form>
      <div className="d-tries">
        {['git', 'sudo', 'tail'].map((w) => (
          <button
            type="button"
            className="d-sample"
            key={w}
            onClick={() => {
              setValue(w)
              input.current?.focus()
            }}
          >
            {w}
          </button>
        ))}
      </div>
      <div className="d-noticebox" aria-live="polite">
        {notice ? (
          <div className="d-notice">
            <Bell size={15} strokeWidth={1.5} aria-hidden />
            <span>
              <Pv>prod-api</Pv> finished a command after 2m 14s
            </span>
          </div>
        ) : (
          <p className="d-empty">Press Enter to run it. LiteTerm tells you when it is done.</p>
        )}
      </div>
    </div>
  )
}
