// The made-up server behind the page's own quick connect. It answers a few
// commands from the text below; nothing is sent anywhere.
import { THEMES } from '../../data/themes'

export interface Line {
  text: string
  /** One of the terminal palette's colours, by its number; none is the normal text */
  color?: number
}

export interface Answer {
  lines: Line[]
  clear?: boolean
  exit?: boolean
  theme?: string
  go?: string
}

const l = (text: string, color?: number): Line => ({ text, color })

const FILES: Record<string, Line[]> = {
  'README.md': [
    l('# This server', 12),
    l('It only exists on this page. The app connects to real ones.'),
    l('Try: tail app.log, ./deploy.sh, theme, neofetch'),
  ],
  'app.log': [
    l('GET /health 200 2ms', 2),
    l('GET /api/hosts 200 14ms', 2),
    l('POST /api/login 401 58ms', 3),
    l('POST /api/login 200 61ms', 2),
    l('GET /api/notes 304 5ms', 6),
  ],
  'deploy.sh': [l('#!/bin/sh', 8), l('echo "Building…"; echo "Restarting api…"; echo "Done."')],
}

/** Newest first, for the grey suggestions */
export const HISTORY = [
  'tail app.log',
  './deploy.sh',
  'cat README.md',
  'theme claude',
  'neofetch',
  'uptime',
  'ls',
  'help',
  'download',
  'exit',
]

export function answer(input: string, host: string, user: string): Answer {
  const words = input.trim().split(/\s+/)
  const [cmd, ...args] = words
  const say = (...lines: Line[]): Answer => ({ lines })
  switch (cmd) {
    case '':
      return say()
    case 'help':
      return say(
        l('ls, cat, tail, ./deploy.sh, uptime, whoami, hostname, date, echo, clear'),
        l('theme      the nine themes of the app'),
        l('neofetch   this server, in short'),
        l('download   get LiteTerm'),
        l('exit       close the connection (Ctrl+D)'),
      )
    case 'ls':
      return say(l('README.md   app.log'), l('deploy.sh', 10))
    case 'cat':
    case 'tail':
    case 'less': {
      const name = args.filter((a) => !a.startsWith('-')).pop()
      if (!name) return say(l(`${cmd}: which file? Try README.md`))
      return FILES[name] ? say(...FILES[name]) : say(l(`${cmd}: ${name}: No such file or directory`, 1))
    }
    case './deploy.sh':
    case 'sh':
      return say(l('Building…'), l('Restarting api…'), l('Done.', 2))
    case 'uptime':
      return say(l(' 10:42:07 up 41 days,  3:12,  1 user,  load average: 0.08, 0.11, 0.09'))
    case 'whoami':
      return say(l(user))
    case 'hostname':
      return say(l(host))
    case 'pwd':
      return say(l(`/home/${user}`))
    case 'date':
      return say(l(new Date().toString()))
    case 'echo':
      return say(l(args.join(' ').replace(/^(["'])(.*)\1$/, '$2')))
    case 'history':
      return say(...[...HISTORY].reverse().map((h, i) => l(`${String(i + 1).padStart(4)}  ${h}`)))
    case 'neofetch':
      return say(
        l(`${user}@${host}`, 2),
        l('─'.repeat(user.length + host.length + 1), 8),
        l('OS        a few lines of TypeScript'),
        l('Uptime    since you opened this page'),
        l('Shell     smaller than bash'),
        l('Client    LiteTerm, almost'),
      )
    case 'theme': {
      const wanted = args.join(' ').toLowerCase()
      const found = wanted && THEMES.find((t) => t.id === wanted.replace(/\s+/g, '-') || t.name.toLowerCase() === wanted)
      if (found) return { lines: [l(`Theme: ${found.name}`, 4)], theme: found.id }
      return say(...(wanted ? [l(`No theme called ${wanted}. There are:`, 1)] : [l('theme <name>, with one of:')]), l(THEMES.map((t) => t.id).join('  '), 6))
    }
    case 'download':
      return { lines: [], exit: true, go: '#platforms' }
    case 'clear':
      return { lines: [], clear: true }
    case 'exit':
    case 'logout':
      return { lines: [], exit: true }
    case 'sudo':
      return say(l(`${user} is not in the sudoers file. This incident will be reported.`, 1))
    case 'rm':
      return say(l('rm: this server is one sentence long, please leave it alone', 3))
    case 'vim':
    case 'nano':
    case 'vi':
      return say(l(`${cmd}: works in the app; here you would never get out`, 3))
    default:
      return say(l(`${cmd}: command not found. Type help.`, 1))
  }
}
