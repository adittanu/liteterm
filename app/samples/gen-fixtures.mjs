// Writes fixtures.json: one made-up data set for the tests and for pictures
// of the interface. Names and addresses are invented (RFC 5737).
import { writeFileSync } from 'node:fs'
const NOW = Date.parse('2026-12-23T10:00:00Z')
const MIN = 60_000, HOUR = 60 * MIN, DAY = 24 * HOUR
const iso = (ago) => new Date(NOW - ago).toISOString()

const team = 'team-nusantara'
const groups = [
  { id: 1, name: 'Production', sort: 0, team_id: null },
  { id: 2, name: 'Staging', sort: 1, team_id: null },
  { id: 3, name: 'Homelab', sort: 2, team_id: null },
  { id: 4, name: 'Shared infra', sort: 3, team_id: team },
]
let id = 0
const host = (o) => ({
  id: ++id, group_id: null, label: '', address: '', port: 22, username: 'root',
  auth_method: 'key', password_saved: false, has_password: false, key_path: null,
  credential_id: null, credential_name: null, os: null, sort: id, last_used_at: null,
  jump_host_id: null, startup_command: null, agent_forwarding: false,
  protocol: 'ssh', baud_rate: null, team_id: null, ...o,
})
const hosts = [
  host({ label: 'web-01', address: '192.0.2.10', username: 'deploy', group_id: 1, os: 'ubuntu', last_used_at: NOW - 4 * MIN, credential_id: 1, credential_name: 'Deploy key' }),
  host({ label: 'web-02', address: '192.0.2.11', username: 'deploy', group_id: 1, os: 'ubuntu', last_used_at: NOW - 3 * HOUR, credential_id: 1, credential_name: 'Deploy key' }),
  host({ label: 'db-primary', address: 'db.example.com', username: 'postgres', port: 2222, group_id: 1, os: 'debian', last_used_at: NOW - 2 * DAY, jump_host_id: 1, startup_command: 'cd /var/lib/postgresql', agent_forwarding: true }),
  host({ label: 'staging-api', address: '198.51.100.20', username: 'ubuntu', group_id: 2, os: 'ubuntu', last_used_at: NOW - 9 * DAY, auth_method: 'password', has_password: true, password_saved: true }),
  host({ label: 'staging-worker', address: '198.51.100.21', username: 'ubuntu', group_id: 2, os: 'alpine' }),
  host({ label: 'nas', address: '192.0.2.50', username: 'admin', group_id: 3, os: 'debian', auth_method: 'password', has_password: true, password_saved: true, last_used_at: NOW - 30 * DAY }),
  host({ label: 'raspberry pi', address: '192.0.2.51', username: 'pi', group_id: 3, os: 'raspbian' }),
  host({ label: 'macbook', address: 'macbook.local', username: 'sari', os: 'macos', auth_method: 'agent', last_used_at: NOW - 6 * HOUR }),
  host({ label: 'core-switch', address: '192.0.2.1', username: '', port: 23, protocol: 'telnet' }),
  host({ label: 'router console', address: '/dev/ttyUSB0', username: '', protocol: 'serial', baud_rate: 115200 }),
  host({ label: 'bastion', address: 'bastion.example.net', username: 'ops', group_id: 4, os: 'fedora', team_id: team, last_used_at: NOW - 26 * HOUR }),
  host({ label: 'k8s-node-a', address: '203.0.113.31', username: 'core', group_id: 4, os: 'arch', team_id: team }),
]
const credentials = [
  { id: 1, name: 'Deploy key', username: 'deploy', auth_method: 'key', password_saved: false, has_password: false, key_path: '~/.ssh/id_ed25519', team_id: null, key_stored: false },
  { id: 2, name: 'Admin password', username: 'admin', auth_method: 'password', password_saved: true, has_password: true, key_path: null, team_id: null, key_stored: false },
  { id: 3, name: 'Ops team key', username: 'ops', auth_method: 'key', password_saved: false, has_password: false, key_path: null, team_id: team, key_stored: true },
  { id: 4, name: 'SSH agent', username: 'sari', auth_method: 'agent', password_saved: false, has_password: false, key_path: null, team_id: null, key_stored: false },
]
const snippets = [
  { id: 1, name: 'Disk usage', command: 'df -h | sort -k5 -r', sort: 0, team_id: null },
  { id: 2, name: 'Tail service log', command: 'journalctl -u {{service}} -f --since "{{since:10 min ago}}"', sort: 1, team_id: null },
  { id: 3, name: 'Update packages', command: 'sudo apt update && sudo apt upgrade -y', sort: 2, team_id: null },
  { id: 4, name: 'Restart deployment', command: 'kubectl rollout restart deploy/{{name}} -n {{namespace:default}}', sort: 3, team_id: team },
]
const note = (id, title, body, ago, o = {}) => ({
  id, title, body, pinned: false, tags: [], created_at: iso(ago + DAY), updated_at: iso(ago),
  host_id: null, sort: id, archived: false, team_id: null, ...o,
})
const notes = [
  note(1, 'Deploy checklist', '# Deploy checklist\n\nBefore every release, **in this order**:\n\n- [x] Run the test suite\n- [x] Back up the database\n- [ ] Put `web-02` in maintenance\n- [ ] Watch the logs for *10 minutes*\n\n## Rollback\n\n1. Check out the last tag\n2. Restart the service\n\n```bash\ngit checkout v1.13.0\nsudo systemctl restart app\n```\n\n> Tell the team before a rollback.\n\n| Server | Role |\n| --- | --- |\n| web-01 | live |\n| web-02 | standby |\n\nSee [the runbook](https://example.com/runbook).\n\n#ops #release', 12 * MIN, { pinned: true, tags: ['ops', 'release'], host_id: 1 }),
  note(2, 'Postgres tuning', 'shared_buffers = 4GB\nwork_mem = 64MB\n\nRestart needed after changing `shared_buffers`.\n\n#database', 5 * HOUR, { tags: ['database'], host_id: 3 }),
  note(3, 'Homelab IP list', '- nas: 192.0.2.50\n- pi: 192.0.2.51\n- switch: 192.0.2.1\n\n#homelab', 3 * DAY, { tags: ['homelab'] }),
  note(4, 'On-call handover', 'Alerts from the last week and what is still open.\n\n#ops', 6 * DAY, { tags: ['ops'], team_id: team }),
  note(5, 'Ideas', 'Automate certificate renewal.', 40 * DAY),
  note(6, 'Old migration plan', 'Done in October.', 70 * DAY, { archived: true }),
]
const fwd = (id, host_id, name, kind, local_port, remote_host, remote_port, o = {}) => ({
  id, host_id, name, kind, local_port, remote_host, remote_port, auto_start: false, team_id: null, ...o,
})
const forwards = [
  fwd(1, 3, 'Production database', 'local', 5433, 'localhost', 5432, { auto_start: true }),
  fwd(2, 1, 'Webhook to laptop', 'remote', 3000, 'localhost', 8080),
  fwd(3, 11, 'Office proxy', 'dynamic', 1080, '', 0, { team_id: team }),
]
const f = (name, kind, size, ago, permissions) => ({ name, kind, size, mtime: Math.floor((NOW - ago) / 1000), permissions })
const localFiles = [
  f('Documents', 'dir', 4096, 2 * DAY, 0o755), f('Downloads', 'dir', 4096, 3 * HOUR, 0o755),
  f('Projects', 'dir', 4096, 20 * MIN, 0o755), f('.ssh', 'dir', 4096, 30 * DAY, 0o700),
  f('backup.tar.gz', 'file', 734003200, 5 * DAY, 0o644), f('notes.md', 'file', 2310, 50 * MIN, 0o644),
  f('photo.png', 'file', 1840221, 12 * DAY, 0o644), f('todo.txt', 'file', 312, DAY, 0o644),
]
const remoteFiles = [
  f('current', 'symlink', 24, 4 * HOUR, 0o777), f('releases', 'dir', 4096, 4 * HOUR, 0o755),
  f('shared', 'dir', 4096, 60 * DAY, 0o755), f('.bashrc', 'file', 3771, 200 * DAY, 0o644),
  f('app.log', 'file', 18250112, 2 * MIN, 0o640), f('deploy.sh', 'file', 1532, 9 * DAY, 0o755),
  f('docker-compose.yml', 'file', 2048, 33 * DAY, 0o644), f('.env', 'file', 412, 33 * DAY, 0o600),
]
const E = '\x1b['
const prompt = `${E}1;32mdeploy@web-01${E}0m:${E}1;34m~/app${E}0m$ `
const terminal = [
  `Welcome to Ubuntu 24.04.3 LTS (GNU/Linux 6.8.0-90-generic x86_64)`, ``,
  `Last login: Wed Dec 23 09:41:07 2026 from 192.0.2.77`,
  `${prompt}ls -la --color`,
  `total 48`,
  `drwxr-xr-x  6 deploy deploy  4096 Dec 23 06:02 ${E}1;34m.${E}0m`,
  `lrwxrwxrwx  1 deploy deploy    24 Dec 23 06:02 ${E}1;36mcurrent${E}0m -> ${E}1;34mreleases/v1.14.0${E}0m`,
  `-rwxr-xr-x  1 deploy deploy  1532 Dec 14 10:00 ${E}1;32mdeploy.sh${E}0m`,
  `drwxr-xr-x  8 deploy deploy  4096 Dec 23 06:02 ${E}1;34mreleases${E}0m`,
  `${prompt}git status --short`,
  ` ${E}31mM${E}0m src/main.rs`, `${E}32mA${E}0m  src/theme.rs`, `${E}31m??${E}0m notes.md`,
  `${prompt}./status`,
  `┌──────────┬────────┬──────────┐`,
  `│ ${E}1mservice${E}0m  │ ${E}1mstate${E}0m  │ ${E}1muptime${E}0m   │`,
  `├──────────┼────────┼──────────┤`,
  `│ api      │ ${E}42;30m  up  ${E}0m │ 12d 4h   │`,
  `│ worker   │ ${E}43;30m slow ${E}0m │ 3h 12m   │`,
  `│ mailer   │ ${E}41;97m down ${E}0m │ -        │`,
  `└──────────┴────────┴──────────┘`,
  `${E}3mitalic${E}0m ${E}4munderline${E}0m ${E}7minverse${E}0m ${E}2mdim${E}0m ${E}9mstrike${E}0m ${E}38;5;208m256-color${E}0m ${E}38;2;120;180;255mtruecolor${E}0m`,
  Array.from({ length: 8 }, (_, i) => `${E}4${i}m   `).join('') + `${E}0m`,
  Array.from({ length: 8 }, (_, i) => `${E}10${i}m   `).join('') + `${E}0m`,
  `日本語 ✓ 100% █▓▒░ 🚀`,
  prompt,
].join('\r\n')

const settings = {
  theme: 'dark', terminalFontSize: 13, confirmDeleteFile: true, autoSudoPassword: true,
  autoReconnect: true, notifyCommandDone: true, keepAwake: true, autosuggest: true,
  autosuggestImport: true, keybindings: {}, hostsLayout: 'modern',
}
const teams = [{ id: team, name: 'Nusantara Ops', role: 'owner', epoch: 2 }]
const parsed = (alias, hostname, user, o = {}) => ({
  alias, hostname, port: 22, user, identity_file: '~/.ssh/id_ed25519', group: null, exists: false,
  password: null, key_pem: null, key_passphrase: null, ...o,
})
const commands = {
  list_hosts: hosts, list_groups: groups, list_credentials: credentials, list_snippets: snippets,
  list_notes: notes, list_forwards: forwards, list_active_forwards: [1], get_settings: settings,
  list_teams: teams,
  list_known_hosts: [
    ['192.0.2.10:22', 'ssh-ed25519', 40], ['192.0.2.11:22', 'ssh-ed25519', 39], ['[db.example.com]:2222', 'ecdsa-sha2-nistp256', 12], ['bastion.example.net:22', 'rsa-sha2-512', 3],
  ].map(([host, key_type, d], i) => ({
    host, key_type, public_key: `AAAAC3NzaC1lZDI1NTE5AAAAIExample${i}ExampleExampleExampleExampleExample${i}`,
    fingerprint: `SHA256:${'Zk3uQx7PbN0tVw9RrYc1LmA5sDf8GhJ2kXeTiOpUa4'.slice(i)}${'abcd'.slice(0, i)}`, added_at: iso(d * DAY),
  })),
  list_session_logs: [
    [1, 'web-01', 'deploy', '192.0.2.10', 34 * MIN, null], [8, 'macbook', 'sari', 'macbook.local', 6 * HOUR, 5 * HOUR],
    [2, 'web-02', 'deploy', '192.0.2.11', 27 * HOUR, 26.5 * HOUR], [3, 'db-primary', 'postgres', 'db.example.com', 2 * DAY, 2 * DAY - 40 * MIN],
    [null, 'old-server', 'root', '203.0.113.9', 9 * DAY, 9 * DAY - 90_000],
  ].map(([host_id, label, username, address, a, b], i) => ({ id: 50 - i, host_id, label, username, address, started_at: iso(a), ended_at: b === null ? null : iso(b) })),
  cloud_status: { state: 'ready', email: 'sari@example.com', syncing: false, lastSyncAt: NOW - 2 * MIN, error: null, pending: 0 },
  cloud_teams: {
    safetyCode: '48213 90457 11862 73509', teams,
    invites: [{ id: 'inv-1', teamName: 'Studio Dev', invitedBy: 'budi@example.com', role: 'editor', expiresAt: iso(-5 * DAY), accepted: false }],
  },
  cloud_team_detail: {
    members: [
      { userId: 'u1', email: 'sari@example.com', role: 'owner', isMe: true },
      { userId: 'u2', email: 'budi@example.com', role: 'editor', isMe: false },
      { userId: 'u3', email: 'tono@example.com', role: 'viewer', isMe: false },
    ],
    pending: [
      { id: 'p1', email: 'wati@example.com', role: 'editor', expiresAt: iso(-6 * DAY), accepted: true, safetyCode: '10934 55720 88314 26107' },
      { id: 'p2', email: 'agus@example.com', role: 'viewer', expiresAt: iso(-3 * DAY), accepted: false, safetyCode: null },
    ],
  },
  check_update: { available: false, currentVersion: '1.14.0', latestVersion: '1.14.0', releaseUrl: null, notes: null, asset: null, autoInstall: true, installMethod: 'installer' },
  list_serial_ports: [{ name: '/dev/ttyUSB0', description: 'USB serial adapter' }],
  history_list: ['ls -la', 'git status --short', 'sudo systemctl restart app', './deploy.sh production'],
  keygen_defaults: { name: 'id_ed25519_2', comment: 'sari@laptop', dir: '/home/sari/.ssh' },
  local_drives: ['/'], local_list: localFiles,
  local_places: [{ label: 'Home', path: '/home/sari' }, { label: 'Desktop', path: '/home/sari/Desktop' }, { label: 'Documents', path: '/home/sari/Documents' }, { label: 'Downloads', path: '/home/sari/Downloads' }],
  sftp_list: remoteFiles, sftp_home: '/home/deploy',
  import_ssh_preview: { config_found: true, known_host_count: 7, hosts: [parsed('gateway', '203.0.113.5', 'admin'), parsed('build-box', 'build.example.com', 'ci', { port: 2200 }), parsed('web-01', '192.0.2.10', 'deploy', { exists: true })] },
  history_import: 0, resolve_host: ['192.0.2.10'], clipboard_text: null,
}
writeFileSync(new URL('./fixtures.json', import.meta.url), JSON.stringify({ now: NOW, homeDir: '/home/sari', version: '1.14.0', commands, terminal }, null, 1) + '\n')
