import { useEffect, useRef, useState } from 'react'
import { THEMES } from '../../data/themes'

const VIEWS = [
  { id: 'hosts', name: 'Hosts', alt: 'The Hosts page: groups and cards of saved servers' },
  { id: 'terminal', name: 'Terminal', alt: 'A tab split into two terminals' },
  { id: 'sftp', name: 'SFTP', alt: 'Two file panes, this computer and a server' },
  { id: 'notes', name: 'Notes', alt: 'The Notes page: a list of notes and an open runbook' },
] as const

interface Props {
  /** Where the pictures are, with a slash at the end */
  base: string
  width: number
  height: number
}

/** Pictures the app drew of itself (`--snap`), one for each page and theme */
export default function Gallery({ base, width, height }: Props) {
  const [view, setView] = useState<string>('hosts')
  const [theme, setTheme] = useState('dark')
  const src = `${base}${view}-${theme}.webp`
  // What is on screen, until the next picture has arrived
  const [shown, setShown] = useState(src)
  const [before, setBefore] = useState<string | null>(null)
  const wanted = useRef(src)

  useEffect(() => {
    wanted.current = src
    if (src === shown) return
    const img = new Image()
    img.src = src
    img
      .decode()
      .catch(() => {})
      .then(() => {
        if (wanted.current !== src) return
        setBefore(shown)
        setShown(src)
      })
  }, [src, shown])

  const v = VIEWS.find((x) => x.id === view)!
  const t = THEMES.find((x) => x.id === theme)!
  const preload = (id: string) => {
    new Image().src = `${base}${view}-${id}.webp`
  }

  return (
    <div className="d-gallery">
      <div className="d-gal-bar">
        <div className="d-seg d-seg-big" role="group" aria-label="Page of the app">
          {VIEWS.map((x) => (
            <button type="button" key={x.id} aria-pressed={x.id === view} onClick={() => setView(x.id)}>
              {x.name}
            </button>
          ))}
        </div>
        <fieldset className="d-themes">
          <legend className="sr-only">Theme</legend>
          {THEMES.map((x) => (
            <label key={x.id} title={x.name} onPointerEnter={() => preload(x.id)}>
              <input type="radio" name="lt-theme" value={x.id} checked={x.id === theme} onChange={() => setTheme(x.id)} />
              <span className="d-swatch" style={{ background: x.swatches[0], borderColor: x.swatches[1] }}>
                <i style={{ background: x.swatches[3] }} />
                <i style={{ background: x.swatches[2] }} />
              </span>
              <span className="sr-only">{x.name}</span>
            </label>
          ))}
          <span className="d-theme-name" aria-live="polite">
            {t.name}
          </span>
        </fieldset>
      </div>
      <div className="d-shot" tabIndex={0} role="group" aria-label="Picture of the app">
        <div className="d-shot-in" style={{ aspectRatio: `${width} / ${height}` }}>
          {before && <img src={before} alt="" width={width} height={height} />}
          <img key={shown} className={before ? 'd-fade' : undefined} src={shown} alt={`${v.alt}, in the ${t.name} theme`} width={width} height={height} loading="lazy" decoding="async" />
        </div>
      </div>
    </div>
  )
}
