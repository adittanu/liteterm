import { useEffect, useRef, useState } from 'react'
import { Laptop, Minus, Plus, Server } from 'lucide-react'
import { Pv } from './shared'

const HOPS = ['bastion', 'prod-worker', 'nas']

/** A route with one to three hops; a pulse travels it once after each change */
export default function JumpChain() {
  const [hops, setHops] = useState(1)
  const [run, setRun] = useState(0)
  const box = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const seen = new IntersectionObserver(
      ([e]) => {
        if (!e.isIntersecting) return
        setRun(1)
        seen.disconnect()
      },
      { threshold: 0.6 },
    )
    if (box.current) seen.observe(box.current)
    return () => seen.disconnect()
  }, [])

  const change = (n: number) => {
    setHops(n)
    setRun((r) => r + 1)
  }
  const route = HOPS.slice(0, hops)

  return (
    <div className="d-jump" ref={box}>
      <ol className="d-chain" key={run} data-run={run > 0 || undefined} aria-label={`A route through ${hops} jump ${hops === 1 ? 'host' : 'hosts'}`}>
        <li className="d-node">
          <Laptop size={15} strokeWidth={1.5} aria-hidden /> Your computer
        </li>
        {route.map((h, i) => (
          <li className="d-node" key={h} style={{ '--i': i + 1 } as React.CSSProperties}>
            <Server size={15} strokeWidth={1.5} aria-hidden /> <Pv>{h}</Pv>
          </li>
        ))}
        <li className="d-node d-node-end" style={{ '--i': hops + 1 } as React.CSSProperties}>
          <Server size={15} strokeWidth={1.5} aria-hidden /> <Pv>db-primary</Pv>
        </li>
      </ol>
      <div className="d-stepper">
        <button type="button" className="d-icon" onClick={() => change(hops - 1)} disabled={hops === 1} aria-label="One jump host fewer">
          <Minus size={14} strokeWidth={2} aria-hidden />
        </button>
        <span aria-live="polite">
          {hops} {hops === 1 ? 'hop' : 'hops'}
        </span>
        <button type="button" className="d-icon" onClick={() => change(hops + 1)} disabled={hops === HOPS.length} aria-label="One jump host more">
          <Plus size={14} strokeWidth={2} aria-hidden />
        </button>
      </div>
    </div>
  )
}
