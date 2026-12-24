import { useEffect, useId, useRef, useState, type KeyboardEvent as Key } from 'react'
import { ArrowRight, CornerDownLeft, Download, Hash, Plus, Search, Server, X } from 'lucide-react'
import { THEMES } from '../../data/themes'
import { parseTarget, targetDisplay } from '../../utils/parseTarget'
import { answer, HISTORY, type Line } from './shell'
import { HOSTS, jumpTo, reducedMotion, suggestion, useMac, useTimers, type ConnectTo } from './shared'

interface Row {
  id: string
  label: string
  detail: string
  icon: typeof Server
  run: () => void
}

const PLACES = [
  ['#features', 'Features'],
  ['#look', 'Pictures and themes'],
  ['#compare', 'LiteTerm and Termius'],
  ['#platforms', 'Downloads'],
  ['#faq', 'Questions'],
] as const

/**
 * Ctrl+K on the page does what it does in the app: a list that narrows as you
 * type, Enter, and a terminal. The terminal's server is made up (shell.ts).
 */
export default function Palette() {
  const palette = useRef<HTMLDialogElement>(null)
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(0)
  const [to, setTo] = useState<(ConnectTo & { n: number }) | null>(null)
  const count = useRef(0)
  const list = useId()

  const open = () => {
    setQuery('')
    setActive(0)
    if (!palette.current?.open) palette.current?.showModal()
  }
  const connectTo = (t: ConnectTo) => {
    palette.current?.close()
    setTo({ ...t, n: ++count.current })
  }

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        if (palette.current?.open) palette.current.close()
        else open()
      }
    }
    const link = (e: MouseEvent) => {
      if ((e.target as Element).closest?.('[data-open-palette]')) open()
    }
    const on = (e: Event) => connectTo((e as CustomEvent<ConnectTo>).detail)
    window.addEventListener('keydown', key)
    document.addEventListener('click', link)
    window.addEventListener('lt:palette', open)
    window.addEventListener('lt:connect', on)
    document.documentElement.setAttribute('data-palette', '')
    return () => {
      window.removeEventListener('keydown', key)
      document.removeEventListener('click', link)
      window.removeEventListener('lt:palette', open)
      window.removeEventListener('lt:connect', on)
    }
  }, [])

  const q = query.trim().toLowerCase()
  const has = (s: string) => s.toLowerCase().includes(q)
  const target = parseTarget(query)
  const rows: Row[] = []
  if (target && !target.alias) {
    rows.push({
      id: 'new',
      label: targetDisplay(target),
      detail: target.jump ? `New connection through ${target.jump}` : 'New connection',
      icon: Plus,
      run: () => connectTo({ label: target.host, user: target.username ?? 'ubuntu', via: target.jump }),
    })
  }
  const name = target?.alias ? target.host : q
  HOSTS.filter((h) => !name || h.label.includes(name) || h.address.includes(name)).forEach((h) =>
    rows.push({ id: h.label, label: h.label, detail: `${h.user}@${h.address}`, icon: Server, run: () => connectTo(h) }),
  )
  PLACES.filter(([, n]) => !q || has(n)).forEach(([href, n]) =>
    rows.push({
      id: href,
      label: n,
      detail: 'On this page',
      icon: href === '#platforms' ? Download : Hash,
      run: () => {
        palette.current?.close()
        jumpTo(href)
      },
    }),
  )
  const at = Math.min(active, rows.length - 1)

  const keys = (e: Key) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (step && rows.length) {
      e.preventDefault()
      const next = (at + step + rows.length) % rows.length
      setActive(next)
      document.getElementById(`${list}-${next}`)?.scrollIntoView({ block: 'nearest' })
    } else if (e.key === 'Enter') {
      e.preventDefault()
      rows[at]?.run()
    }
  }

  return (
    <>
      <dialog ref={palette} className="d-dialog d-palette" aria-label="Quick connect" onClick={(e) => e.target === e.currentTarget && palette.current?.close()}>
        <div className="d-pal">
          <div className="d-pal-field">
            <Search size={17} strokeWidth={1.5} aria-hidden />
            <input
              value={query}
              onChange={(e) => {
                setQuery(e.target.value)
                setActive(0)
              }}
              onKeyDown={keys}
              placeholder="Search hosts or type user@host"
              role="combobox"
              aria-expanded="true"
              aria-controls={list}
              aria-activedescendant={rows.length ? `${list}-${at}` : undefined}
              aria-label="Search hosts or type user@host"
              spellCheck={false}
              autoComplete="off"
              autoCapitalize="off"
              autoFocus
            />
            <kbd className="key">Esc</kbd>
          </div>
          <ul id={list} role="listbox" aria-label="Hosts and sections">
            {rows.map((r, i) => (
              <li
                key={r.id}
                id={`${list}-${i}`}
                role="option"
                aria-selected={i === at}
                onPointerMove={() => i !== at && setActive(i)}
                onClick={r.run}
              >
                <r.icon size={15} strokeWidth={1.5} aria-hidden />
                <span className="d-pal-name">{r.label}</span>
                <span className="d-pal-detail">{r.detail}</span>
                {i === at && <CornerDownLeft size={14} strokeWidth={1.75} aria-hidden />}
              </li>
            ))}
            {rows.length === 0 && <li className="d-pal-none">Nothing matches. Try an address, like ops@203.0.113.7</li>}
          </ul>
          <p className="d-pal-foot">These servers are made up. The shortcut and the box work the same in the app.</p>
        </div>
      </dialog>
      {to && <Shell key={to.n} to={to} onClose={() => setTo(null)} />}
    </>
  )
}

interface Entry extends Line {
  prompt?: boolean
}

function Shell({ to, onClose }: { to: ConnectTo; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const input = useRef<HTMLInputElement>(null)
  const body = useRef<HTMLDivElement>(null)
  const [log, setLog] = useState<Entry[]>([])
  const [ready, setReady] = useState(false)
  const [value, setValue] = useState('')
  const [past, setPast] = useState<string[]>([])
  const [back, setBack] = useState(-1)
  const [theme, setTheme] = useState('dark')
  const mac = useMac()
  const { after } = useTimers()
  const t = THEMES.find((x) => x.id === theme)!
  const rest = suggestion(value, [...past, ...HISTORY])
  const host = to.label

  useEffect(() => {
    dialog.current?.showModal()
    const wait = reducedMotion() ? 0 : 450
    setLog([{ text: `Connecting to ${to.label}${to.via ? ` through ${to.via}` : ''}…`, color: 8 }])
    after(wait, () => {
      setLog([{ text: 'Connected. This server only exists on this page.' }, { text: 'Type help to see what it knows.', color: 8 }, { text: '' }])
      setReady(true)
    })
  }, [])
  useEffect(() => {
    if (ready) input.current?.focus()
  }, [ready])
  useEffect(() => {
    body.current?.scrollTo(0, body.current.scrollHeight)
  }, [log, ready])

  const leave = (go?: string) => {
    dialog.current?.close()
    if (go) jumpTo(go)
  }

  const run = () => {
    const line = value.trim()
    const a = answer(line, host, to.user)
    setValue('')
    setBack(-1)
    if (line) setPast((p) => [line, ...p.filter((x) => x !== line)])
    if (a.theme) setTheme(a.theme)
    if (a.exit) return leave(a.go)
    setLog((was) => (a.clear ? [] : [...was, { text: line, prompt: true }, ...a.lines]))
  }

  const keys = (e: Key<HTMLInputElement>) => {
    const end = e.currentTarget.selectionStart === value.length
    if ((e.key === 'ArrowRight' || e.key === 'Tab') && end && rest) {
      e.preventDefault()
      setValue(value + rest)
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault()
      const next = Math.max(-1, Math.min(past.length - 1, back + (e.key === 'ArrowUp' ? 1 : -1)))
      setBack(next)
      setValue(next < 0 ? '' : past[next])
    } else if (e.ctrlKey && e.key.toLowerCase() === 'd' && !value) {
      e.preventDefault()
      leave()
    } else if (e.ctrlKey && e.key.toLowerCase() === 'l') {
      e.preventDefault()
      setLog([])
    }
  }

  const ps1 = (
    <span className="d-sh-ps1">
      <span style={{ color: t.ansi[2] }}>
        {to.user}@{host}
      </span>
      :<span style={{ color: t.ansi[4] }}>~</span>$
    </span>
  )

  return (
    <dialog ref={dialog} className="d-dialog d-shell" aria-label={`Terminal on ${to.label}, a made-up server`} onClose={onClose} onClick={(e) => e.target === e.currentTarget && leave()}>
      <div className="d-sh" style={{ background: t.bg, color: t.fg, '--caret': t.cursor, '--faint': t.ansi[8] } as React.CSSProperties}>
        <div className="d-sh-bar">
          <i data-up={ready || undefined} aria-hidden />
          <b>{to.label}</b>
          <span>demo</span>
          <button type="button" onClick={() => leave()} aria-label="Close the terminal">
            <X size={16} strokeWidth={1.75} aria-hidden />
          </button>
        </div>
        <div className="d-sh-body" ref={body} onClick={() => !getSelection()?.toString() && input.current?.focus()}>
          <div role="log" aria-live="polite">
            {log.map((e, i) => (
              <div key={i} style={e.color === undefined ? undefined : { color: t.ansi[e.color] }}>
                {e.prompt ? (
                  <>
                    {ps1} <span style={{ color: t.fg }}>{e.text}</span>
                  </>
                ) : (
                  e.text || '\u00a0'
                )}
              </div>
            ))}
          </div>
          {ready && (
            <form
              className="d-sh-line"
              onSubmit={(e) => {
                e.preventDefault()
                run()
              }}
            >
              {ps1}
              <span className="d-ghostfield">
                <span aria-hidden>
                  <i>{value}</i>
                  {rest}
                </span>
                <input ref={input} value={value} onChange={(e) => setValue(e.target.value)} onKeyDown={keys} aria-label="Command" spellCheck={false} autoComplete="off" autoCapitalize="off" />
              </span>
            </form>
          )}
        </div>
        <div className="d-sh-foot">
          {['help', 'tail app.log', 'theme claude', 'exit'].map((c) => (
            <button
              type="button"
              key={c}
              onClick={() => {
                setValue(c)
                input.current?.focus()
              }}
            >
              {c}
            </button>
          ))}
          <span>
            <ArrowRight size={12} strokeWidth={2} aria-hidden /> takes a suggestion, {mac ? '⌃D' : 'Ctrl+D'} leaves
          </span>
        </div>
      </div>
    </dialog>
  )
}
