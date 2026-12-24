import { useEffect, useRef, useState, useSyncExternalStore } from 'react'

// What the feature demos share. Everything on the page is made up: no demo
// talks to a server, and nothing typed into one leaves the browser.

export interface DemoHost {
  label: string
  user: string
  address: string
}

export const HOSTS: DemoHost[] = [
  { label: 'prod-api', user: 'ubuntu', address: '10.0.4.12' },
  { label: 'prod-db', user: 'postgres', address: '10.0.4.20' },
  { label: 'prod-worker', user: 'ubuntu', address: '10.0.4.31' },
  { label: 'staging-web', user: 'deploy', address: '10.1.2.8' },
  { label: 'build-runner', user: 'ci', address: '10.0.9.3' },
  { label: 'bastion', user: 'ops', address: '203.0.113.7:2222' },
  { label: 'nas', user: 'admin', address: '192.168.1.50' },
]

// ---- privacy mode: one switch for every demo on the page ----

export type PrivacyStyle = 'dummy' | 'blur'
interface PrivacyState {
  on: boolean
  style: PrivacyStyle
}

let privacy: PrivacyState = { on: false, style: 'dummy' }
const START = privacy
const listeners = new Set<() => void>()

export function setPrivacy(next: Partial<PrivacyState>) {
  privacy = { ...privacy, ...next }
  listeners.forEach((f) => f())
}

function subscribe(f: () => void) {
  listeners.add(f)
  return () => listeners.delete(f)
}

export const usePrivacy = () => useSyncExternalStore(subscribe, () => privacy, () => START)

// The app's own rule (app/src/logic/privacy.rs): hosts become server-01,
// server-02 … and their addresses 10.0.0.1, 10.0.0.2 …
const STAND_INS = new Map<string, string>()
;[...HOSTS, { label: 'db-primary', user: '', address: 'db.internal' }].forEach((h, i) => {
  const [address, port] = h.address.split(':')
  const fake = /^[\d.]+$/.test(address) ? `10.0.0.${i + 1}` : `server-0${i + 1}.example.com`
  STAND_INS.set(h.label, `server-0${i + 1}`)
  STAND_INS.set(h.address, port ? `${fake}:${port}` : fake)
})

/** A host name or address, hidden the way the app hides it while privacy mode is on */
export function Pv({ children }: { children: string }) {
  const { on, style } = usePrivacy()
  if (!on) return <span className="d-pv">{children}</span>
  if (style === 'blur') return <span className="d-pv d-pv-blur">{children}</span>
  return (
    <span className="d-pv d-pv-dummy" key="dummy">
      {STAND_INS.get(children) ?? 'server-09'}
    </span>
  )
}

// ---- motion and timers ----

export function reducedMotion(): boolean {
  return typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches
}

/** Timers that end with the component, and all at once with `clear` */
export function useTimers() {
  const ids = useRef<number[]>([])
  const clear = () => {
    ids.current.forEach((id) => clearTimeout(id))
    ids.current = []
  }
  const after = (ms: number, f: () => void) => {
    ids.current.push(window.setTimeout(f, ms))
  }
  useEffect(() => clear, [])
  return { after, clear }
}

export function useMac(): boolean {
  const [mac, setMac] = useState(false)
  useEffect(() => setMac(/Mac/i.test(navigator.userAgent)), [])
  return mac
}

// ---- the page's own quick connect (Palette.tsx listens) ----

export interface ConnectTo {
  label: string
  user: string
  via?: string
}

export const openPalette = () => window.dispatchEvent(new CustomEvent('lt:palette'))
export const connect = (to: ConnectTo) => window.dispatchEvent(new CustomEvent<ConnectTo>('lt:connect', { detail: to }))

/** Goes to a part of the page. Through the address, so that Tab continues from there and Back returns. */
export const jumpTo = (id: string) => {
  location.hash = id
}

// ---- shell history suggestions ----

/** The rest of the newest command that starts with what is typed */
export function suggestion(typed: string, history: readonly string[]): string {
  if (!typed.trim()) return ''
  const found = history.find((h) => h.startsWith(typed) && h !== typed)
  return found ? found.slice(typed.length) : ''
}
