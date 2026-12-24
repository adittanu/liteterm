import { useState } from 'react'
import { CheckCircle2, ShieldAlert, ShieldCheck, ShieldX } from 'lucide-react'
import { Pv } from './shared'

/** The question of a first connection, and what happens after each answer */
export default function HostKey() {
  const [state, setState] = useState<'ask' | 'trusted' | 'rejected' | 'changed'>('ask')

  return (
    <div className="d-hostkey" data-state={state} aria-live="polite">
      {state === 'ask' && (
        <>
          <div className="d-hk-title">
            <ShieldAlert size={18} strokeWidth={1.5} aria-hidden /> Verify Host Key
          </div>
          <p>
            First connection to <Pv>203.0.113.7:2222</Pv>. Verify the server's key fingerprint before trusting it.
          </p>
          <code className="d-print">SHA256:Zk3uQx7PbN0tVw9RrYc1LmA5sDf8GhJ2kXeTiOpUa4</code>
          <div className="d-actions">
            <button type="button" className="d-btn d-btn-ghost" onClick={() => setState('rejected')}>
              Reject
            </button>
            <button type="button" className="d-btn d-btn-primary" onClick={() => setState('trusted')}>
              Trust &amp; connect
            </button>
          </div>
        </>
      )}
      {state === 'trusted' && (
        <>
          <div className="d-hk-title">
            <ShieldCheck size={18} strokeWidth={1.5} aria-hidden /> Connected
          </div>
          <p>
            <CheckCircle2 size={15} strokeWidth={1.75} aria-hidden /> The key of <Pv>203.0.113.7:2222</Pv> is saved. Next time LiteTerm compares it and doesn't ask.
          </p>
          <div className="d-actions">
            <button type="button" className="d-btn" onClick={() => setState('changed')}>
              Connect when the key has changed
            </button>
          </div>
        </>
      )}
      {state === 'rejected' && (
        <>
          <div className="d-hk-title">
            <ShieldX size={18} strokeWidth={1.5} aria-hidden /> Host key rejected
          </div>
          <p>The connection ends before a password or key is sent.</p>
          <div className="d-actions">
            <button type="button" className="d-btn" onClick={() => setState('ask')}>
              Connect again
            </button>
          </div>
        </>
      )}
      {state === 'changed' && (
        <>
          <div className="d-hk-title">
            <ShieldX size={18} strokeWidth={1.5} aria-hidden /> Not connected
          </div>
          <p>
            HOST KEY CHANGED for <Pv>203.0.113.7:2222</Pv>: the saved ssh-ed25519 key no longer matches. If you did not rebuild this server, do not connect.
          </p>
          <div className="d-actions">
            <button type="button" className="d-btn" onClick={() => setState('ask')}>
              Start over
            </button>
          </div>
        </>
      )}
    </div>
  )
}
