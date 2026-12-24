import { useEffect } from 'react'
import { Eye, EyeOff, Server } from 'lucide-react'
import { HOSTS, Pv, setPrivacy, usePrivacy } from './shared'

/** The eye in the app's title bar. It hides the names in every demo here. */
export default function Privacy() {
  const { on, style } = usePrivacy()

  // The app's own shortcut. A browser may keep it for itself.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.code === 'KeyB') {
        e.preventDefault()
        setPrivacy({ on: !on })
      }
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [on])

  return (
    <div className="d-privacy">
      <button type="button" className="d-eye" role="switch" aria-checked={on} onClick={() => setPrivacy({ on: !on })}>
        {on ? <EyeOff size={18} strokeWidth={1.75} aria-hidden /> : <Eye size={18} strokeWidth={1.5} aria-hidden />}
        <span>Privacy mode</span>
        <b>{on ? 'On' : 'Off'}</b>
      </button>
      <ul>
        {HOSTS.slice(0, 2).map((h) => (
          <li key={h.label}>
            <Server size={15} strokeWidth={1.5} aria-hidden />
            <span>
              <strong>
                <Pv>{h.label}</Pv>
              </strong>
              <small>
                {h.user}@<Pv>{h.address}</Pv>
              </small>
            </span>
          </li>
        ))}
      </ul>
      <div className="d-seg" role="group" aria-label="How names are hidden">
        <button type="button" aria-pressed={style === 'dummy'} onClick={() => setPrivacy({ on: true, style: 'dummy' })}>
          Dummy names
        </button>
        <button type="button" aria-pressed={style === 'blur'} onClick={() => setPrivacy({ on: true, style: 'blur' })}>
          Blur
        </button>
      </div>
    </div>
  )
}
