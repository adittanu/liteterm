// Turns xterm.js's custom glyphs (box drawing, blocks, powerline, legacy
// computing; MIT licence) into assets/glyphs.txt, so the terminal draws them
// with the same lines. Coordinates are fractions of the cell.
// node gen-glyphs.mjs <node_modules with @xterm/addon-webgl and typescript>
//
// One line per character: its code, then its parts, split by "|":
//   [C<clip path>;]<kind> <data>
//   B x,y,w,h ...        rectangles in eighths of the cell
//   P 10/00              a pixel pattern
//   F<width> path        a stroke of whole pixels, ends on half pixels; no width: a fill
//   L<width> path        a stroke; no width: a fill
//   N<s|f> path          the cell filled, with this left out
//   V<s|f>,<left>,<right> path   powerline shapes, with room for the line's edge
// In F, "a~b" is a + b*p, where p is .15 of the cell's width, in its own direction.
import { createRequire } from 'node:module'
import { readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

const modules = resolve(process.argv[2])
const { transpile } = createRequire(join(modules, 'x.js'))('typescript')
const dir = join(modules, '@xterm/addon-webgl/src/customGlyphs')
const ts = ['Types.ts', 'CustomGlyphDefinitions.ts'].map((f) => readFileSync(join(dir, f), 'utf8')).join('\n')
const js = transpile(ts.replace(/^import .*$/gm, ''), { module: 1, target: 9 })
const mod = { exports: {} }
new Function('module', 'exports', js)(mod, mod.exports)
const glyphs = mod.exports.customGlyphDefinitions

const num = (v) => String(Number(v.toFixed(4)))

/** Only M, L, Q, C and Z, absolute */
function plain(d) {
  const out = []
  let [x, y, cx, cy, last] = [0, 0, 0, 0, '']
  const curve = (...c) => {
    out.push(`C${c.map(num).join(',')}`)
    ;[cx, cy, x, y] = [c[2], c[3], c[4], c[5]]
  }
  for (const step of d.split(' ').filter(Boolean)) {
    const op = step[0]
    // Like xterm.js, deaf to a Z that sticks to the last number
    const a = step.slice(1).split(',').map(parseFloat)
    if (op === 'Z') out.push('Z')
    else if (op === 'M' || op === 'L' || op === 'H' || op === 'V') {
      // As xterm.js has it: a point with an empty coordinate is skipped
      if (op !== 'H' && op !== 'V' && step.slice(1).split(',').some((n) => n === '')) continue
      if (op !== 'V') x = a[0]
      if (op !== 'H') y = op === 'V' ? a[0] : a[1]
      ;[cx, cy] = [x, y]
      out.push(`${op === 'M' ? 'M' : 'L'}${num(x)},${num(y)}`)
    } else if (op === 'Q' || op === 'T') {
      if (op === 'Q') [cx, cy] = a
      else [cx, cy] = last === 'Q' || last === 'T' ? [2 * x - cx, 2 * y - cy] : [x, y]
      ;[x, y] = a.slice(-2)
      out.push(`Q${[cx, cy, x, y].map(num).join(',')}`)
    } else if (op === 'C') curve(...a)
    else if (op === 'A') arc(a, x, y, curve)
    else throw new Error(`unknown step ${step}`)
    last = op
  }
  return out.join(' ')
}

/** An unrotated SVG arc as curves of a quarter turn at most */
function arc([rx, ry, , large, sweep, x2, y2], x1, y1, curve) {
  const [dx, dy] = [(x1 - x2) / 2 / rx, (y1 - y2) / 2 / ry]
  const grow = Math.max(1, Math.hypot(dx, dy))
  ;[rx, ry] = [rx * grow, ry * grow]
  const [ux, uy] = [dx / grow, dy / grow]
  const len = ux * ux + uy * uy
  const k = (large === sweep ? -1 : 1) * Math.sqrt(Math.max(0, (1 - len) / len))
  const [ox, oy] = [k * uy, -k * ux]
  const [mx, my] = [ox * rx + (x1 + x2) / 2, oy * ry + (y1 + y2) / 2]
  const from = Math.atan2(uy - oy, ux - ox)
  let turn = Math.atan2(-uy - oy, -ux - ox) - from
  if (!sweep && turn > 0) turn -= 2 * Math.PI
  if (sweep && turn < 0) turn += 2 * Math.PI
  const n = Math.max(1, Math.ceil(Math.abs(turn) / (Math.PI / 2) - 1e-6))
  const t = (4 / 3) * Math.tan(turn / n / 4)
  for (let i = 0; i < n; i++) {
    const [a, b] = [from + (turn * i) / n, from + (turn * (i + 1)) / n]
    const p = (c, s) => [mx + rx * c, my + ry * s]
    curve(
      ...p(Math.cos(a) - t * Math.sin(a), Math.sin(a) + t * Math.cos(a)),
      ...p(Math.cos(b) + t * Math.sin(b), Math.sin(b) - t * Math.cos(b)),
      ...p(Math.cos(b), Math.sin(b)),
    )
  }
}

/** Paths that shift with p: each number as what it is at 0 and what p adds */
function shifting(f) {
  const [a, b] = [f(0, 0), f(1, 1)].map((d) => plain(d).split(' '))
  return a
    .map((step, i) => {
      if (step === 'Z') return step
      const [m, n] = [step, b[i]].map((s) => s.slice(1).split(',').map(Number))
      return step[0] + m.map((v, j) => (v === n[j] ? num(v) : `${num(v)}~${num(n[j] - v)}`)).join(',')
    })
    .join(' ')
}

const width = (p) => (p.strokeWidth === undefined ? '' : p.strokeWidth)
const vector = (v) => ['f', 's'][v.type]
const kinds = [
  (p) => `B ${p.data.map((b) => [b.x, b.y, b.w, b.h].map(num).join(',')).join(' ')}`,
  (p) => `P ${p.data.map((r) => r.join('')).join('/')}`,
  (p) => `F${width(p)} ${typeof p.data === 'function' ? shifting(p.data) : plain(p.data)}`,
  (p) => `L${width(p)} ${plain(p.data)}`,
  (p) => `N${vector(p.data)} ${plain(p.data.d)}`,
  (p) => `V${vector(p.data)},${p.data.leftPadding ?? 0},${p.data.rightPadding ?? 0} ${plain(p.data.d)}`,
]
const part = (p) => (p.clipPath ? `C${plain(p.clipPath)};` : '') + kinds[p.type](p)

const lines = Object.entries(glyphs)
  .map(([c, def]) => [c.codePointAt(0), [def].flat()])
  // Braille follows from its code
  .filter(([, parts]) => parts.every((p) => p.type !== 6))
  .sort((a, b) => a[0] - b[0])
  .map(([code, parts]) => `${code.toString(16)} ${parts.map(part).join('|')}`)
writeFileSync(new URL('../assets/glyphs.txt', import.meta.url), lines.join('\n') + '\n')
console.log(`${lines.length} glyphs`)
