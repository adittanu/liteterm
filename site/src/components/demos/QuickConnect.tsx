import { useState } from 'react'
import { ArrowRight, Search, Server } from 'lucide-react'
import { parseTarget, targetDisplay, type SmartTarget } from '../../utils/parseTarget'
import { connect, HOSTS, Pv, reducedMotion, useTimers } from './shared'

const SAMPLES = ['ops@203.0.113.7:2222', 'ssh -p 2222 -J bastion deploy@10.0.4.12', 'https://git.example.com/team', 'prod']

function parts(t: SmartTarget): [string, string][] {
  const out: [string, string][] = [['Host', t.host]]
  if (t.username) out.push(['User', t.username])
  out.push(['Port', String(t.port ?? 22)])
  if (t.jump) out.push(['Through', t.jump])
  if (t.keyPath) out.push(['Key', t.keyPath])
  return out
}

/** The box at the top of the app's Hosts page, with the app's own parser behind it */
export default function QuickConnect() {
  const [value, setValue] = useState(SAMPLES[1])
  const { after, clear } = useTimers()

  const show = (sample: string) => {
    clear()
    if (reducedMotion()) return setValue(sample)
    setValue('')
    for (let i = 1; i <= sample.length; i++) after(i * 22, () => setValue(sample.slice(0, i)))
  }

  const target = parseTarget(value)
  const query = value.trim().toLowerCase()
  const saved = query ? HOSTS.filter((h) => h.label.includes(target?.alias ? target.host : query)) : []
  const fresh = target && !target.alias ? target : null
  const go = () => {
    if (fresh) connect({ label: fresh.host, user: fresh.username ?? 'ubuntu', via: fresh.jump })
    else if (saved[0]) connect({ label: saved[0].label, user: saved[0].user })
  }

  return (
    <div className="d-quick">
      <form
        className="d-field"
        onSubmit={(e) => {
          e.preventDefault()
          go()
        }}
      >
        <Search size={16} strokeWidth={1.5} aria-hidden />
        <input
          value={value}
          onChange={(e) => {
            clear()
            setValue(e.target.value)
          }}
          aria-label="Try quick connect: an address, an ssh command or a host name"
          placeholder="Search hosts, or type user@host to connect"
          spellCheck={false}
          autoComplete="off"
          autoCapitalize="off"
        />
      </form>

      <div className="d-results" aria-live="polite">
        {fresh && (
          <button type="button" className="d-result" onClick={go}>
            <span className="d-result-main">
              New connection to <code>{targetDisplay(fresh)}</code>
            </span>
            <span className="d-parts">
              {parts(fresh).map(([k, v]) => (
                <span key={k}>
                  {k} <b>{v}</b>
                </span>
              ))}
            </span>
            <ArrowRight size={15} strokeWidth={1.75} aria-hidden />
          </button>
        )}
        {!fresh &&
          saved.slice(0, 2).map((h) => (
            <button type="button" key={h.label} className="d-result d-result-saved" onClick={() => connect({ label: h.label, user: h.user })}>
              <Server size={15} strokeWidth={1.5} aria-hidden />
              <span className="d-result-main">
                <Pv>{h.label}</Pv>
              </span>
              <span className="d-parts">
                <span>
                  {h.user}@<Pv>{h.address}</Pv>
                </span>
              </span>
              <ArrowRight size={15} strokeWidth={1.75} aria-hidden />
            </button>
          ))}
        {!fresh && saved.length === 0 && (
          <p className="d-empty">{query ? 'No saved host matches. An address with a dot or user@ starts a new connection.' : 'Type something, or pick an example below.'}</p>
        )}
      </div>

      <div className="d-samples">
        {SAMPLES.map((s) => (
          <button type="button" key={s} className="d-sample" aria-pressed={value === s} onClick={() => show(s)}>
            {s}
          </button>
        ))}
      </div>
    </div>
  )
}
