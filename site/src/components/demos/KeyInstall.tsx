import { useState } from 'react'
import { CheckCircle2, KeyRound, LoaderCircle } from 'lucide-react'
import { Pv, reducedMotion, useTimers } from './shared'

const PRINT = 'SHA256:q7Vd3nXo0Zb1rLkYc9sWmE5tHfA2uJg8PxQiRvK4N6e'
const GLYPHS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
const noise = (n: number) => Array.from({ length: n }, () => GLYPHS[Math.floor(Math.random() * GLYPHS.length)]).join('')

/** Make a key, then put it on a server: the two steps of the Keychain page */
export default function KeyInstall() {
  const [step, setStep] = useState<'none' | 'making' | 'made' | 'installing' | 'done'>('none')
  const [print, setPrint] = useState('')
  const { after, clear } = useTimers()

  const next = () => {
    clear()
    if (step === 'none') {
      if (reducedMotion()) {
        setPrint(PRINT)
        return setStep('made')
      }
      setStep('making')
      for (let i = 0; i <= 12; i++) {
        const settled = 7 + Math.round(((PRINT.length - 7) * i) / 12)
        after(i * 45, () => setPrint(PRINT.slice(0, settled) + noise(PRINT.length - settled)))
      }
      after(600, () => setStep('made'))
    } else if (step === 'made') {
      setStep('installing')
      after(reducedMotion() ? 0 : 900, () => setStep('done'))
    } else if (step === 'done') {
      setStep('none')
      setPrint('')
    }
  }

  const has = step !== 'none'
  return (
    <div className="d-keys">
      <div className="d-keycard" data-has={has || undefined}>
        <KeyRound size={18} strokeWidth={1.5} aria-hidden />
        <div>
          <code>{has ? '~/.ssh/id_ed25519' : 'No key yet'}</code>
          <small>{has ? print : 'Ed25519, made on this computer'}</small>
        </div>
      </div>
      <p className="d-keymsg" aria-live="polite" data-done={step === 'done' || undefined}>
        {step === 'done' && (
          <>
            <CheckCircle2 size={15} strokeWidth={1.75} aria-hidden />
            <span>
              Key added to <Pv>prod-api</Pv>, which now logs in with it
            </span>
          </>
        )}
        {step === 'installing' && (
          <>
            <LoaderCircle size={15} strokeWidth={1.75} aria-hidden className="d-spin" />
            <span>
              Installing the key on <Pv>prod-api</Pv>…
            </span>
          </>
        )}
        {(step === 'made' || step === 'making') && <span>The private key never leaves this computer.</span>}
      </p>
      <button type="button" className="d-btn d-btn-wide" onClick={next} disabled={step === 'making' || step === 'installing'}>
        {step === 'none' || step === 'making' ? (
          'Generate key'
        ) : step === 'done' ? (
          'Start over'
        ) : (
          <span>
            Install on <Pv>prod-api</Pv>
          </span>
        )}
      </button>
    </div>
  )
}
