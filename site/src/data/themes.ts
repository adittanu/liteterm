// The app's nine themes (app/src/theme/data.rs): the swatches its settings page
// shows, and the terminal palette of each.

export interface Theme {
  id: string
  name: string
  /** Background, surface, text, accent, status */
  swatches: string[]
  bg: string
  fg: string
  cursor: string
  /** Black to white, then the bright eight */
  ansi: string[]
}

export const THEMES: Theme[] = [
  {
    id: 'dark',
    name: 'Dark',
    swatches: ['#090c11', '#1e2029', '#e8e8ee', '#6c8cff', '#5fd49a'],
    bg: '#282c34',
    fg: '#dcdfe4',
    cursor: '#a3b3cc',
    ansi: ['#282c34', '#e06c75', '#98c379', '#e5c07b', '#61afef', '#c678dd', '#56b6c2', '#dcdfe4', '#5a6374', '#e06c75', '#98c379', '#e5c07b', '#61afef', '#c678dd', '#56b6c2', '#dcdfe4'],
  },
  {
    id: 'light',
    name: 'Light',
    swatches: ['#f2f3f5', '#ffffff', '#26262e', '#4a6ee0', '#22854f'],
    bg: '#f2f3f5',
    fg: '#1c1c24',
    cursor: '#4a6ee0',
    ansi: ['#48485a', '#c73838', '#1d8a54', '#a06a10', '#2b5fd9', '#8a3fc7', '#0f7d8c', '#b0b0c0', '#7a7a8c', '#e04a4a', '#28a862', '#c08020', '#4a7ae8', '#a55fd9', '#1f9aa8', '#e8e8f0'],
  },
  {
    id: 'catppuccin-mocha',
    name: 'Catppuccin Mocha',
    swatches: ['#1e1e2e', '#313244', '#cdd6f4', '#89b4fa', '#a6e3a1'],
    bg: '#1e1e2e',
    fg: '#cdd6f4',
    cursor: '#f5e0dc',
    ansi: ['#45475a', '#f38ba8', '#a6e3a1', '#f9e2af', '#89b4fa', '#f5c2e7', '#94e2d5', '#bac2de', '#585b70', '#f38ba8', '#a6e3a1', '#f9e2af', '#89b4fa', '#f5c2e7', '#94e2d5', '#a6adc8'],
  },
  {
    id: 'catppuccin-latte',
    name: 'Catppuccin Latte',
    swatches: ['#eff1f5', '#ffffff', '#4c4f69', '#1e66f5', '#40a02b'],
    bg: '#eff1f5',
    fg: '#4c4f69',
    cursor: '#dc8a78',
    ansi: ['#5c5f77', '#d20f39', '#40a02b', '#df8e1d', '#1e66f5', '#8839ef', '#179299', '#acb0be', '#6c6f85', '#d20f39', '#40a02b', '#df8e1d', '#1e66f5', '#8839ef', '#179299', '#acb0be'],
  },
  {
    id: 'vscode-dark',
    name: 'VS Code Dark',
    swatches: ['#1f1f1f', '#2d2d2d', '#cccccc', '#0078d4', '#23d18b'],
    bg: '#1f1f1f',
    fg: '#cccccc',
    cursor: '#23d18b',
    ansi: ['#3a3a3a', '#f14c4c', '#23d18b', '#f5f543', '#3b8eea', '#d670d6', '#29b8db', '#e5e5e5', '#666666', '#f14c4c', '#23d18b', '#f5f543', '#3b8eea', '#d670d6', '#29b8db', '#e5e5e5'],
  },
  {
    id: 'cursor-dark',
    name: 'Cursor Dark',
    swatches: ['#141414', '#232323', '#e0e0e0', '#5ab0ff', '#56d364'],
    bg: '#141414',
    fg: '#dcdcdc',
    cursor: '#5ab0ff',
    ansi: ['#3c3c3c', '#f97583', '#4ec98a', '#e8c468', '#5ab0ff', '#c792ea', '#56b6c2', '#d0d0d0', '#6a6a6a', '#ff8b95', '#6fdc9f', '#f5d98a', '#7ec2ff', '#dab3f5', '#7ad0dc', '#f0f0f0'],
  },
  {
    id: 'notion',
    name: 'Notion',
    swatches: ['#ffffff', '#f7f7f5', '#37352f', '#2383e2', '#448361'],
    bg: '#ffffff',
    fg: '#37352f',
    cursor: '#2383e2',
    ansi: ['#4b4b47', '#e03e3e', '#448361', '#d9730d', '#2383e2', '#9065b0', '#0f7b8a', '#c8c7c2', '#787774', '#ff5c5c', '#559a74', '#eb8a2f', '#4a99ec', '#a678c4', '#2a97a6', '#ecece9'],
  },
  {
    id: 'claude',
    name: 'Claude',
    swatches: ['#f5f4ee', '#efede4', '#3d3d3a', '#d97757', '#7d9a68'],
    bg: '#262624',
    fg: '#f5f4ee',
    cursor: '#d97757',
    ansi: ['#46464a', '#e0705f', '#8fb573', '#d6a756', '#7ba3cc', '#c594a8', '#77b3b8', '#c8c6bc', '#6b6a64', '#ec8776', '#a3c788', '#e6ba6e', '#8fb3d9', '#d3a8ba', '#8ac2c7', '#eeece4'],
  },
  {
    id: 'linear-dark',
    name: 'Linear Dark',
    swatches: ['#08090a', '#1c1d1f', '#f7f8f8', '#5e6ad2', '#4cb782'],
    bg: '#08090a',
    fg: '#f7f8f8',
    cursor: '#5e6ad2',
    ansi: ['#2a2c2f', '#ec5d5e', '#4cb782', '#f2c94c', '#7a86e0', '#a682ff', '#4cc3d9', '#c9ced4', '#5c6068', '#f07273', '#5fce94', '#f5d56e', '#8d97ea', '#b69aff', '#66d0e4', '#eef0f2'],
  },
]
