// The theme editor's preview and controls, wired by ThemeEditor.vue. Loaded only in the browser: drawing needs a
// canvas, and a shared theme travels in the URL hash.
// Mirrors the defaults and ranges of dlmp.set_ui_theme. Keep in step with the server's theme.
const DEFAULTS = {
  show_chat: true,
  show_nametags: true,
  show_corner_label: true,
  show_player_list: true,
  show_player_list_ping: true,
  show_announcement: true,
  show_countdown: true,
  show_status: true,
  show_kill_feed: true,
  show_gauges: true,
  show_speedometer: false,
  mode_radar: 'core',
  mode_health: 'core',
  mode_armor: 'core',
  mode_breath: 'core',
  mode_money: 'core',
  mode_weapon: 'core',
  mode_wanted: 'core',
  mode_zone_name: 'core',
  mode_vehicle_name: 'hidden',
  mode_clock: 'core',
  mode_radio: 'core',
  place_radar: 'bottom_left',
  place_health: 'top_right',
  place_armor: 'top_right',
  place_breath: 'top_right',
  place_money: 'top_right',
  place_weapon: 'top_right',
  place_wanted: 'top_right',
  place_zone_name: 'bottom_right',
  place_vehicle_name: 'bottom_right',
  place_clock: 'top_right',
  place_radio: 'bottom_left',
  scale_radar: 1,
  scale_health: 1,
  scale_armor: 1,
  scale_breath: 1,
  scale_money: 1,
  scale_weapon: 1,
  scale_wanted: 1,
  scale_zone_name: 1,
  scale_vehicle_name: 1,
  scale_clock: 1,
  scale_radio: 1,
  font_money: 'strong',
  hud_show: 'context',
  hud_arrangement: 'column',
  radar_shape: 'rect_bevel',
  radar_zoom: 1,
  radar_zoom_out: true,
  radar_rotation: 'camera',
  radar_frame: 4,
  radar_frame_gradient: 'none',
  color_radar_frame: 0x03040a,
  color_radar_frame_end: 0xb548ff,
  speed_unit: 'kmh',
  label: '',
  label_accent: '',
  label_note: '',
  style_kill_feed: 'rail',
  style_status: 'rail',
  style_countdown: 'chip',
  style_game_hud: 'rail',
  voice_place: 'bottom',
  font: 'sans',
  font_size: 18,
  chat_rows: 10,
  chat_width: 0.42,
  opacity: 0.72,
  glow: 1,
  color_text: 0xf2f4ff,
  color_name: 0x7db4ff,
  color_time: 0xa4a9c4,
  color_line: 0x009dff,
  color_accent: 0xb548ff,
  color_panel: 0x03040a,
  color_icon: 0xf2f4ff,
  color_health: 0xb548ff,
  color_armor: 0xf2f4ff,
  color_breath: 0x009dff,
  color_money: 0x6be38a,
}
// A shared link carries only what differs from the defaults, so it names the defaults it differs from. A link without
// `v` was made before the context HUD and differs from these older ones.
const LINK_VERSION = 2
const LINK_V1_DEFAULTS = {
  mode_clock: 'hidden',
  hud_show: 'always',
  hud_arrangement: 'game',
  radar_shape: 'circle',
}
const PRESETS = {
  DarqlineMP: {},
  Sunset: {
    color_text: 0xfff3e6,
    color_name: 0xffc27a,
    color_time: 0xa8948a,
    color_line: 0xffb347,
    color_accent: 0xff4d6d,
    color_panel: 0x140a08,
    color_health: 0xff4d6d,
    glow: 0.8,
  },
  Drift: {
    color_text: 0xeffff9,
    color_name: 0x6ff0d8,
    color_time: 0x86a69e,
    color_line: 0x00e5c8,
    color_accent: 0xb6ff3c,
    color_panel: 0x03100e,
    color_health: 0xb6ff3c,
    opacity: 0.7,
  },
  Combat: {
    color_text: 0xffffff,
    color_name: 0xff8c82,
    color_time: 0xa09494,
    color_line: 0xff3b30,
    color_accent: 0xff3b30,
    color_panel: 0x0c0505,
    color_health: 0xff3b30,
    opacity: 0.78,
    glow: 0.35,
  },
  Plain: {
    color_text: 0xffffff,
    color_name: 0xd8dae2,
    color_time: 0x9a9ca6,
    color_line: 0xffffff,
    color_accent: 0xb9bcc8,
    color_panel: 0x000000,
    color_health: 0xff3b30,
    opacity: 0.82,
    glow: 0,
  },
}
const COLORS = [
  ['color_text', 'Text', 'messages, names'],
  ['color_name', 'Name in chat', ''],
  ['color_time', 'Secondary', 'time, ids, captions'],
  ['color_line', 'Line start', ''],
  ['color_accent', 'Accent', 'line end, node, group titles'],
  ['color_panel', 'Darkness', 'bands and panels'],
  ['color_icon', 'Kill feed icons', ''],
  ['color_health', 'Health bar', 'on name tags and the built-in health'],
  ['color_armor', 'Armor', 'the built-in armor'],
  ['color_breath', 'Breath', 'the built-in breath'],
  ['color_money', 'Money', 'the built-in money'],
  ['color_radar_frame', 'Radar frame', 'the built-in radar'],
  ['color_radar_frame_end', 'Radar frame end', 'where its gradient ends'],
]
const RANGES = {
  opacity: ['Darkness', 0, 1, 0.01, '#look'],
  glow: ['Line glow', 0, 1, 0.05, '#look'],
  font_size: ['Font size', 10, 48, 1, '#text'],
  chat_rows: ['Rows', 1, 40, 1, '#chat'],
  chat_width: ['Width', 0.1, 1, 0.01, '#chat'],
  radar_frame: ['Frame width', 0, 8, 1, '#radar'],
  radar_zoom: ['Range', 0.5, 2, 0.05, '#radar-view'],
}
const SHOWS = [
  ['show_chat', 'Chat'],
  ['show_nametags', 'Name tags'],
  ['show_corner_label', 'Corner label'],
  ['show_player_list', 'Player list'],
  ['show_player_list_ping', 'Ping in the player list'],
  ['show_announcement', 'Announcement'],
  ['show_countdown', 'Countdown'],
  ['show_status', 'Status lines'],
  ['show_kill_feed', 'Kill feed'],
  ['show_gauges', 'Stat gauges'],
  ['show_speedometer', 'Speedometer'],
]
const STYLES = [
  ['style_kill_feed', 'Kill feed look'],
  ['style_status', 'Status lines look'],
  ['style_countdown', 'Countdown look'],
  ['style_game_hud', 'Built-in game HUD look'],
]
// The components of the game's own HUD, top to bottom as a place stacks them, and the places they can stand in.
const HUD_COMPONENTS = [
  ['clock', 'Clock'],
  ['money', 'Money'],
  ['health', 'Health'],
  ['armor', 'Armor'],
  ['breath', 'Breath'],
  ['weapon', 'Weapon'],
  ['wanted', 'Wanted'],
  ['zone_name', 'Zone name'],
  ['vehicle_name', 'Vehicle name'],
  ['radio', 'Radio station'],
  ['radar', 'Radar'],
]
// Who draws a component: the game, the built-in UI, or nobody.
const HUD_MODES = [
  ['game', 'Game'],
  ['core', 'Built-in'],
  ['hidden', 'Hidden'],
]
const HUD_PLACES = [
  ['top_left', 'Top left'],
  ['top_center', 'Top center'],
  ['top_right', 'Top right'],
  ['bottom_left', 'Bottom left'],
  ['bottom_center', 'Bottom center'],
  ['bottom_right', 'Bottom right'],
]
const TEXTS = [
  'speed_unit',
  'voice_place',
  'label',
  'label_accent',
  'label_note',
  'radar_shape',
  'radar_frame_gradient',
  'font_money',
  'hud_show',
  'hud_arrangement',
  'radar_rotation',
]
// The fields of TEXTS that are a choice, with what they may hold.
const CHOICES = {
  speed_unit: ['kmh', 'mph'],
  voice_place: ['bottom', 'top', 'bottom_left', 'bottom_right'],
  radar_shape: ['circle', 'square', 'rect_bevel', 'rect_round'],
  hud_show: ['always', 'context'],
  hud_arrangement: ['game', 'column'],
  radar_rotation: ['camera', 'north'],
  radar_frame_gradient: ['none', 'vertical', 'horizontal', 'diagonal', 'around'],
  font_money: ['strong', 'text', 'mono', 'oxanium', 'teko'],
}
const LOOKS = [
  ['rail', 'Rail'],
  ['chip', 'Cut plate'],
  ['board', 'Board'],
]
const SCREENS = [
  ['world', 'World'],
  ['hud', 'HUD widgets'],
  ['chat', 'Chat open'],
  ['list', 'List dialog'],
  ['input', 'Input dialog'],
  ['table', 'Table dialog'],
  ['score', 'Score table'],
  ['players', 'Player list'],
  ['keys', 'Key bindings'],
  ['chatset', 'Chat settings'],
  ['map', 'Screen map'],
]

let root = null
const $ = (s) => root.querySelector(s)
const clamp = (v, a, b) => Math.min(b, Math.max(a, v))
const toHex = (n) => '#' + n.toString(16).padStart(6, '0').toUpperCase()
const lua0x = (n) => '0x' + n.toString(16).padStart(6, '0').toUpperCase()
let game = null,
  g = null
let T = { ...DEFAULTS },
  screen = 'world',
  scene = 'day',
  custom = null

const rgb = (n, a = 1) => `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${a})`
const mix = (a, b, t) => {
  const f = (s) => Math.round(((a >> s) & 255) + (((b >> s) & 255) - ((a >> s) & 255)) * t)
  return (f(16) << 16) | (f(8) << 8) | f(0)
}
const fontStack = () =>
  T.font === 'mono' ? '"Noto Sans Mono",Consolas,monospace' : '"Exo 2","Segoe UI",system-ui,sans-serif'
const weight = (w) => (T.font === 'mono' ? 400 : w)
const fnt = (w, s) => `${weight(w)} ${s}px ${fontStack()}`
const fs = () => T.font_size

function tw(s, size, w = 400) {
  g.font = fnt(w, size)
  return g.measureText(s).width
}
function text(s, x, y, size, col, o = {}) {
  const { w = 400, a = 1, shadow = true, align = 'left', outline = false } = o
  g.font = fnt(w, size)
  g.textBaseline = 'top'
  g.textAlign = 'left'
  const width = g.measureText(s).width
  if (align === 'right') x -= width
  if (align === 'center') x -= width / 2
  if (outline) {
    // What stands on the bare frame is dark all around, not to one side.
    g.lineJoin = 'round'
    g.lineWidth = 2 * Math.max(1, Math.round(size / 16))
    g.strokeStyle = `rgba(0,0,0,${0.85 * a})`
    g.strokeText(s, x, y)
  } else if (shadow) {
    g.fillStyle = `rgba(0,0,0,${0.8 * a})`
    g.fillText(s, x + 1, y + 1)
  }
  g.fillStyle = rgb(col, a)
  g.fillText(s, x, y)
  return width
}
function band(x0, y0, x1, y1, fl, fr, col, a) {
  a = clamp(a, 0, 1)
  if (fl > 0) {
    const l = g.createLinearGradient(x0 - fl, 0, x0, 0)
    l.addColorStop(0, rgb(col, 0))
    l.addColorStop(1, rgb(col, a))
    g.fillStyle = l
    g.fillRect(x0 - fl, y0, fl, y1 - y0)
  }
  if (x1 > x0) {
    g.fillStyle = rgb(col, a)
    g.fillRect(x0, y0, x1 - x0, y1 - y0)
  }
  if (fr > 0) {
    const l = g.createLinearGradient(x1, 0, x1 + fr, 0)
    l.addColorStop(0, rgb(col, a))
    l.addColorStop(1, rgb(col, 0))
    g.fillStyle = l
    g.fillRect(x1, y0, fr, y1 - y0)
  }
}
function lineGrad(x0, x1, alpha, tail) {
  const L = g.createLinearGradient(x0, 0, x1, 0),
    tf = tail ? clamp(tail / (x1 - x0), 0, 1) : 0
  if (tail) {
    L.addColorStop(0, rgb(T.color_line, 0))
    L.addColorStop(tf, rgb(mix(T.color_line, T.color_accent, tf), alpha))
  } else L.addColorStop(0, rgb(T.color_line, alpha))
  L.addColorStop(1, rgb(T.color_accent, alpha))
  return L
}
function trace(pts, o = {}) {
  const { tail = 0, width = 2, span, plain = false } = o
  const x0 = span ? span[0] : pts[0][0],
    x1 = span ? span[1] : pts[pts.length - 1][0]
  const passes =
    T.glow > 0 && !plain
      ? [
          [width + 10, 0.06 * T.glow],
          [width + 5, 0.16 * T.glow],
          [width, 1],
        ]
      : [[width, 1]]
  g.lineJoin = 'miter'
  g.lineCap = 'butt'
  for (const [w, a] of passes) {
    g.beginPath()
    g.moveTo(pts[0][0], pts[0][1])
    for (const p of pts.slice(1)) g.lineTo(p[0], p[1])
    g.lineWidth = w
    g.strokeStyle = lineGrad(x0, x1, a, tail)
    g.stroke()
  }
}
function node(x, y, r) {
  if (T.glow > 0)
    for (const [m, a] of [
      [2.9, 0.05],
      [2.1, 0.1],
      [1.5, 0.18],
    ]) {
      g.beginPath()
      g.arc(x, y, r * m, 0, 7)
      g.fillStyle = rgb(T.color_accent, a * T.glow)
      g.fill()
    }
  g.beginPath()
  g.arc(x, y, r, 0, 7)
  g.fillStyle = rgb(T.color_accent)
  g.fill()
  g.beginPath()
  g.arc(x, y, r * 0.76, 0, 7)
  g.fillStyle = rgb(mix(T.color_line, T.color_accent, 0.3))
  g.fill()
  g.beginPath()
  g.arc(x, y, r * 0.46, 0, 7)
  g.fillStyle = '#fff'
  g.fill()
}
function mark(x0, x1, cy, { tail = 0, gap = 6, r = 10, jog = 0.62, width = 2 } = {}) {
  const nx = x1 - r,
    jx = x0 + (nx - x0) * jog,
    up = cy - gap,
    lo = cy + gap,
    h = lo - up
  trace(
    [
      [x0, lo],
      [jx, lo],
      [jx + h, up],
      [nx, up],
    ],
    { tail, width, span: [x0, x1] },
  )
  trace(
    [
      [jx + h * 1.5, lo],
      [nx, lo],
    ],
    { width, span: [x0, x1] },
  )
  node(nx, cy, r)
}
function cut(x, y, w, h, c, topRight) {
  g.beginPath()
  if (topRight) {
    g.moveTo(x, y)
    g.lineTo(x + w - c, y)
    g.lineTo(x + w, y + c)
    g.lineTo(x + w, y + h)
    g.lineTo(x, y + h)
  } else {
    g.moveTo(x, y)
    g.lineTo(x + w, y)
    g.lineTo(x + w, y + h - c)
    g.lineTo(x + w - c, y + h)
    g.lineTo(x, y + h)
  }
  g.closePath()
}
function panel(x, y, w, h) {
  g.fillStyle = 'rgba(0,0,0,.28)'
  g.fillRect(0, 0, 1920, 1080)
  cut(x, y, w, h, 24, true)
  g.fillStyle = rgb(T.color_panel, clamp(T.opacity + 0.2, 0, 1))
  g.fill()
  g.lineWidth = 1
  g.strokeStyle = rgb(T.color_text, 0.08)
  g.stroke()
}
function head(x, y, w, title, extra) {
  const px = fs() * 1.45
  text(title, x + 30, y + 22, px, T.color_text, { w: 600, shadow: false })
  if (extra)
    text(extra, x + 30 + tw(title, px, 600) + 12, y + 22 + (px - fs()) * 0.7, fs(), T.color_time, { shadow: false })
  const ry = y + 22 + px + 12 + 12
  mark(x, x + w - 30, ry, { tail: 170 })
  return ry + 22
}
// Mirrors the client's text_on_gradient.
function textOnGradient(a, b) {
  const ch = (s) => (((a >> s) & 255) + ((b >> s) & 255)) / 2 / 255
  return 0.2126 * ch(16) ** 2.2 + 0.7152 * ch(8) ** 2.2 + 0.0722 * ch(0) ** 2.2 > 0.45 ? 0x05060a : 0xffffff
}
function button(x, y, w, h, label, kind) {
  const c = Math.min(11, h * 0.25)
  cut(x, y, w, h, c, false)
  if (kind === 'main') {
    g.fillStyle = lineGrad(x, x + w, 1, 0)
    g.fill()
  } else if (kind === 'sub') {
    g.fillStyle = rgb(T.color_text, 0.05)
    g.fill()
    g.lineWidth = 1
    g.strokeStyle = rgb(T.color_text, 0.32)
    g.stroke()
  }
  text(
    label,
    x + w / 2,
    y + (h - fs()) / 2,
    fs(),
    kind === 'main' ? textOnGradient(T.color_line, T.color_accent) : T.color_text,
    { w: 600, align: 'center', shadow: false },
  )
}

// The same wrap as the client: on words, over the whole message, whatever the colors.
function chatLines(wrap) {
  const msgs = [
    [
      ['18:46:03  ', T.color_time],
      ['Welcome to DarqlineMP. Type ', T.color_text],
      ['/spawn', T.color_accent, 600],
      [' to enter the world.', T.color_text],
    ],
    [
      ['18:47:12  ', T.color_time],
      ['rook_ls', T.color_name, 600],
      [' 3  ', T.color_time, 400, 0.83],
      ['anyone up for a race at the harbor?', T.color_text],
    ],
    [
      ['18:47:20  ', T.color_time],
      ['mira', T.color_name, 600],
      [' 7  ', T.color_time, 400, 0.83],
      ['in, waiting by the bridge', T.color_text],
    ],
    [
      ['18:47:31  ', T.color_time],
      ['ronin_88', T.color_name, 600],
      [' 14  ', T.color_time, 400, 0.83],
      ['omw, two minutes', T.color_text],
    ],
    [
      ['18:48:02  ', T.color_time],
      ['Nyx', T.color_name, 600],
      [' 12  ', T.color_time, 400, 0.83],
      ['first lap without nitro', T.color_text],
    ],
    [
      ['18:48:09  ', T.color_time],
      ['Viper228', T.color_name, 600],
      [' 5  ', T.color_time, 400, 0.83],
      ['ok', T.color_text],
    ],
  ]
  const lines = []
  for (const m of msgs) {
    let line = [],
      w = 0
    for (const [s, col, wt = 400, sz = 1] of m) {
      const size = fs() * sz
      for (const word of s.match(/\S+\s*|\s+/g) || []) {
        const ww = tw(word, size, wt)
        if (w + ww > wrap && line.length) {
          lines.push({ runs: line, w })
          line = []
          w = 0
        }
        line.push([word, col, wt, size])
        w += ww
      }
    }
    lines.push({ runs: line, w })
  }
  return lines
}
function chat(open, settings = false) {
  const row = Math.round(fs() + 11),
    wrap = 1920 * T.chat_width,
    padR = 12,
    inputH = fs() + 30,
    boxH = T.chat_rows * row
  const x = clamp(1920 * 0.008, 0, Math.max(0, 1920 - wrap - padR)),
    top = clamp(1080 * 0.011, 0, Math.max(0, 1080 - boxH - inputH)),
    bottom = top + boxH
  const edge = x <= 40,
    x0 = edge ? 0 : x - padR,
    fl = edge ? 0 : 30,
    fr = 80
  if (open) band(x0, top, x + wrap + padR, bottom, fl, fr, T.color_panel, T.opacity * 0.95)
  const all = chatLines(wrap),
    max = Math.floor(boxH / row),
    lines = all.slice(-max)
  let y = bottom - lines.length * row
  for (const l of lines) {
    if (!open) band(x0, y, x + l.w + 8, y + row, fl, fr, T.color_panel, T.opacity * 0.85)
    let cx = x
    for (const [s, col, wt, size] of l.runs)
      cx += text(s, cx, y + (row - fs()) / 2 + (fs() - size) * 0.75, size, col, { w: wt })
    y += row
  }
  if (!open) return
  band(x0, bottom, x + wrap + padR, bottom + inputH, fl, fr, T.color_panel, Math.min(1, T.opacity + 0.15))
  const ly = bottom + inputH - 10,
    w = settings ? 0 : text('see you at the bridge', x, bottom + 7, fs(), T.color_text),
    hx = Math.min(x + w + 3, x + wrap)
  const rest = g.createLinearGradient(hx, 0, x + wrap, 0)
  rest.addColorStop(0, rgb(T.color_text, 0.3))
  rest.addColorStop(1, rgb(T.color_text, 0.08))
  g.fillStyle = rest
  g.fillRect(hx, ly, x + wrap - hx, 1)
  trace(
    [
      [x0, ly],
      [hx, ly],
    ],
    { tail: 18, span: [x0, x + wrap] },
  )
  node(hx, ly, 5)
  if (settings) return
  // The settings gear: its right edge ends the line, centered above it, on a whole pixel like the client's.
  const r = fs() / 2,
    cx = Math.round(x + wrap - r),
    cy = Math.round(bottom + (inputH - 10) / 2)
  g.strokeStyle = g.fillStyle = rgb(T.color_time)
  g.lineWidth = r * 0.3
  g.beginPath()
  g.arc(cx, cy, r * 0.55, 0, 7)
  g.stroke()
  for (let i = 0; i < 8; i++) {
    const a = (i * Math.PI) / 4,
      ax = Math.cos(a) * r,
      ay = Math.sin(a) * r,
      sx = -ay * 0.2,
      sy = ax * 0.2
    g.beginPath()
    g.moveTo(cx + ax * 0.6 - sx, cy + ay * 0.6 - sy)
    g.lineTo(cx + ax - sx, cy + ay - sy)
    g.lineTo(cx + ax + sx, cy + ay + sy)
    g.lineTo(cx + ax * 0.6 + sx, cy + ay * 0.6 + sy)
    g.closePath()
    g.fill()
  }
}
function nametag(cx, y, name, id) {
  if (!T.show_nametags) return
  const h = fs() + 7,
    w = tw(name, fs(), 600),
    iw = tw(' ' + id, fs() * 0.83),
    tot = w + iw,
    x = cx - tot / 2
  g.fillStyle = rgb(T.color_panel, T.opacity)
  g.fillRect(cx - 48, y - 10, 96, 4)
  g.fillRect(cx - 48, y - 5, 96, 4)
  g.fillStyle = rgb(T.color_health, 1)
  g.fillRect(cx - 48, y - 10, 72, 4)
  g.fillStyle = rgb(T.color_text, 1)
  g.fillRect(cx - 48, y - 5, 48, 4)
  y -= 10
  band(x, y - h, x + tot, y, 22, 22, T.color_panel, T.opacity * 0.75)
  text(name, x, y - h + 2, fs(), T.color_text, { w: 600 })
  text(' ' + id, x + w, y - h + 2 + fs() * 0.17 * 0.75, fs() * 0.83, T.color_time, { shadow: false })
}
function label3d(cx, y, s) {
  const h = fs() + 7,
    w = tw(s, fs())
  band(cx - w / 2, y - h, cx + w / 2, y, 22, 22, T.color_panel, T.opacity * 0.75)
  text(s, cx, y - h + 2, fs(), 0xffd27a, { align: 'center' })
}
function corner(bottom = 1080) {
  if (!T.show_corner_label) return
  const named = T.label || T.label_accent,
    first = named ? T.label : 'Darqline',
    second = named ? T.label_accent : 'MP',
    note = T.label_note || 'darkstussy'
  const px = fs(),
    custom = named || T.label_note,
    gap = custom ? 24 : 16,
    w = tw(first, px, 600) + tw(second, px, 600) + gap + tw(note, px),
    R = 1904,
    left = R - Math.min(w, 1920 * 0.4),
    top = bottom - (px + 20)
  band(left - 8, top, 1920, bottom, 70, 0, T.color_panel, T.opacity * 0.7)
  g.save()
  g.beginPath()
  g.rect(left - 8, top, R - left + 8, px + 20)
  g.clip()
  let x = left
  x += text(first, x, top + 6, px, T.color_text, { w: 600, shadow: false })
  x += text(second, x, top + 6, px, T.color_accent, { w: 600, shadow: false })
  if (custom) {
    g.fillStyle = rgb(T.color_text, 0.35)
    g.fillRect(x + gap / 2, top + 7, 1, px - 2)
  }
  text(note, x + gap, top + 6, px, T.color_time, { shadow: false })
  g.restore()
  trace(
    [
      [left, bottom - 6],
      [R, bottom - 6],
    ],
    { tail: 50, width: 1.5, plain: true },
  )
}
// The HUD widgets as the client draws them. The cause icon stands in as a plain shape here.
function plate(x0, y0, x1, y1) {
  g.beginPath()
  g.moveTo(x0 + (y1 - y0) / 2, y0)
  g.lineTo(x1, y0)
  g.lineTo(x1, y1)
  g.lineTo(x0, y1)
  g.closePath()
  g.fillStyle = rgb(T.color_panel, Math.min(T.opacity + 0.1, 1))
  g.fill()
}
function rail(y0, y1) {
  const L = g.createLinearGradient(0, y0, 0, y1)
  L.addColorStop(0, rgb(T.color_line, 0))
  L.addColorStop(0.12, rgb(T.color_line))
  L.addColorStop(0.88, rgb(T.color_accent))
  L.addColorStop(1, rgb(T.color_accent, 0))
  g.fillStyle = L
  g.fillRect(1904, y0, 2, y1 - y0)
}
function hudFeed(top) {
  const s = T.style_kill_feed,
    board = s === 'board',
    px = board ? fs() * 0.88 : fs(),
    rowH = px + (board ? 10 : 13),
    right = s === 'rail' ? 1882 : 1904,
    ic = px * 1.45
  const rows = [
    ['mira', 'Nyx'],
    ['Nyx', 'darkstussy'],
    ['', 'mira'],
    ['darkstussy', 'Nyx'],
  ]
  let y = top
  for (const [killer, victim] of rows) {
    const k = killer ? tw(killer, px, 600) + 10 : 0,
      w = k + ic + 10 + tw(victim, px),
      x0 = right - w
    if (s === 'chip') plate(x0 - 28, y, 1920, y + rowH)
    if (s === 'rail') {
      g.fillStyle = rgb(T.color_text, 0.6)
      g.fillRect(1890, Math.floor(y + rowH / 2), 14, 1)
    }
    const ty = y + (rowH - px) / 2
    if (killer) text(killer, x0, ty, px, T.color_text, { w: 600 })
    g.fillStyle = rgb(T.color_icon)
    g.fillRect(x0 + k + ic * 0.15, y + (rowH - ic * 0.5) / 2, ic * 0.7, ic * 0.5)
    text(victim, x0 + k + ic + 10, ty, px, s === 'chip' ? T.color_time : T.color_text)
    y += rowH + (s === 'chip' ? 3 : 0)
  }
  if (s === 'rail') {
    rail(top, y)
    node(1905, y - rowH / 2, 4)
  }
}
function hudStatus(top, count = 3) {
  const s = T.style_status,
    board = s === 'board',
    right = s === 'rail' ? 1882 : 1904,
    lp = board ? fs() * 0.72 : fs(),
    vp = board ? fs() * 1.65 : fs(),
    rowH = board ? lp + vp + 12 : fs() + 13
  const rows = [
    ['Score', '3 : 2'],
    ['Tickets', '40'],
    ['Point B', 'capture'],
    ['Point C', 'held'],
    ['Team', 'Red'],
    ['Kills', '12'],
    ['Deaths', '4'],
    ['Round', '2 / 5'],
  ].slice(0, count)
  let y = top
  for (const [label, value] of rows) {
    const v = tw(value, vp, 600),
      l = tw(label, lp)
    if (board) {
      text(label, right, y, lp, T.color_text, { align: 'right' })
      text(value, right, y + lp, vp, T.color_text, { w: 600, align: 'right' })
    } else {
      const x0 = right - v - l - 10
      if (s === 'chip') plate(x0 - 28, y, 1920, y + rowH)
      if (s === 'rail') {
        g.fillStyle = rgb(T.color_text, 0.6)
        g.fillRect(1890, Math.floor(y + rowH / 2), 14, 1)
      }
      const ty = y + (rowH - fs()) / 2
      text(label, x0, ty, fs(), s === 'chip' ? T.color_time : T.color_text)
      text(value, right, ty, fs(), T.color_text, { w: 600, align: 'right' })
    }
    y += rowH + (s === 'chip' ? 3 : 0)
  }
  if (s === 'rail') rail(top, y)
}
function hudCountdown() {
  const s = T.style_countdown,
    chip = s === 'chip',
    cx = 960,
    half = 150,
    lp = fs() * 0.84,
    cp = fs() * (s === 'board' ? 2.55 : 1.67),
    share = 0.72
  let y = chip ? 8 : 30
  if (chip) {
    const b = y + lp + 2 + cp + 24
    g.beginPath()
    g.moveTo(cx - half, 0)
    g.lineTo(cx + half, 0)
    g.lineTo(cx + half - 22, b)
    g.lineTo(cx - half + 22, b)
    g.closePath()
    g.fillStyle = rgb(T.color_panel, Math.min(T.opacity + 0.1, 1))
    g.fill()
  }
  text('Until the next round', cx, y, lp, chip ? T.color_time : T.color_text, { align: 'center' })
  y += lp + 2
  text('02:09', cx, y, cp, T.color_text, { w: 600, align: 'center' })
  y += cp + 6
  const x0 = cx - half + 36,
    x1 = cx + half - 36,
    full = x1 - x0,
    onRail = s === 'rail',
    a = onRail ? cx - (full * share) / 2 : x0,
    b = onRail ? cx + (full * share) / 2 : x0 + full * share
  if (!onRail) {
    g.fillStyle = rgb(T.color_text, 0.12)
    g.fillRect(x0, y, full, 2)
  }
  trace(
    [
      [a, y + 1],
      [b, y + 1],
    ],
    { plain: !chip, span: [x0, x1] },
  )
  node(b, y + 1, 4.5)
}
function announcementBox() {
  const tp = fs() * 3.2,
    sp = fs() * 1.2,
    title = 'ROUND STARTED',
    sub = 'Take point B',
    half = Math.max(tw(title, tp, 600), tw(sub, sp), 360) / 2 + 40,
    h = 14 + tp + sp + 4 + 34 + 14
  return { tp, sp, title, sub, half, h, top: 360 - h / 2 }
}
function hudAnnouncement() {
  const { tp, sp, title, sub, half, h, top } = announcementBox()
  band(960 - half, top, 960 + half, top + h, 80, 80, T.color_panel, T.opacity)
  text(title, 960, top + 14, tp, T.color_text, { w: 600, align: 'center' })
  text(sub, 960, top + 18 + tp, sp, T.color_time, { align: 'center' })
  mark(780, 1140, top + 18 + tp + sp + 17, { tail: 70, gap: 6, r: 6 })
}
// No switch in the theme for these: the mode alone decides to show them.
function hudProgress() {
  const px = fs(),
    label = 'Capturing point B',
    share = 0.62,
    half = Math.max(170, tw(label, px) / 2),
    bottom = 864 - px - 22 - 8,
    top = Math.round(bottom - (7 + px + 2 + 14)),
    cx = 960,
    y = Math.floor(bottom - 7),
    x0 = cx - half,
    x1 = cx + half,
    at = x0 + (x1 - x0) * share
  band(x0, top, x1, bottom, 70, 70, T.color_panel, Math.max(T.opacity, 0.5))
  text(label, cx, top + 7, px, T.color_text, { align: 'center' })
  g.fillStyle = rgb(T.color_text, 0.18)
  g.fillRect(x0, y, x1 - x0, 2)
  trace(
    [
      [x0, y + 1],
      [at, y + 1],
    ],
    { span: [x0, x1] },
  )
  node(at, y + 1, 4.5)
}
function hudNotifications(count = 3) {
  const rowH = fs() + 13
  let y = Math.round(1080 * 0.66) - rowH
  for (const [s, color] of [
    ['Point B captured', 0],
    ['Team Red took the lead', 0xff6060],
    ['Respawn in 5 seconds', 0],
    ['Round 2 of 5', 0],
  ].slice(0, count)) {
    band(0, y, 16 + tw(s, fs()), y + rowH, 0, 70, T.color_panel, Math.max(T.opacity, 0.5))
    g.fillStyle = rgb(T.color_accent)
    g.fillRect(0, y, 3, rowH)
    text(s, 16, y + (rowH - fs()) / 2, fs(), color || T.color_text)
    y -= rowH + 3
  }
}
function actionPrompt() {
  const px = fs(),
    key = 'U',
    label = 'Say hello',
    pad = 9,
    keyW = tw(key, px, 600) + pad * 2,
    rowW = keyW + 12 + tw(label, px),
    keyH = px + 10,
    x0 = Math.round((1920 - rowW) / 2),
    bottom = 864,
    top = bottom - keyH - 12
  band(x0, top, x0 + rowW, bottom, 70, 70, T.color_panel, Math.max(T.opacity, 0.5))
  const y0 = top + 6,
    y1 = y0 + keyH,
    x1 = x0 + keyW
  g.beginPath()
  g.moveTo(x0, y0)
  g.lineTo(x1, y0)
  g.lineTo(x1, y1 - 6)
  g.lineTo(x1 - 6, y1)
  g.lineTo(x0, y1)
  g.closePath()
  g.fillStyle = rgb(T.color_panel)
  g.fill()
  g.lineWidth = 1.5
  g.strokeStyle = rgb(T.color_accent)
  g.stroke()
  text(key, x0 + pad, y0 + 5, px, T.color_text, { w: 600 })
  text(label, x1 + 12, y0 + 5, px, T.color_text)
}
// A cell's own color is the mode's choice: the sample one shows how it sits on the theme's panel.
const TABLE_ROWS = [
  ['mira', ['12', 0], '3 400'],
  ['Nyx', ['9', 0], '1 250'],
  ['rook_ls', ['7', 0], '980'],
  ['Viper228', ['2', 0xff6060], '40'],
]
function tableBody(x, y, w, rowH, selected) {
  const cols = [
    [x, 'left'],
    [x + w * 0.68, 'right'],
    [x + w, 'right'],
  ]
  ;['Name', 'Kills', 'Money'].forEach((s, c) => {
    text(s, cols[c][0], y + (rowH - fs()) / 2, fs(), T.color_time, { w: 600, align: cols[c][1], shadow: false })
  })
  TABLE_ROWS.forEach((row, i) => {
    const yy = y + (i + 1) * rowH,
      sel = i === selected
    if (sel) {
      band(x - 40, yy + 2, x - 40, yy + rowH - 2, 0, w + 70, T.color_accent, 0.32)
      node(x - 22, yy + rowH / 2, 7)
    }
    row.forEach((cell, c) => {
      const [s, color] = Array.isArray(cell) ? cell : [cell, 0]
      text(s, cols[c][0], yy + (rowH - fs()) / 2, fs(), color || (sel ? 0xffffff : T.color_text), {
        w: sel ? 600 : 400,
        align: cols[c][1],
        shadow: false,
      })
    })
  })
}
// The screen map: where every widget stands against the game's own HUD.
// Measured on the game's frame at 16:9, in px at 1080. The player info block is 420 x 240 at (1470, 41.5); its parts
// are boxes inside it. The names grow to the left with their text.
const HUD_BLOCK = { x: 1470, y: 41.5, w: 420, h: 240 }
const HUD_RADAR = { x: 84, y: 760, w: 264, h: 264 }
const HUD_BOX = {
  clock: [130, 12, 101, 48],
  money: [36, 52.8, 195, 48],
  health: [78, 98.4, 153, 14.4],
  armor: [78, 116.4, 153, 14.4],
  breath: [78, 134.4, 153, 14.4],
  weapon: [252, 0, 168, 189.6],
  wanted: [168, 175.2, 252, 36],
}
const HUD_NAME_W = 420
const HUD_NAME_H = { zone_name: 44, vehicle_name: 34, radio: 44 }
// The rectangular radar against the game's square one, and where the player stands in the game's minimap picture: 0.79
// of its side from the top.
const RECT_RADAR = { w: 4 / 3, h: 0.742, player: 0.72, bevel: 0.13, rounding: 0.08 }
const RADAR_PICTURE_PLAYER = 0.79
// The sample scene's camera faces this far clockwise from north, radians: the preview shows what the radar's rotation
// does with it.
const RADAR_SAMPLE_HEADING = (40 * Math.PI) / 180
const rectRadar = (shape) => shape === 'rect_bevel' || shape === 'rect_round'
// The theme's column, block units: the built-in weapon's ammo over its icon, then the stars, the money and the bars.
const COLUMN = { weapon: 150, ammo: 40, iconGap: 4, gap: 4, bars: 3.6 }
const CORNER_CLOCK = { w: 101, h: 40, inset: 6 }
const hudTop = (p) => p.startsWith('top')
const hudAlign = (p) => (p.endsWith('left') ? 0 : p.endsWith('center') ? 1 : 2)
// The place each component stands in: its own, except the radio station at home, which rides with the radar wherever
// the radar stands, as the game's does.
// In the column the clock at home stands in the radar's corner, wherever the radar stands.
const hudAt = (place, column) => {
  const at = place.radio === DEFAULTS.place_radio ? { ...place, radio: place.radar } : { ...place }
  if (column && place.clock === DEFAULTS.place_clock) at.clock = place.radar
  return at
}
// The boxes of the components for `place` and `scale` by component, with how far each place's column reaches from its
// edge of the screen and from its side. The same rules as the client's: a component in the game's own place keeps
// the game's arrangement, the others stack behind it.
function hudArrange(place, scale, o = {}) {
  const rect = {},
    home = (c) => place[c] === DEFAULTS['place_' + c],
    at = hudAt(place, o.column),
    clockInCorner = o.column && home('clock'),
    // A round radar has no corner: the clock stands under it, and the radar keeps room for it.
    under =
      clockInCorner && (o.radarShape || 'circle') === 'circle' ? CORNER_CLOCK.inset + CORNER_CLOCK.h * scale.clock : 0,
    // In a place's column: away from home, or the station riding with a radar that left its home.
    stacked = (c) => (!home(c) || (c === 'radio' && !home('radar'))) && !(c === 'clock' && clockInCorner),
    B = HUD_BLOCK,
    rect_ = rectRadar(o.radarShape)
  if (o.column) {
    // One column on the block's right edge: the weapon, the stars while wanted, the money, the bars. A faded part
    // keeps its room.
    let y = 0,
      prev = null
    const put = (c, w, h) => {
      rect[c] = { x: B.x + 420 - w, y: B.y + y, w, h }
    }
    if (home('weapon')) {
      const s = scale.weapon,
        h = (o.coreWeapon ? COLUMN.weapon : 189.6) * s
      put('weapon', 168 * s, h)
      y += h + COLUMN.gap
    }
    if (home('wanted')) {
      const [, , w, h] = HUD_BOX.wanted,
        s = scale.wanted
      put('wanted', w * s, h * s)
      y += (h * s + COLUMN.gap) * (o.stars ?? 1)
    }
    for (const c of ['money', 'health', 'armor', 'breath']) {
      if (!home(c)) continue
      const [, , w, h] = HUD_BOX[c],
        s = scale[c],
        bar = c !== 'money'
      if (bar && prev && prev !== 'money') y += COLUMN.bars
      put(c, w * s, h * s)
      y += h * s
      prev = c
    }
  } else {
    const ws = home('weapon') ? scale.weapon : 1,
      right = 231 - (ws - 1) * HUD_BOX.weapon[2]
    let pushed = 0,
      bottom = 0,
      above = null
    for (const c of ['clock', 'money', 'health', 'armor', 'breath']) {
      if (!home(c)) continue
      const [, y, w, h] = HUD_BOX[c],
        s = scale[c]
      rect[c] = { x: B.x + right - w * s, y: B.y + y + pushed, w: w * s, h: h * s }
      // The game's boxes overlap a little: a part's box ends where the next one's begins, as the client cuts them.
      if (above) rect[above].h = Math.min(rect[above].h, rect[c].y - rect[above].y)
      above = c
      pushed += (s - 1) * h
      bottom = y + h + pushed
    }
    if (home('weapon')) rect.weapon = { x: B.x + 420 - 168 * ws, y: B.y, w: 168 * ws, h: 189.6 * ws }
    if (home('wanted')) {
      const [, , w, h] = HUD_BOX.wanted,
        s = scale.wanted
      rect.wanted = {
        x: B.x + 420 - w * s,
        // The stars reach 6 units up into the weapon's box, times the smaller of the two scales, as the client does.
        y: B.y + Math.max(189.6 * ws - 6 * Math.min(ws, s), bottom + 4),
        w: w * s,
        h: h * s,
      }
    }
  }
  const radarSize = rect_ ? [264 * RECT_RADAR.w, 264 * RECT_RADAR.h] : [264, 264]
  if (home('radar')) {
    const s = scale.radar
    rect.radar = {
      x: HUD_RADAR.x,
      y: Math.min(HUD_RADAR.y + 264, 1080 - CORNER_CLOCK.inset - under) - radarSize[1] * s,
      w: radarSize[0] * s,
      h: radarSize[1] * s,
    }
  }
  if (home('radio') && home('radar')) {
    // Over the radar and as wide; the name stands in its middle.
    const r = rect.radar,
      s = scale.radio
    rect.radio = { x: r.x, y: r.y - 44 * s, w: r.w, h: 44 * s }
  }
  const vs = home('vehicle_name') ? scale.vehicle_name : 1
  if (home('vehicle_name'))
    rect.vehicle_name = { x: 1860 - HUD_NAME_W * vs, y: 1080 - 44 - 34 * vs, w: HUD_NAME_W * vs, h: 34 * vs }
  if (home('zone_name')) {
    const s = scale.zone_name,
      b = 1080 - 84 - (vs - 1) * 34
    rect.zone_name = { x: 1860 - HUD_NAME_W * s, y: b - 44 * s, w: HUD_NAME_W * s, h: 44 * s }
  }
  const natural = (c) =>
      c === 'radar' ? radarSize : c in HUD_NAME_H ? [HUD_NAME_W, HUD_NAME_H[c]] : [HUD_BOX[c][2], HUD_BOX[c][3]],
    isBar = (c) => c === 'health' || c === 'armor' || c === 'breath',
    extent = {},
    reach = {}
  const measure = (p) => {
    let e = 0
    for (const [c] of HUD_COMPONENTS)
      if (at[c] === p && rect[c]) e = Math.max(e, hudTop(p) ? rect[c].y + rect[c].h : 1080 - rect[c].y)
    return e
  }
  const placeClock = () => {
    // In the radar's top right corner, clear of a bevel there; a circle has no corner, so under it in the middle, in
    // the room the radar keeps for it.
    const r = rect.radar,
      s = scale.clock,
      w = CORNER_CLOCK.w * s,
      h = CORNER_CLOCK.h * s,
      bevel = o.radarShape === 'rect_bevel' ? r.h * RECT_RADAR.bevel : 0
    rect.clock =
      (o.radarShape || 'circle') === 'circle'
        ? { x: r.x + (r.w - w) / 2, y: r.y + r.h + CORNER_CLOCK.inset, w, h }
        : { x: r.x + r.w - CORNER_CLOCK.inset - bevel - w, y: r.y + CORNER_CLOCK.inset, w, h }
  }
  for (const [p] of HUD_PLACES) {
    const he = measure(p),
      edge = !he ? 48 : p === 'top_right' ? 30 : p === 'bottom_left' ? 84 : p === 'bottom_right' ? 60 : 48,
      col = HUD_COMPONENTS.map(([c]) => c).filter((c) => at[c] === p && stacked(c)),
      gap = (c, prev) => (isBar(c) && isBar(prev) ? 3.6 : 8)
    let total = 0
    col.forEach((c, i) => {
      total += (i ? gap(c, col[i - 1]) : 0) + natural(c)[1] * scale[c] + (c === 'radar' ? under : 0)
    })
    let y = hudTop(p) ? (he ? he + 8 : 42) : (he ? 1080 - he - 8 : 1080 - 56) - total
    col.forEach((c, i) => {
      const [w, h] = natural(c).map((v) => v * scale[c]),
        a = hudAlign(p)
      y += i ? gap(c, col[i - 1]) : 0
      rect[c] = { x: a === 0 ? edge : a === 1 ? (1920 - w) / 2 : 1920 - edge - w, y, w, h }
      y += h + (c === 'radar' ? under : 0)
    })
    // The station riding with the radar stands over it and as wide.
    if (col.includes('radio') && home('radio')) rect.radio = { ...rect.radio, x: rect.radar.x, w: rect.radar.w }
    if (clockInCorner && rect.radar && p === at.radar) placeClock()
    extent[p] = measure(p)
    reach[p] = 0
    if (hudAlign(p) !== 1)
      for (const [c] of HUD_COMPONENTS)
        if (at[c] === p && rect[c])
          reach[p] = Math.max(reach[p], hudAlign(p) === 0 ? rect[c].x + rect[c].w : 1920 - rect[c].x)
  }
  return { rect, extent, reach }
}
// The layout of the theme: a place whose column takes more than half the screen's height is scaled down to fit.
function hudLayout() {
  const place = {},
    base = {},
    ones = {},
    fit = {}
  for (const [c] of HUD_COMPONENTS) {
    place[c] = T['place_' + c]
    base[c] = T['scale_' + c]
    ones[c] = 1
  }
  for (const [p] of HUD_PLACES) fit[p] = 1
  let out,
    scale = {}
  const o = {
      column: T.hud_arrangement === 'column',
      radarShape: T.mode_radar === 'core' ? T.radar_shape : 'circle',
      coreWeapon: T.mode_weapon === 'core',
      stars: MAP.wanted ? 1 : 0,
    },
    at = hudAt(place, o.column)
  for (let pass = 0; pass < 3; pass++) {
    for (const [c] of HUD_COMPONENTS) scale[c] = base[c] * fit[at[c]]
    out = hudArrange(place, scale, o)
    let fits = true
    for (const [p] of HUD_PLACES)
      if (out.extent[p] > 540 && fit[p] > 0.5) {
        fit[p] = Math.max(0.5, (fit[p] * 540) / out.extent[p])
        fits = false
      }
    if (fits) break
  }
  const homePlace = {}
  for (const [c] of HUD_COMPONENTS) homePlace[c] = DEFAULTS['place_' + c]
  const game = hudArrange(homePlace, ones),
    shift = {},
    wider = {}
  for (const [p] of HUD_PLACES) {
    shift[p] = out.extent[p] - game.extent[p]
    wider[p] = out.reach[p] - game.reach[p]
  }
  const r = out.rect.radar,
    picture =
      r && rectRadar(o.radarShape)
        ? { x: r.x, y: r.y + r.h * RECT_RADAR.player - r.w * RADAR_PICTURE_PLAYER, w: r.w, h: r.w }
        : r && { x: r.x, y: r.y, w: r.w, h: r.w }
  return {
    rect: out.rect,
    picture,
    column: o.column,
    clockAlign:
      o.column && T.place_clock === DEFAULTS.place_clock && o.radarShape === 'circle' ? 1 : hudAlign(T.place_clock),
    scale,
    shift,
    wider,
    shrunk: HUD_PLACES.filter(([p]) => fit[p] < 1).map(([, name]) => name),
  }
}
// The components of the game's HUD on the screen map. One the theme leaves to the game is a stand-in drawn here, not
// the game's art; a built-in one is drawn as the client draws it.
const HUD_ALIGN = ['left', 'center', 'right']
const HEAVY = '"Exo 2","Segoe UI",system-ui,sans-serif'
// How far the outline of outlined text reaches past the glyphs at `size`.
const outlineOf = (size) => Math.max(1, Math.round(size / 16))
// The line and its outline stay in `r`, as the client keeps them: a large font would cover the next component.
function textIn(s, r, size, col, align, a = 1) {
  size = Math.min(size, r.h - 2 * outlineOf(Math.min(size, r.h)))
  text(s, Math.round(r.x + (r.w * align) / 2), Math.round(r.y + (r.h - size) / 2), size, col, {
    w: 600,
    align: HUD_ALIGN[align],
    a,
    outline: true,
  })
}
// The money in the theme's money face, its digits as tall as the strong face's at `size` and centered in `r`, all its
// glyphs and their outline within `r`, as the client draws it.
function moneyIn(s, r, size, col, align) {
  const face = {
    strong: (px) => fnt(600, px),
    text: (px) => fnt(400, px),
    mono: (px) => `400 ${px}px "Noto Sans Mono",Consolas,monospace`,
    oxanium: (px) => `700 ${px}px Oxanium,sans-serif`,
    teko: (px) => `600 ${px}px Teko,sans-serif`,
  }[T.font_money]
  const digit = (font) => {
    g.font = font
    return g.measureText('0').actualBoundingBoxAscent
  }
  const ink = (px) => {
    g.font = face(px)
    const m = g.measureText(s)
    return { up: m.actualBoundingBoxAscent, down: m.actualBoundingBoxDescent }
  }
  g.textBaseline = 'alphabetic'
  const ref = digit(`600 ${size}px ${HEAVY}`),
    own = digit(face(size)),
    matched = ref > 0 && own > 0 ? (size * ref) / own : size,
    at = ink(matched),
    // The glyphs and their outline take at most px * (share + 1/8) + 1, as the client reckons; a pixel is left on
    // each side for rounding.
    share = (at.up + at.down) / matched,
    px = Math.min(matched, Math.max(1, r.h - 3) / (share + 0.125))
  const h = digit(face(px)),
    v = ink(px),
    o = outlineOf(px),
    lo = Math.ceil(r.y + o + v.up),
    hi = Math.floor(r.y + r.h - o - v.down)
  g.font = face(px)
  g.textAlign = 'left'
  const width = g.measureText(s).width,
    x = Math.round(r.x + ((r.w - width) * align) / 2),
    y = lo <= hi ? clamp(Math.round(r.y + r.h / 2 + h / 2), lo, hi) : lo
  g.lineJoin = 'round'
  g.lineWidth = 2 * o
  g.strokeStyle = 'rgba(0,0,0,.85)'
  g.strokeText(s, x, y)
  g.fillStyle = rgb(col)
  g.fillText(s, x, y)
  g.textBaseline = 'top'
}
// Heavy outlined text that fills the height of `r` and is squeezed to its width.
function standInText(s, r, col, align) {
  const size = r.h * 0.82
  g.save()
  g.font = `800 ${size}px ${HEAVY}`
  g.translate(r.x + (r.w * align) / 2, r.y + r.h / 2)
  g.scale(Math.min(1, r.w / g.measureText(s).width), 1)
  g.textAlign = HUD_ALIGN[align]
  g.textBaseline = 'middle'
  g.lineJoin = 'round'
  g.lineWidth = size * 0.16
  g.strokeStyle = '#000'
  g.strokeText(s, 0, 0)
  g.fillStyle = col
  g.fillText(s, 0, 0)
  g.restore()
}
function star(cx, cy, r, fill) {
  g.beginPath()
  for (let i = 0; i < 10; i++) {
    const a = -Math.PI / 2 + (i * Math.PI) / 5,
      q = i % 2 ? r * 0.42 : r
    g.lineTo(cx + Math.cos(a) * q, cy + Math.sin(a) * q)
  }
  g.closePath()
  g.fillStyle = fill
  g.fill()
}
// The path of a handgun in a box of 100 by 60 times `k`: the weapon's icon stands in as this shape.
function handgun(x, y, k) {
  const pts = [
    [2, 6],
    [98, 6],
    [98, 22],
    [66, 22],
    [66, 30],
    [58, 38],
    [44, 38],
    [40, 58],
    [14, 58],
    [20, 22],
    [2, 22],
  ]
  g.beginPath()
  pts.forEach(([px, py], i) => {
    if (i) g.lineTo(x + px * k, y + py * k)
    else g.moveTo(x + px * k, y + py * k)
  })
  g.closePath()
}
// A made-up piece of a map, as the game's capture of its minimap looks: land, blocks, roads, a park, sea, a zone.
let radarCache = null
function radarPicture() {
  if (radarCache) return radarCache
  const c = document.createElement('canvas')
  c.width = c.height = 256
  const s = c.getContext('2d')
  s.fillStyle = '#78C0F2'
  s.fillRect(0, 0, 256, 256)
  s.translate(128, 128)
  s.rotate(-0.42)
  s.translate(-128, -128)
  s.beginPath()
  s.moveTo(-90, -90)
  s.lineTo(340, -90)
  s.lineTo(340, 168)
  s.quadraticCurveTo(210, 222, 130, 188)
  s.quadraticCurveTo(40, 150, -90, 236)
  s.closePath()
  s.fillStyle = '#3E434B'
  s.fill()
  s.clip()
  let seed = 11
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  for (let x = -90; x < 340; x += 46)
    for (let y = -90; y < 240; y += 38) {
      const p = rnd()
      s.fillStyle = p < 0.18 ? '#7FA06B' : p < 0.5 ? '#A9AE9F' : '#959B8C'
      s.fillRect(x + 4, y + 4, x === 94 ? 34 : 38, 30)
    }
  s.fillStyle = 'rgba(160,70,215,.45)'
  s.fillRect(140, 24, 92, 76)
  return (radarCache = c)
}
// The corners of a rectangle's outline clockwise from the top left; a bevel cuts the top right one.
function radarCorners(r, shape) {
  const b = shape === 'rect_bevel' ? r.h * RECT_RADAR.bevel : 0
  return b
    ? [
        [r.x, r.y],
        [r.x + r.w - b, r.y],
        [r.x + r.w, r.y + b],
        [r.x + r.w, r.y + r.h],
        [r.x, r.y + r.h],
      ]
    : [
        [r.x, r.y],
        [r.x + r.w, r.y],
        [r.x + r.w, r.y + r.h],
        [r.x, r.y + r.h],
      ]
}
// `p` pulled toward `from` until it is inside the convex outline: a blip past a rectangle's edge stands on the edge.
function radarInside(corners, from, p) {
  let t = 1
  corners.forEach((a, i) => {
    const b = corners[(i + 1) % corners.length],
      n = [b[1] - a[1], a[0] - b[0]],
      ahead = n[0] * (p[0] - from[0]) + n[1] * (p[1] - from[1]),
      room = n[0] * (a[0] - from[0]) + n[1] * (a[1] - from[1])
    if (ahead > room && ahead > 0) t = Math.min(t, room / ahead)
  })
  return [from[0] + (p[0] - from[0]) * t, from[1] + (p[1] - from[1]) * t]
}
function hudRadar(r, core, pic) {
  const kind = core ? T.radar_shape : 'circle',
    square = kind === 'square',
    rect = rectRadar(kind),
    P = pic || { x: r.x, y: r.y, w: r.w },
    // The game puts the player below the middle of its picture.
    cx = P.x + P.w / 2,
    cy = rect ? P.y + P.w * RADAR_PICTURE_PLAYER : r.y + r.w / 2,
    k = P.w / 264,
    corners = rect && radarCorners(r, kind),
    at = (x, y) => (rect ? radarInside(corners, [cx, cy], [x, y]) : [x, y]),
    // Turning with the camera, the map turns the other way about the player; north up, the player's arrow turns.
    turn = T.radar_rotation === 'north' ? 0 : -RADAR_SAMPLE_HEADING,
    turned = (dx, dy, a = turn) => [cx + dx * Math.cos(a) - dy * Math.sin(a), cy + dx * Math.sin(a) + dy * Math.cos(a)]
  const shape = () => {
    g.beginPath()
    if (square) g.rect(r.x, r.y, r.w, r.w)
    else if (kind === 'rect_round') g.roundRect(r.x, r.y, r.w, r.h, r.h * RECT_RADAR.rounding)
    else if (rect) {
      corners.forEach(([x, y], i) => {
        if (i) g.lineTo(x, y)
        else g.moveTo(x, y)
      })
      g.closePath()
    } else g.arc(cx, cy, r.w / 2, 0, 7)
  }
  g.save()
  shape()
  g.clip()
  g.translate(cx, cy)
  g.rotate(turn)
  g.translate(-cx, -cy)
  // The theme's range scales the map about the player; past its edge the sample map repeats.
  const z = T.radar_zoom,
    side = P.w / z,
    top = rect ? P.y : r.y,
    x0 = cx - (cx - P.x) / z,
    y0 = cy - (cy - top) / z
  for (let i = -2; i <= 2; i++)
    for (let j = -2; j <= 2; j++) g.drawImage(radarPicture(), x0 + i * side, y0 + j * side, side, side)
  g.restore()
  const width = core ? T.radar_frame : 5 * k,
    gradient = core ? T.radar_frame_gradient : 'none'
  if (width > 0) {
    let paint = core ? rgb(T.color_radar_frame) : '#000'
    if (gradient !== 'none') {
      const x1 = r.x + r.w,
        y1 = r.y + r.w
      // Around: from the top clockwise to the end color at the bottom and back.
      paint =
        gradient === 'around'
          ? g.createConicGradient(-Math.PI / 2, cx, cy)
          : gradient === 'vertical'
            ? g.createLinearGradient(cx, r.y, cx, y1)
            : gradient === 'horizontal'
              ? g.createLinearGradient(r.x, cy, x1, cy)
              : g.createLinearGradient(r.x, r.y, x1, y1)
      paint.addColorStop(0, rgb(T.color_radar_frame))
      paint.addColorStop(gradient === 'around' ? 0.5 : 1, rgb(T.color_radar_frame_end))
      if (gradient === 'around') paint.addColorStop(1, rgb(T.color_radar_frame))
    }
    shape()
    g.lineWidth = width
    g.strokeStyle = paint
    g.stroke()
  }
  // What the game puts over the picture: blips, the player, the north mark.
  const [bx, by] = at(...turned((54 * k) / z, (-32 * k) / z)),
    [px, py] = at(...turned((-62 * k) / z, (40 * k) / z))
  g.fillStyle = '#000'
  g.fillRect(bx - 8 * k, by - 8 * k, 16 * k, 16 * k)
  g.fillStyle = '#E0483C'
  g.fillRect(bx - 6 * k, by - 6 * k, 12 * k, 12 * k)
  g.beginPath()
  g.arc(px, py, 8 * k, 0, 7)
  g.fillStyle = '#000'
  g.fill()
  g.beginPath()
  g.arc(px, py, 6 * k, 0, 7)
  g.fillStyle = '#3D8BFF'
  g.fill()
  // The player faces where the camera does.
  const arrow = turn + RADAR_SAMPLE_HEADING
  g.beginPath()
  g.moveTo(...turned(0, -11 * k, arrow))
  g.lineTo(...turned(8 * k, 9 * k, arrow))
  g.lineTo(...turned(0, 4 * k, arrow))
  g.lineTo(...turned(-8 * k, 9 * k, arrow))
  g.closePath()
  g.lineJoin = 'round'
  g.lineWidth = 3 * k
  g.strokeStyle = '#000'
  g.stroke()
  g.fillStyle = '#fff'
  g.fill()
  const [nx, ny] = rect ? at(...turned(0, -P.w)) : turned(0, r.y + 17 * k - cy)
  standInText('N', { x: nx - 12 * k, y: ny - 13 * k, w: 24 * k, h: 26 * k }, '#fff', 1)
}
function hudGame(hud) {
  const R = hud.rect,
    S = hud.scale,
    core = (c) => T['mode_' + c] === 'core',
    // A theme that shows them on demand draws the vitals and the money while the player wants them, the weapon while
    // it is in hands; the stars come with a wanted level whatever the theme.
    onDemand = T.hud_show === 'context',
    seen = (c) =>
      c === 'wanted'
        ? MAP.wanted
        : c === 'clock' && hud.column && T.place_clock === DEFAULTS.place_clock
          ? T.mode_radar !== 'hidden'
          : !onDemand ||
            ({
              health: MAP.stats,
              armor: MAP.stats,
              breath: MAP.stats || MAP.water,
              money: MAP.stats,
              weapon: MAP.armed,
            }[c] ??
              (c !== 'clock' || hud.column || MAP.stats)),
    // A screenshot already shows what the game draws.
    shown = (c) => R[c] && T['mode_' + c] !== 'hidden' && (core(c) || !custom) && seen(c),
    align = (c) => hudAlign(T['place_' + c]),
    style = T.style_game_hud
  if (shown('radar')) hudRadar(R.radar, core('radar'), hud.picture)
  const bars = [
    ['health', 0.8, T.color_health, '#B4191D', '#4E0B0D'],
    ['armor', 0.5, T.color_armor, '#E1E1E1', '#5F5F5F'],
    ['breath', 0.6, T.color_breath, '#ACCBF1', '#4B5A6C'],
  ].filter(([c]) => shown(c) && (c !== 'breath' || MAP.water))
  if (style === 'chip')
    // One band under what stands together: the clock, the money and the bars of a place.
    for (const [p] of HUD_PLACES) {
      // The clock in the radar's corner stands on the picture, not on a band.
      const boxes = [...(hud.column ? [] : ['clock']), 'money', ...bars.map(([c]) => c)]
        .filter((c) => shown(c) && core(c) && T['place_' + c] === p)
        .map((c) => R[c])
      if (boxes.length)
        band(
          Math.min(...boxes.map((b) => b.x)) - 10,
          Math.min(...boxes.map((b) => b.y)) - 4,
          Math.max(...boxes.map((b) => b.x + b.w)) + 10,
          Math.max(...boxes.map((b) => b.y + b.h)) + 4,
          40,
          0,
          T.color_panel,
          Math.max(T.opacity, 0.5),
        )
    }
  if (shown('clock')) {
    if (core('clock')) textIn('08:45', R.clock, fs() * 1.15 * S.clock, T.color_text, hud.clockAlign)
    else standInText('08:45', R.clock, '#E6E6E6', hud.clockAlign)
  }
  if (shown('money')) {
    if (core('money')) moneyIn('$12500', R.money, fs() * 1.5 * S.money, T.color_money, align('money'))
    else standInText('$00012500', R.money, '#3F9A4C', align('money'))
  }
  for (const [c, share, col, own, back] of bars) {
    const r = R[c]
    if (!core(c)) {
      const p = Math.max(2, r.h * 0.17)
      g.fillStyle = '#000'
      g.fillRect(r.x, r.y, r.w, r.h)
      g.fillStyle = back
      g.fillRect(r.x + p, r.y + p, r.w - 2 * p, r.h - 2 * p)
      g.fillStyle = own
      g.fillRect(r.x + p, r.y + p, (r.w - 2 * p) * share, r.h - 2 * p)
    } else if (style === 'board') textIn(String(Math.round(share * 100)), r, r.h * 1.25, col, align(c))
    else {
      const h = Math.max(2, Math.round((r.h * 12) / 14.4)),
        left = Math.round(r.x),
        right = Math.round(r.x + r.w),
        y = Math.round(r.y + (r.h - h) / 2)
      g.fillStyle = 'rgba(0,0,0,.67)'
      g.fillRect(left - 1, y - 1, right - left + 2, h + 2)
      g.fillStyle = rgb(col, 0.22)
      g.fillRect(left, y, right - left, h)
      g.fillStyle = rgb(col)
      g.fillRect(left, y, (right - left) * share, h)
    }
  }
  if (shown('weapon')) {
    const r = R.weapon,
      s = S.weapon,
      cx = r.x + r.w / 2
    if (core('weapon') && hud.column) {
      // The column's weapon: the ammo on a line at the top, what is in the magazine in the strong face, a thin bar,
      // what is outside it in the regular face; the icon under it, both on the place's side.
      const a = align('weapon'),
        px = Math.min(fs() * 1.5 * s, COLUMN.ammo * s - 2 * outlineOf(fs() * 1.5 * s)),
        w1 = tw('30', px, 600),
        w2 = tw('68', px),
        gap = Math.round(px * 0.4),
        bar = Math.max(2, Math.round(px / 10)),
        total = w1 + 2 * gap + bar + w2,
        x = Math.round(a === 0 ? r.x : a === 1 ? r.x + (r.w - total) / 2 : r.x + r.w - total),
        y = Math.round(r.y + (COLUMN.ammo * s - px) / 2)
      text('30', x, y, px, T.color_text, { w: 600, outline: true })
      g.fillStyle = 'rgba(0,0,0,.6)'
      g.fillRect(x + w1 + gap - 1, y + px * 0.15 - 1, bar + 2, px * 0.75 + 2)
      g.fillStyle = rgb(T.color_text, 0.7)
      g.fillRect(x + w1 + gap, y + px * 0.15, bar, px * 0.75)
      text('68', x + w1 + 2 * gap + bar, y, px, T.color_text, { outline: true })
      const iconW = 100 * s,
        top = r.y + (COLUMN.ammo + COLUMN.iconGap) * s,
        left = a === 0 ? r.x : a === 1 ? r.x + (r.w - iconW) / 2 : r.x + r.w - iconW
      handgun(left, top - 6 * s, s)
      g.lineJoin = 'round'
      g.lineWidth = 12 * s
      g.strokeStyle = 'rgba(0,0,0,.85)'
      g.stroke()
      g.fillStyle = rgb(T.color_icon)
      g.fill()
    } else if (core('weapon')) {
      handgun(cx - 50 * s, r.y + 45 * s, s)
      g.lineJoin = 'round'
      g.lineWidth = 12 * s
      g.strokeStyle = 'rgba(0,0,0,.85)'
      g.stroke()
      g.fillStyle = rgb(T.color_icon)
      g.fill()
      // The ammo's line ends at the bottom of the weapon's box, as the client draws it.
      text(
        '68-30',
        Math.round(cx),
        Math.round(r.y + 134.5 * s),
        Math.min(fs() * 1.15, 189.6 - 134.5) * s,
        T.color_text,
        {
          w: 600,
          align: 'center',
          outline: true,
        },
      )
    } else {
      handgun(cx - 50 * s, r.y + 45 * s, s)
      g.lineJoin = 'round'
      g.lineWidth = 5 * s
      g.strokeStyle = '#000'
      g.stroke()
      g.fillStyle = '#D9D9D9'
      g.fill()
      standInText('68-30', { x: cx - 60 * s, y: r.y + 150 * s, w: 120 * s, h: 30 * s }, '#A8C4E8', 1)
    }
  }
  if (shown('wanted')) {
    const r = R.wanted,
      s = S.wanted,
      // The stars light up from the screen's edge inward, as the game's do from the right.
      fromLeft = core('wanted') && align('wanted') === 0
    for (let i = 0; i < 6; i++) {
      const off = (6 + i * 42 + 15) * s,
        x = fromLeft ? r.x + off : r.x + r.w - off,
        y = r.y + r.h / 2
      if (core('wanted')) {
        star(x, y, 15 * s + Math.max(2, 3 * s), 'rgba(0,0,0,.78)')
        star(x, y, 15 * s, i < 2 ? rgb(T.color_accent) : rgb(T.color_text, 0.3))
      } else {
        star(x, y, 17 * s, i < 2 ? '#000' : 'rgba(0,0,0,.45)')
        if (i < 2) star(x, y, 13 * s, '#E3B341')
      }
    }
  }
  if (shown('zone_name') && MAP.names) {
    if (core('zone_name')) textIn('Downtown', R.zone_name, fs() * 2 * S.zone_name, T.color_text, align('zone_name'))
    else standInText('Downtown', R.zone_name, '#E6E6E6', align('zone_name'))
  }
  if (shown('vehicle_name') && MAP.names && MAP.vehicle && !MAP.spectate) {
    const r = R.vehicle_name
    if (core('vehicle_name')) textIn('Sedan', r, fs() * 1.5 * S.vehicle_name, T.color_accent, align('vehicle_name'))
    else standInText('Sedan', r, '#3F9A4C', align('vehicle_name'))
  }
  if (shown('radio') && MAP.vehicle && !MAP.spectate) {
    // At home the name stands over the middle of the radar.
    const a = T.place_radio === DEFAULTS.place_radio ? 1 : align('radio')
    if (core('radio')) textIn('Radio Los Santos', R.radio, fs() * 1.5 * S.radio, T.color_text, a)
    else standInText('Radio Los Santos', R.radio, '#E6E6E6', a)
  }
}
// `k` follows the font size; the menu keeps its height and shows fewer rows.
const PLACES = {
  menu: (k) => ({ x: 16, y: 362, w: 420 * k, h: 340 }),
  offer: (k) => ({ x: 1904 - 420 * k, y: 768, w: 420 * k, h: 150 * k }),
  // Beside the radar, on the side the middle of the screen is.
  gauges: (k, radar) => ({
    x: radar.x + radar.w / 2 < 960 ? radar.x + radar.w + 28 : radar.x - 28 - 240 * k,
    y: radar.y + radar.h + 1 - 120 * k,
    w: 240 * k,
    h: 120 * k,
  }),
  speedo: (k) => ({ x: 960 - 130 * k, y: 1060 - 92 * k, w: 260 * k, h: 92 * k }),
}
const MAP_STATES = [
  ['menu', 'Menu open'],
  ['vehicle', 'In a vehicle'],
  ['names', 'Zone name shown'],
  ['offer', 'Offer shown'],
  ['gauges', 'Gauges shown'],
  ['chatOpen', 'Chat open'],
  ['spectate', 'Spectating'],
  ['voice', 'Transmitting voice'],
  ['water', 'Under water'],
  ['stats', 'Stats shown'],
  ['armed', 'Weapon in hands'],
  ['wanted', 'Wanted'],
  ['full', 'All rows taken'],
  ['bounds', 'Bounds and names'],
]
const MAP = {
  menu: true,
  vehicle: true,
  names: true,
  offer: true,
  gauges: true,
  chatOpen: false,
  spectate: false,
  voice: true,
  water: false,
  stats: true,
  armed: true,
  wanted: true,
  full: true,
  bounds: true,
}
function plainPanel(x, y, w, h) {
  cut(x, y, w, h, 24, true)
  g.fillStyle = rgb(T.color_panel, clamp(T.opacity + 0.2, 0, 1))
  g.fill()
  g.lineWidth = 1
  g.strokeStyle = rgb(T.color_text, 0.08)
  g.stroke()
}
function mapMenu(r) {
  plainPanel(r.x, r.y, r.w, r.h)
  const body = head(r.x, r.y, r.w, 'Vehicles'),
    rowH = fs() + 20,
    descH = fs() * 2 + 16,
    count = Math.max(1, Math.floor((r.y + r.h - body - descH) / rowH))
  const items = [
    ['Infernus', '$95 000'],
    ['Cheetah', '$72 000'],
    ['Turismo', '$88 000'],
    ['Bullet', '$90 000'],
    ['Banshee', '$45 000'],
    ['Comet', '$35 000'],
    ['Sultan', '$35 000'],
    ['Hotring', 'Locked'],
    ['Elegy', '$30 000'],
    ['Jester', '$28 000'],
    ['Stratum', '$20 000'],
  ]
  items.slice(0, count).forEach(([label, value], i) => {
    const y = body + i * rowH,
      sel = i === 1,
      off = value === 'Locked',
      ty = y + (rowH - fs()) / 2
    if (sel) {
      band(r.x + 12, y + 1, r.x + 12, y + rowH - 1, 0, r.w - 24, T.color_accent, 0.32)
      node(r.x + 26, y + rowH / 2, 6)
    }
    text(label, r.x + 44, ty, fs(), off ? T.color_time : sel ? 0xffffff : T.color_text, {
      w: sel ? 600 : 400,
      shadow: false,
    })
    text(value, r.x + r.w - 24, ty, fs(), T.color_time, { align: 'right', shadow: false })
  })
  text('Fast two-door. Press the key to place it.', r.x + 24, r.y + r.h - descH + 8, fs() * 0.83, T.color_time, {
    shadow: false,
  })
  text(
    'Up, Down: move   Enter: pick   Back: close',
    r.x + 24,
    r.y + r.h - descH + 8 + fs() + 2,
    fs() * 0.83,
    T.color_time,
    { shadow: false },
  )
}
function mapOffer(r) {
  plainPanel(r.x, r.y, r.w, r.h)
  text('mira invites you to a race', r.x + 24, r.y + 18, fs(), T.color_text, { w: 600, shadow: false })
  text('At the harbor, $500 to enter', r.x + 24, r.y + 22 + fs(), fs() * 0.83, T.color_time, { shadow: false })
  const y = r.y + r.h - fs() - 42,
    kw = fs() + 16
  button(r.x + 24, y, kw, fs() + 10, 'Y', 'sub')
  text('Accept', r.x + 24 + kw + 10, y + 5, fs(), T.color_text, { shadow: false })
  const x2 = r.x + 24 + kw + 10 + tw('Accept', fs()) + 28
  button(x2, y, kw, fs() + 10, 'N', 'sub')
  text('Decline', x2 + kw + 10, y + 5, fs(), T.color_text, { shadow: false })
  const ly = r.y + r.h - 14,
    x0 = r.x + 24,
    x1 = r.x + r.w - 24,
    at = x0 + (x1 - x0) * 0.6
  g.fillStyle = rgb(T.color_text, 0.18)
  g.fillRect(x0, ly, x1 - x0, 2)
  trace(
    [
      [x0, ly + 1],
      [at, ly + 1],
    ],
    { span: [x0, x1] },
  )
  node(at, ly + 1, 4.5)
}
function mapGauges(r) {
  const rows = [
      ['Hunger', 0.72],
      ['Stamina', 0.4],
      ['Fuel', 0.9],
      ['Capture', 0.25],
    ],
    px = fs() * 0.72,
    rowH = px + 7,
    top = r.y + r.h - rows.length * rowH
  band(r.x - 8, top - 2, r.x + r.w, r.y + r.h + 2, 0, 40, T.color_panel, Math.max(T.opacity, 0.5))
  rows.forEach(([label, v], i) => {
    const y = top + i * rowH,
      ix = Math.min(rowH, 18),
      x0 = r.x + ix + 6,
      x1 = r.x + r.w,
      by = Math.round(y + rowH - 5)
    g.fillStyle = rgb(T.color_text)
    g.fillRect(r.x + 2, y + 3, ix - 4, ix - 6)
    text(label, x0, y, px, T.color_text)
    g.fillStyle = rgb(T.color_text, 0.18)
    g.fillRect(x0, by, x1 - x0, 3)
    const at = x0 + (x1 - x0) * v,
      l = g.createLinearGradient(x0, 0, at, 0)
    l.addColorStop(0, rgb(T.color_line))
    l.addColorStop(1, rgb(T.color_accent))
    g.fillStyle = l
    g.fillRect(x0, by, at - x0, 3)
  })
}
function mapSpeedo(r) {
  const cx = r.x + r.w / 2,
    px = fs() * 2.4,
    top = r.y + r.h - (8 + px + fs() + 6 + 6),
    rowY = top + 8 + px,
    x0 = cx - r.w * 0.35,
    x1 = cx + r.w * 0.35,
    barY = Math.round(rowY + fs() / 2 - 1)
  band(cx - r.w * 0.3, top, cx + r.w * 0.3, r.y + r.h, r.w * 0.2, r.w * 0.2, T.color_panel, Math.max(T.opacity, 0.5))
  text('142', cx + 6, top + 8, px, T.color_text, { w: 600, align: 'right' })
  text(T.speed_unit === 'mph' ? 'mph' : 'km/h', cx + 12, top + 8 + px - fs() * 0.8 - 4, fs() * 0.8, T.color_time)
  g.fillStyle = rgb(T.color_text)
  g.fillRect(x0 + 2, rowY + 2, fs() - 6, fs() - 4)
  g.fillStyle = rgb(T.color_accent)
  g.fillRect(x1 - fs() + 3, rowY + 6, fs() - 6, fs() - 8)
  const bar0 = x0 + fs() + 6,
    bar1 = x1 - fs() - 8
  g.fillStyle = rgb(T.color_text, 0.18)
  g.fillRect(bar0, barY, bar1 - bar0, 3)
  const l = g.createLinearGradient(bar0, 0, bar1, 0)
  l.addColorStop(0, rgb(T.color_line))
  l.addColorStop(1, rgb(T.color_accent))
  g.fillStyle = l
  g.fillRect(bar0, barY, (bar1 - bar0) * 0.7, 3)
}
// The microphone of the voice transmit indicator at the theme's place.
function voiceBox(shift) {
  const px = fs(),
    h = px + 12,
    w = px * 0.84 + 28,
    row = T.voice_place === 'bottom_left' || T.voice_place === 'bottom_right'
  return {
    x: T.voice_place === 'bottom_left' ? 632 : T.voice_place === 'bottom_right' ? 1450 - w : 960 - w / 2,
    y:
      T.voice_place === 'top'
        ? 90 + Math.max(shift.top_center, 0)
        : (row ? 1025 : 940 - Math.max(shift.bottom_center, 0)) - h,
    w,
    h,
  }
}
function mapVoice(r) {
  const px = fs(),
    cx = r.x + r.w / 2
  band(r.x + 14, r.y, r.x + r.w - 14, r.y + r.h, 14, 14, T.color_panel, Math.max(T.opacity, 0.5))
  const top = r.y + (r.h - px * 1.05) / 2,
    hgt = px * 1.05,
    half = hgt * 0.17
  g.fillStyle = g.strokeStyle = rgb(T.color_accent)
  g.lineWidth = Math.max(1, Math.round(hgt * 0.09))
  g.beginPath()
  g.roundRect(cx - half, top, half * 2, hgt * 0.62, half)
  g.fill()
  g.beginPath()
  g.arc(cx, top + hgt * 0.46, hgt * 0.31, 0, Math.PI)
  g.moveTo(cx, top + hgt * 0.77)
  g.lineTo(cx, top + hgt)
  g.moveTo(cx - half, top + hgt)
  g.lineTo(cx + half, top + hgt)
  g.stroke()
}
// Every box of this state, in draw order.
function mapBoxes() {
  const k = fs() / 18,
    menu = MAP.menu,
    out = [],
    px = fs(),
    add = (id, name, kind, r, draw) => out.push({ id, name, kind, ...r, draw })
  const hud = hudLayout(),
    shift = hud.shift,
    down = (dy, draw) => () => {
      g.save()
      g.translate(0, dy)
      draw()
      g.restore()
    }
  // The parts the game keeps together in its own place are one box; a part the theme moved has its own. The clock in
  // the radar's corner is a part of the radar's box.
  const there = (c) => T['mode_' + c] !== 'hidden' && (c !== 'breath' || MAP.water),
    cornerClock = hud.column && T.place_clock === DEFAULTS.place_clock,
    inBlock = (c) => c in HUD_BOX && T['place_' + c] === 'top_right' && !(c === 'clock' && cornerClock),
    home = HUD_COMPONENTS.filter(([c]) => inBlock(c) && there(c)),
    together = home.map(([c]) => hud.rect[c])
  if (together.length) {
    const x0 = Math.min(...together.map((r) => r.x)),
      y0 = Math.min(...together.map((r) => r.y)),
      x1 = Math.max(...together.map((r) => r.x + r.w)),
      y1 = Math.max(...together.map((r) => r.y + r.h))
    const names = home.map(([, name], i) => (i ? name.toLowerCase() : name)).join(', ')
    add('game', names, 'game', { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
  }
  for (const [c, name] of HUD_COMPONENTS) {
    if (!there(c) || inBlock(c) || (c === 'clock' && cornerClock)) continue
    if (c === 'zone_name' && !MAP.names) continue
    if (c === 'vehicle_name' && !(MAP.names && MAP.vehicle && !MAP.spectate)) continue
    if (c === 'radio' && !(MAP.vehicle && !MAP.spectate)) continue
    add('game', c === 'radar' && cornerClock && there('clock') ? 'Radar, clock' : name, 'game', hud.rect[c])
  }
  const row = Math.round(px + 11),
    inputH = px + 30,
    chatH = T.chat_rows * row + (MAP.chatOpen ? inputH : 0),
    chatTop = Math.max(shift.top_left, 0),
    centerTop = Math.max(shift.top_center, 0),
    centerBottom = Math.max(shift.bottom_center, 0)
  if (T.show_chat)
    add(
      'chat',
      'Chat',
      'chat',
      { x: 0, y: 12 + chatTop, w: 1920 * T.chat_width + 27, h: chatH },
      down(chatTop, () => chat(MAP.chatOpen)),
    )
  if (T.show_countdown)
    add(
      'countdown',
      'Countdown',
      'hud',
      { x: 810, y: centerTop, w: 300, h: px * 1.67 + px * 0.84 + 34 },
      down(centerTop, hudCountdown),
    )
  const fh = 5 * (px + 16),
    top = 324 + shift.top_right,
    statusTop = top + fh + 14,
    count = MAP.full ? 8 : 3
  if (T.show_kill_feed)
    add('feed', 'Kill feed', 'hud', { x: 1920 - 360 * k, y: top, w: 360 * k, h: fh }, () => hudFeed(top))
  const board = T.style_status === 'board',
    srow = board ? px * 2.37 + 12 : px + 13 + (T.style_status === 'chip' ? 3 : 0)
  if (T.show_status)
    add('status', 'Status lines', 'hud', { x: 1920 - 300 * k, y: statusTop, w: 300 * k, h: count * srow }, () =>
      hudStatus(statusTop, count),
    )
  if (T.show_announcement) {
    const b = announcementBox()
    add('announce', 'Announcement', 'hud', { x: 960 - b.half, y: b.top, w: b.half * 2, h: b.h }, hudAnnouncement)
  }
  const nCount = MAP.full ? 4 : 3,
    nRow = px + 13,
    nBottom = Math.round(1080 * 0.66 - shift.bottom_left),
    nTop = nBottom - nCount * nRow - (nCount - 1) * 3,
    nx = menu ? PLACES.menu(k).x + PLACES.menu(k).w + 8 : 0
  add(
    'notes',
    'Notifications',
    'hud',
    { x: nx, y: nTop, w: 380 * k, h: nBottom - nTop, moved: nx !== 0 || shift.bottom_left !== 0 },
    () => {
      g.save()
      g.translate(nx, -shift.bottom_left)
      hudNotifications(nCount)
      g.restore()
    },
  )
  add(
    'progress',
    'Progress bar',
    'hud',
    { x: 790, y: 864 - centerBottom - px - 30 - (23 + px), w: 340, h: 23 + px },
    down(-centerBottom, hudProgress),
  )
  add(
    'prompt',
    'Action prompt',
    'hud',
    { x: 860, y: 864 - centerBottom - px - 22, w: 200, h: px + 22 },
    down(-centerBottom, actionPrompt),
  )
  // At the screen's edge, under the vehicle name.
  if (T.show_corner_label)
    add('corner', 'Corner label', 'hud', { x: 1920 - 280 * k, y: 1080 - (px + 20), w: 280 * k, h: px + 20 }, () =>
      corner(1080),
    )
  if (MAP.spectate) {
    const h = (px + 8) * 2 + 12
    add(
      'spec',
      'Spectator panel',
      'hud',
      { x: 700, y: 990 - centerBottom - h, w: 520, h },
      down(-centerBottom, () => {
        band(700, 990 - h, 1220, 990, 70, 70, T.color_panel, T.opacity * 0.8)
        text('Spectating Nyx', 960, 990 - h + 6, px, T.color_text, { align: 'center' })
        text('Left, Right: change player', 960, 990 - h + 6 + px + 8, px, T.color_time, { align: 'center' })
      }),
    )
  }
  // A panel that asks for an answer stays whole on the screen: `room` is kept under it.
  const moved = (r, dy, room = 0) => ({ ...r, y: clamp(r.y + dy, 0, Math.max(0, 1080 - room - r.h)) })
  if (MAP.gauges)
    add('gauges', 'Stat gauges', 'new', PLACES.gauges(k, hud.rect.radar), function () {
      mapGauges(this)
    })
  if (MAP.vehicle && !MAP.spectate)
    add('speedo', 'Speedometer', 'new', moved(PLACES.speedo(k), -centerBottom), function () {
      mapSpeedo(this)
    })
  // A spectating player transmits nothing.
  if (MAP.voice && !MAP.spectate)
    add('voice', 'Voice indicator', 'new', voiceBox(shift), function () {
      mapVoice(this)
    })
  if (MAP.offer)
    add('offer', 'Offer card', 'new', moved(PLACES.offer(k), shift.top_right, 46), function () {
      mapOffer(this)
    })
  if (menu)
    add('menu', 'Menu', 'new', moved(PLACES.menu(k), chatTop, 16), function () {
      mapMenu(this)
    })
  return out
}
// Only what the map decides: a new or moved widget against anything, and anything against the game's HUD.
function mapOverlaps(boxes) {
  const found = []
  boxes.forEach((a, i) => {
    boxes.slice(i + 1).forEach((b) => {
      const free = (x) => (x.kind === 'hud' && !x.moved) || x.kind === 'chat'
      if ((a.kind === 'game' && b.kind === 'game') || (free(a) && free(b))) return
      const w = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x),
        h = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y)
      if (w > 0 && h > 0) found.push({ a, b, x: Math.max(a.x, b.x), y: Math.max(a.y, b.y), w, h })
    })
  })
  return found
}
function mapList(found) {
  const el = $('#overlaps')
  el.textContent = ''
  const lines = found.length
    ? found.map(({ a, b }) => {
        const game = a.kind === 'game' || b.kind === 'game',
          chat = a.kind === 'chat' || b.kind === 'chat'
        return {
          s: `${a.name} and ${b.name}: ${game ? "ours draws over the game's HUD, both are hard to read" : chat ? 'ours draws over the chat' : 'one covers the other'}.`,
          warn: game || !chat,
        }
      })
    : [{ s: 'None.', warn: false }]
  for (const { s, warn } of lines) {
    const li = document.createElement('li')
    li.textContent = s
    li.classList.toggle('warn', warn)
    el.append(li)
  }
}
function mapBounds(boxes, found) {
  const color = { game: '#FF8C59', chat: '#A4A9C4', hud: '#FFFFFF', new: '#6FF0D8' }
  for (const b of boxes) {
    g.save()
    g.setLineDash(b.kind === 'game' ? [] : [8, 6])
    g.lineWidth = 2
    g.strokeStyle = color[b.kind]
    g.strokeRect(b.x, b.y, b.w, b.h)
    g.restore()
    g.font = '600 14px "Exo 2",sans-serif'
    g.textBaseline = 'top'
    g.textAlign = 'left'
    const w = g.measureText(b.name).width + 8
    // A name stands over its box. That of a part of the game's HUD stands under it, clear of what is drawn inside,
    // unless another box is there.
    const under = { x: b.x, y: b.y + b.h, w, h: 20 },
      taken = boxes.some(
        (o) => o !== b && o.x < under.x + w && under.x < o.x + o.w && o.y < under.y + 20 && under.y < o.y + o.h,
      )
    const ly =
      b.kind !== 'game' ? (b.y >= 20 ? b.y - 20 : b.y + b.h) : taken || under.y + 20 > 1080 ? b.y + b.h - 20 : under.y
    g.fillStyle = 'rgba(0,0,0,.85)'
    g.fillRect(b.x, ly, w, 20)
    g.fillStyle = color[b.kind]
    g.fillText(b.name, b.x + 4, ly + 3)
  }
  g.lineWidth = 3
  g.strokeStyle = '#FF2D2D'
  for (const o of found) g.strokeRect(o.x, o.y, o.w, o.h)
}
const DRAW = {
  map() {
    const boxes = mapBoxes(),
      found = mapOverlaps(boxes)
    hudGame(hudLayout())
    for (const b of boxes) if (b.draw) b.draw()
    if (MAP.bounds) mapBounds(boxes, found)
    mapList(found)
  },
  hud() {
    if (T.show_chat) chat(false)
    corner()
    if (T.show_kill_feed) hudFeed(324)
    if (T.show_status) hudStatus(324 + 5 * (fs() + 16) + 14)
    if (T.show_countdown) hudCountdown()
    if (T.show_announcement) hudAnnouncement()
    hudNotifications()
    hudProgress()
    actionPrompt()
  },
  world() {
    if (T.show_chat) chat(false)
    label3d(1180, 600, 'Press F to enter the shop')
    nametag(760, 560, 'mira', '7')
    nametag(1320, 660, 'Nyx', '12 AFK')
    corner()
  },
  chat() {
    if (T.show_chat) chat(true)
    else DRAW.world()
    corner()
  },
  list() {
    DRAW.world()
    const items = ['Downtown', 'Harbor', 'The strip', 'Random spot'],
      rowH = fs() + 26,
      w = 720,
      x = 600,
      h = Math.round(fs() * 1.45 + 22 + 46 + items.length * rowH + fs() + 26 + 40),
      y = (1080 - h) / 2
    panel(x, y, w, h)
    const body = head(x, y, w, 'Pick a spawn point')
    items.forEach((s, i) => {
      const yy = body + i * rowH,
        sel = i === 1
      if (sel) {
        band(x + 30, yy + 2, x + 30, yy + rowH - 2, 0, w - 60, T.color_accent, 0.32)
        node(x + 48, yy + rowH / 2, 7)
      }
      text(s, x + 70, yy + (rowH - fs()) / 2, fs(), sel ? 0xffffff : T.color_text, {
        w: sel ? 600 : 400,
        shadow: false,
      })
    })
    const by = y + h - fs() - 26 - 22
    button(x + 30, by, 170, fs() + 26, 'Spawn', 'main')
    button(x + 210, by, 170, fs() + 26, 'Cancel', 'sub')
  },
  input() {
    DRAW.world()
    const fh = fs() + 20,
      w = 720,
      x = 600,
      h = Math.round(fs() * 1.45 + 22 + 46 + fs() + 10 + fh + 14 + fs() + 26 + 40),
      y = (1080 - h) / 2
    panel(x, y, w, h)
    const body = head(x, y, w, 'License plate')
    text('Type the plate of your car, up to 8 characters.', x + 30, body, fs(), T.color_text, { shadow: false })
    const fy = body + fs() + 10
    g.fillStyle = rgb(T.color_text, 0.06)
    g.fillRect(x + 30, fy, w - 60, fh)
    text('DARQ 777', x + 44, fy + 10, fs(), T.color_text, { shadow: false })
    trace([
      [x + 30, fy + fh],
      [x + w - 30, fy + fh],
    ])
    const by = y + h - fs() - 26 - 22
    button(x + 30, by, 170, fs() + 26, 'Save', 'main')
    button(x + 210, by, 170, fs() + 26, 'Cancel', 'sub')
  },
  table() {
    DRAW.world()
    const rowH = fs() + 26,
      w = 720,
      x = 600,
      h = Math.round(fs() * 1.45 + 22 + 46 + (TABLE_ROWS.length + 1) * rowH + fs() + 26 + 40),
      y = (1080 - h) / 2
    panel(x, y, w, h)
    const body = head(x, y, w, 'Scores')
    tableBody(x + 70, body, w - 100, rowH, 1)
    const by = y + h - fs() - 26 - 22
    button(x + 30, by, 170, fs() + 26, 'Pick', 'main')
    button(x + 210, by, 170, fs() + 26, 'Close', 'sub')
  },
  score() {
    DRAW.world()
    const rowH = fs() + 26,
      w = 720,
      x = 600,
      h = 94 + (TABLE_ROWS.length + 1) * rowH + 15,
      y = (1080 - h) / 2
    panel(x, y, w, h)
    head(x, y, w, 'Scores')
    tableBody(x + 30, y + 94, w - 60, rowH, -1)
  },
  players() {
    DRAW.world()
    if (!T.show_player_list) return
    const names = [
      'darkstussy',
      'rook_ls',
      'Viper228',
      'mira',
      'Nyx',
      'ronin_88',
      'alex.exe',
      'Dmitry',
      'Tolik',
      'grey_fox',
      'Lena',
      'noname_31',
      'Kirill',
      'Max1m',
      'Sasha',
      'dead_pixel',
    ]
    const ids = [0, 3, 5, 7, 12, 14, 15, 18, 21, 22, 26, 27, 31, 33, 40, 41]
    const pings = [38, 61, 112, 45, 29, 87, 140, 52, 33, 74, 0, 95, 41, 66, 203, 58],
      per = 8,
      rowH = fs() + 26,
      col = 435,
      w = col * 2 + 30,
      bodyTop = 94,
      h = bodyTop + per * rowH + 15,
      x = (1920 - w) / 2,
      y = (1080 - h) / 2
    panel(x, y, w, h)
    head(x, y, w, 'Players', String(names.length))
    names.forEach((n, i) => {
      const xx = x + 15 + Math.floor(i / per) * col,
        yy = y + bodyTop + (i % per) * rowH,
        tyy = yy + (rowH - fs()) / 2
      if (i === 0) {
        band(xx, yy + 2, xx, yy + rowH - 2, 0, col - 10, T.color_accent, 0.32)
        node(xx + 16, yy + rowH / 2, 6)
      }
      text(String(ids[i]), xx + 34 + tw('0000', fs()), tyy, fs(), T.color_time, { align: 'right', shadow: false })
      // As the client: the name stops short of the ping column, which stands at the column's right edge.
      const pingEnd = xx + col - 24,
        nameEnd = T.show_player_list_ping ? pingEnd - tw('00000 ms', fs()) - 12 : pingEnd
      g.save()
      g.beginPath()
      g.rect(xx, yy, nameEnd - xx, rowH)
      g.clip()
      text(n, xx + 48 + tw('0000', fs()), tyy, fs(), i === 0 ? 0xffffff : T.color_text, {
        w: i === 0 ? 600 : 400,
        shadow: false,
      })
      g.restore()
      if (T.show_player_list_ping) {
        const ping = pings[i] ? `${pings[i]} ms` : '-'
        text(ping, pingEnd, tyy, fs(), T.color_time, { align: 'right', shadow: false })
      }
    })
  },
  keys() {
    DRAW.world()
    const groups = [
      [
        'Core',
        [
          ['Chat', 'T'],
          ['Player list', 'Tab'],
          ['Screenshot', 'F8'],
        ],
      ],
      [
        'Platform',
        [
          ['Vehicle engine', '2'],
          ['Vehicle lights', 'L'],
          ['Enter as passenger', 'Press a key...'],
        ],
      ],
      ['Server', [['Wave', 'H']]],
    ]
    const rowH = fs() + 30,
      w = 720,
      x = 600,
      rows = groups.reduce((n, gr) => n + gr[1].length, 0),
      h = Math.min(
        1000,
        Math.round(fs() * 1.45 + 22 + 46 + rows * rowH + groups.length * (fs() + 14) + fs() + 24 + 36),
      ),
      y = (1080 - h) / 2
    panel(x, y, w, h)
    let yy = head(x, y, w, 'Key bindings')
    for (const [title, list] of groups) {
      text(title, x + 30, yy, fs(), T.color_accent, { w: 600, shadow: false })
      yy += fs() + 14
      for (const [lab, k] of list) {
        const by = yy,
          bh = fs() + 20,
          bw = 190,
          bx = x + w - 30 - 44 - 10 - bw,
          on = k.startsWith('Press')
        text(lab, x + 30, by + 10, fs(), T.color_text, { shadow: false })
        cut(bx, by, bw, bh, Math.min(11, bh * 0.25), false)
        if (on) {
          g.fillStyle = lineGrad(bx, bx + bw, 1, 0)
          g.fill()
        } else {
          g.fillStyle = rgb(T.color_text, 0.05)
          g.fill()
          g.lineWidth = 1
          g.strokeStyle = rgb(T.color_text, 0.32)
          g.stroke()
        }
        text(k, bx + bw / 2, by + 10, fs(), on ? textOnGradient(T.color_line, T.color_accent) : T.color_text, {
          w: 600,
          align: 'center',
          shadow: false,
        })
        text('×', bx + bw + 10 + 22, by + 10, fs(), T.color_time, { w: 600, align: 'center', shadow: false })
        yy += rowH
      }
    }
    button(x + 30, y + h - fs() - 24 - 22, 240, fs() + 24, 'Reset to defaults', 'sub')
  },
  // A player's own screen: shown for how it sits on the theme, its values are the player's. Not dimmed, the chat is what they judge.
  chatset() {
    if (T.show_chat) chat(true, true)
    const sliders = [
      ['Height', T.chat_rows + ' rows', 0.3],
      ['Width', Math.round(T.chat_width * 100) + '%', 0.5],
      ['Text size', fs() + ' px', 0.33],
      ['Messages stay', '12 s', 0.33],
      ['Background', Math.round(T.opacity * 100) + '%', T.opacity],
    ]
    const slide = fs() + 36,
      w = 560,
      h = Math.round(fs() * 1.45 + 68 + (fs() + 12) * 2 + slide * 5 + fs() + 14 + fs() + 24 + fs() + 26 + 44),
      x = (1920 - w) / 2,
      y = (1080 - h) / 2
    cut(x, y, w, h, 24, true)
    g.fillStyle = rgb(T.color_panel, clamp(T.opacity + 0.2, 0, 1))
    g.fill()
    g.lineWidth = 1
    g.strokeStyle = rgb(T.color_text, 0.08)
    g.stroke()
    let yy = head(x, y, w, 'Chat settings')
    const ix = x + 30,
      iw = w - 60
    const slider = ([lab, val, share]) => {
      text(lab, ix, yy, fs(), T.color_text, { shadow: false })
      text(val, ix + iw, yy, fs(), T.color_time, { align: 'right', shadow: false })
      const ty = yy + fs() + 14,
        at = ix + iw * share
      g.fillStyle = rgb(T.color_text, 0.18)
      g.fillRect(ix, ty, iw, 2)
      trace(
        [
          [ix, ty + 1],
          [at, ty + 1],
        ],
        { span: [ix, ix + iw] },
      )
      node(at, ty + 1, 5)
      yy += slide
    }
    text('Size', ix, yy, fs(), T.color_accent, { w: 600, shadow: false })
    yy += fs() + 12
    sliders.slice(0, 3).forEach(slider)
    text("Limited so that the chat stays off the game's HUD.", ix, yy, fs() * 0.83, T.color_time, { shadow: false })
    yy += fs() + 14
    text('Behavior', ix, yy, fs(), T.color_accent, { w: 600, shadow: false })
    yy += fs() + 12
    text('Time stamps', ix, yy + 7, fs(), T.color_text, { shadow: false })
    button(ix + iw - 74, yy, 74, fs() + 14, 'On', 'main')
    yy += fs() + 24
    sliders.slice(3).forEach(slider)
    const by = y + h - fs() - 26 - 20
    button(ix, by, 170, fs() + 26, 'Done', 'main')
    button(ix + 180, by, 240, fs() + 26, "Use the server's", 'sub')
  },
}

// Backdrops are drawn here, so the page ships no game art. A server owner checks against their own frame with "Use my screenshot".
const SCENES = {
  day: {
    label: 'Bright day',
    sky: ['#7FC4EA', '#DCEFF5'],
    ground: ['#C9B896', '#8C7F66'],
    far: '#8FA6AE',
    near: '#6D7A78',
    sun: 'rgba(255,250,225,.75)',
  },
  dusk: {
    label: 'Dusk',
    sky: ['#2B2E5A', '#E9926B'],
    ground: ['#6B5A58', '#2E2A33'],
    far: '#4A4560',
    near: '#2C2A40',
    sun: 'rgba(255,190,130,.55)',
  },
  night: {
    label: 'Night',
    sky: ['#05070F', '#141A33'],
    ground: ['#1B1E2A', '#0B0D14'],
    far: '#141829',
    near: '#0C0F1C',
    sun: 'rgba(120,140,220,.12)',
  },
}
const sceneCache = {}
function drawScene(name) {
  if (sceneCache[name]) return sceneCache[name]
  const c = document.createElement('canvas')
  c.width = 1920
  c.height = 1080
  const s = c.getContext('2d'),
    S = SCENES[name],
    hz = 470
  let l = s.createLinearGradient(0, 0, 0, hz)
  l.addColorStop(0, S.sky[0])
  l.addColorStop(1, S.sky[1])
  s.fillStyle = l
  s.fillRect(0, 0, 1920, hz)
  const sun = s.createRadialGradient(1480, 330, 10, 1480, 330, 520)
  sun.addColorStop(0, S.sun)
  sun.addColorStop(1, 'rgba(255,255,255,0)')
  s.fillStyle = sun
  s.fillRect(0, 0, 1920, hz)
  let seed = 7
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  for (const [col, base, hmin, hmax] of [
    [S.far, hz, 60, 200],
    [S.near, hz, 30, 120],
  ]) {
    s.fillStyle = col
    let x = -20
    while (x < 1920) {
      const w = 50 + rnd() * 110,
        h = hmin + rnd() * (hmax - hmin)
      s.fillRect(x, base - h, w, h)
      x += w + rnd() * 14
    }
  }
  l = s.createLinearGradient(0, hz, 0, 1080)
  l.addColorStop(0, S.ground[0])
  l.addColorStop(1, S.ground[1])
  s.fillStyle = l
  s.fillRect(0, hz, 1920, 610)
  s.strokeStyle = 'rgba(255,255,255,.28)'
  s.lineWidth = 6
  s.setLineDash([70, 60])
  s.beginPath()
  s.moveTo(960, hz + 6)
  s.lineTo(960, 1080)
  s.stroke()
  s.setLineDash([])
  s.strokeStyle = 'rgba(255,255,255,.2)'
  s.lineWidth = 5
  for (const dx of [-1100, 1100]) {
    s.beginPath()
    s.moveTo(960 + dx * 0.06, hz + 4)
    s.lineTo(960 + dx, 1080)
    s.stroke()
  }
  return (sceneCache[name] = c)
}
function frame() {
  if (custom) g.drawImage(custom, 0, 0, 1920, 1080)
  else g.drawImage(drawScene(scene), 0, 0)
  $('#mapbar').hidden = screen !== 'map'
  DRAW[screen]()
}

// Colors the generated call as the documentation's code blocks do; the text stays the same for copying.
function highlight(src) {
  const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;')
  return src
    .split('\n')
    .map((line) => {
      if (line.startsWith('--')) return `<span class="c">${esc(line)}</span>`
      return esc(line).replace(
        /("(?:[^"\\]|\\.)*")|\b(0x[0-9A-F]+|\d[\d.]*|true|false)\b|(=)|(?<=dlmp\.)(\w+)/g,
        (_m, s, n, k, f) =>
          s
            ? `<span class="s">${s}</span>`
            : n
              ? `<span class="n">${n}</span>`
              : k
                ? `<span class="k">${k}</span>`
                : `<span class="f">${f}</span>`,
      )
    })
    .join('\n')
}

// Controls.
function luaText() {
  const lines = []
  for (const k of Object.keys(DEFAULTS)) {
    if (T[k] === DEFAULTS[k]) continue
    if (k.startsWith('mode_') || k.startsWith('place_') || k.startsWith('scale_')) continue
    const v = k.startsWith('color_') ? lua0x(T[k]) : typeof T[k] === 'string' ? JSON.stringify(T[k]) : String(T[k])
    lines.push(`    ${k} = ${v},`)
  }
  // The components of the game's own HUD go as one table,
  const modes = HUD_COMPONENTS.filter(([c]) => T['mode_' + c] !== DEFAULTS['mode_' + c]).map(
    ([c]) => `${c} = ${T['mode_' + c] === 'hidden' ? 'false' : `"${T['mode_' + c]}"`}`,
  )
  if (modes.length) lines.push(`    game_hud = { ${modes.join(', ')} },`)
  // and so do their places and their scales, a table each.
  for (const [field, quote] of [
    ['place', true],
    ['scale', false],
  ]) {
    const changed = HUD_COMPONENTS.filter(([c]) => T[`${field}_${c}`] !== DEFAULTS[`${field}_${c}`]).map(
      ([c]) => `${c} = ${quote ? JSON.stringify(T[`${field}_${c}`]) : T[`${field}_${c}`]}`,
    )
    if (changed.length) lines.push(`    game_hud_${field} = { ${changed.join(', ')} },`)
  }
  return lines.length
    ? 'dlmp.set_ui_theme({\n' + lines.join('\n') + '\n})'
    : '-- The default theme: nothing to set.\ndlmp.reset_ui_theme()'
}
function contrast() {
  const lum = (n) => {
    const f = (c) => {
      c /= 255
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
    }
    return 0.2126 * f((n >> 16) & 255) + 0.7152 * f((n >> 8) & 255) + 0.0722 * f(n & 255)
  }
  const a = T.opacity * 0.85,
    behind = [16, 8, 0].reduce((v, s) => v | (Math.round(((T.color_panel >> s) & 255) * a + 255 * (1 - a)) << s), 0)
  const l1 = lum(T.color_text),
    l2 = lum(behind),
    r = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05),
    el = $('#contrast')
  el.textContent =
    `Text on the brightest frame: ${r.toFixed(1)}:1. ` +
    (r < 4.5 ? 'Hard to read: raise Darkness or darken it.' : 'Readable.')
  el.classList.toggle('warn', r < 4.5)
}
function sync() {
  $('#lua').innerHTML = highlight(luaText())
  contrast()
  for (const [k] of COLORS) $('#t-' + k).value = toHex(T[k]).toLowerCase()
  for (const k of Object.keys(RANGES)) {
    $('#t-' + k).value = T[k]
    $('#o-' + k).value = T[k]
  }
  for (const [k] of SHOWS) $('#t-' + k).checked = T[k]
  $('#radar_zoom_out').checked = T.radar_zoom_out
  $('#font').value = T.font
  for (const k of TEXTS) $('#' + k).value = T[k]
  for (const [k] of STYLES) $('#t-' + k).value = T[k]
  $('#radar_mode').value = T.mode_radar
  $('#radar-look').disabled = T.mode_radar !== 'core'
  for (const [c] of HUD_COMPONENTS) {
    $('#t-mode_' + c).value = T['mode_' + c]
    $('#t-place_' + c).value = T['place_' + c]
    $('#t-scale_' + c).value = T['scale_' + c]
  }
  const shrunk = hudLayout().shrunk
  $('#places-note').textContent = shrunk.length ? `Does not fit and is drawn smaller: ${shrunk.join(', ')}.` : ''
  root.querySelectorAll('#presets button').forEach((b) => {
    const p = { ...DEFAULTS, ...PRESETS[b.textContent] }
    b.setAttribute(
      'aria-pressed',
      Object.keys(DEFAULTS).every((k) =>
        k.startsWith('color_') || k === 'opacity' || k === 'glow' ? p[k] === T[k] : true,
      ),
    )
  })
  frame()
}
function buildControls() {
  for (const [k, lab, note] of COLORS) {
    const d = document.createElement('div')
    d.className = 'color'
    d.innerHTML = `<input type="color" id="t-${k}"><label for="t-${k}">${lab}${note ? `<small>${note}</small>` : ''}</label>`
    d.querySelector('input').oninput = (e) => {
      T[k] = parseInt(e.target.value.slice(1), 16)
      sync()
    }
    $('#colors').append(d)
  }
  for (const [k, [lab, mn, mx, st, where]] of Object.entries(RANGES)) {
    const d = document.createElement('div')
    d.className = 'range'
    d.innerHTML = `<label for="t-${k}">${lab}</label><output id="o-${k}" for="t-${k}"></output><input type="range" id="t-${k}" min="${mn}" max="${mx}" step="${st}">`
    d.querySelector('input').oninput = (e) => {
      T[k] = +e.target.value
      sync()
    }
    $(where).append(d)
  }
  for (const [k, lab] of SHOWS) {
    const d = document.createElement('label')
    d.innerHTML = `<input type="checkbox" id="t-${k}"> ${lab}`
    d.querySelector('input').onchange = (e) => {
      T[k] = e.target.checked
      sync()
    }
    $('#shows').append(d)
  }
  $('#font').onchange = (e) => {
    T.font = e.target.value
    sync()
  }
  $('#radar_zoom_out').onchange = (e) => {
    T.radar_zoom_out = e.target.checked
    sync()
  }
  // The limit is in UTF-8 bytes, which maxlength does not count.
  const fit = (s) => {
    const enc = new TextEncoder()
    while (enc.encode(s).length > 31) s = [...s].slice(0, -1).join('')
    return s
  }
  for (const k of TEXTS)
    $('#' + k).oninput = (e) => {
      T[k] = k in CHOICES ? e.target.value : fit(e.target.value)
      e.target.value = T[k]
      sync()
    }
  for (const [k, lab] of [...STYLES].reverse()) {
    const d = document.createElement('div')
    d.className = 'pick'
    d.innerHTML = `<label for="t-${k}">${lab}</label> <select id="t-${k}">${LOOKS.map(([id, name]) => `<option value="${id}">${name}</option>`).join('')}</select>`
    d.querySelector('select').onchange = (e) => {
      T[k] = e.target.value
      sync()
    }
    $('#shows').after(d)
  }
  $('#radar_mode').onchange = (e) => {
    T.mode_radar = e.target.value
    sync()
  }
  for (const [c, lab] of HUD_COMPONENTS) {
    const d = document.createElement('div')
    d.className = 'pick place'
    const options = (items) => items.map(([id, name]) => `<option value="${id}">${name}</option>`).join('')
    d.innerHTML = `<label for="t-mode_${c}">${lab}</label> <select id="t-mode_${c}">${options(HUD_MODES)}</select> <select id="t-place_${c}" aria-label="${lab} place">${options(HUD_PLACES)}</select> <input type="number" id="t-scale_${c}" min="0.75" max="1.5" step="0.05" aria-label="${lab} scale">`
    for (const field of ['mode', 'place'])
      d.querySelector(`#t-${field}_${c}`).onchange = (e) => {
        T[`${field}_${c}`] = e.target.value
        sync()
      }
    d.querySelector('input').onchange = (e) => {
      T['scale_' + c] = clamp(Math.round(+e.target.value * 100) / 100 || 1, 0.75, 1.5)
      sync()
    }
    $('#places').append(d)
  }
  for (const name of Object.keys(PRESETS)) {
    const b = document.createElement('button')
    b.textContent = name
    b.onclick = () => {
      for (const k of Object.keys(DEFAULTS))
        if (k.startsWith('color_') || k === 'opacity' || k === 'glow') T[k] = DEFAULTS[k]
      Object.assign(T, PRESETS[name])
      sync()
    }
    $('#presets').append(b)
  }
  const tabs = (where, items, get, set) => {
    for (const [id, label] of items) {
      const b = document.createElement('button')
      b.textContent = label
      b.setAttribute('aria-pressed', id === get())
      b.onclick = () => {
        set(id)
        $(where)
          .querySelectorAll('button')
          .forEach((x) => {
            x.setAttribute('aria-pressed', x === b)
          })
        frame()
      }
      $(where).append(b)
    }
  }
  tabs(
    '#screens',
    SCREENS,
    () => screen,
    (id) => {
      screen = id
    },
  )
  for (const [k, lab] of MAP_STATES) {
    const d = document.createElement('label')
    d.innerHTML = `<input type="checkbox"> ${lab}`
    const c = d.querySelector('input')
    c.checked = MAP[k]
    c.onchange = () => {
      MAP[k] = c.checked
      frame()
    }
    $('#mapstates').append(d)
  }
  tabs(
    '#scenes',
    Object.entries(SCENES).map(([id, s]) => [id, s.label]),
    () => scene,
    (id) => {
      scene = id
      custom = null
    },
  )
}
// The checks dlmp.set_ui_theme makes, so the editor never hands out a theme the server rejects.
function valid(k, v) {
  if (!Object.hasOwn(DEFAULTS, k) || typeof v !== typeof DEFAULTS[k]) return false
  if (typeof v === 'number' && !Number.isFinite(v)) return false
  if (k === 'font') return v === 'sans' || v === 'mono'
  if (k in CHOICES) return CHOICES[k].includes(v)
  if (k.startsWith('label')) return new TextEncoder().encode(v).length <= 31 && !/\p{Cc}/u.test(v)
  if (k.startsWith('style_')) return LOOKS.some(([id]) => id === v)
  if (k.startsWith('mode_')) return HUD_MODES.some(([id]) => id === v)
  if (k.startsWith('place_')) return HUD_PLACES.some(([id]) => id === v)
  if (k.startsWith('scale_')) return v >= 0.75 && v <= 1.5
  if (k.startsWith('color_')) return Number.isInteger(v) && v >= 0 && v <= 0xffffff
  if ((k === 'font_size' || k === 'chat_rows' || k === 'radar_frame') && !Number.isInteger(v)) return false
  if (k in RANGES) return v >= RANGES[k][1] && v <= RANGES[k][2]
  return true
}
// A quoted Lua string with the escapes a theme needs; null for any other escape.
function luaString(raw) {
  const ESC = { '\\': '\\', '"': '"', "'": "'", n: '\n', t: '\t' }
  let ok = true
  const s = raw.slice(1, -1).replace(/\\(.)/g, (_, c) => {
    if (c in ESC) return ESC[c]
    ok = false
    return ''
  })
  return ok ? s : null
}
function readTheme(src) {
  const next = { ...DEFAULTS },
    unknown = []
  // The tables of the game's HUD first: their keys are component names, which mean nothing outside them.
  src = src.replace(/\bgame_hud(_place|_scale|)\s*=\s*\{([^}]*)\}/g, (_, field, body) => {
    const prefix = field ? field.slice(1) + '_' : 'mode_'
    for (const m of body.matchAll(/(\w+)\s*=\s*("[^"]*"|'[^']*'|-?[\d.]+|true|false)/g)) {
      const raw = m[2]
      let v = raw === 'true' ? true : raw === 'false' ? false : /^["']/.test(raw) ? raw.slice(1, -1) : Number(raw)
      // A mode is also a boolean: hidden, or shown as the built-in UI draws it unless the theme said otherwise.
      if (!field && typeof v === 'boolean') v = !v ? 'hidden' : next['mode_' + m[1]] === 'game' ? 'game' : 'core'
      else if (!field && v === 'hidden') v = null
      if (valid(prefix + m[1], v)) next[prefix + m[1]] = v
      else unknown.push(m[1])
    }
    return ''
  })
  for (const m of src.matchAll(
    /(\w+)\s*=\s*("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|0[xX][0-9a-fA-F]+|-?[\d.]+|true|false)/g,
  )) {
    const [, k, raw] = m
    const v =
      raw === 'true' ? true : raw === 'false' ? false : raw[0] === '"' || raw[0] === "'" ? luaString(raw) : Number(raw)
    if (valid(k, v)) next[k] = v
    else unknown.push(k)
  }
  return { next, unknown }
}
function diff() {
  const o = {}
  for (const k of Object.keys(DEFAULTS)) if (T[k] !== DEFAULTS[k]) o[k] = T[k]
  return o
}
const flash = (b, msg) => {
  const t = b.textContent
  b.textContent = msg
  setTimeout(() => {
    b.textContent = t
  }, 1600)
}
function copy(b, s) {
  navigator.clipboard.writeText(s).then(
    () => flash(b, 'Copied'),
    () => flash(b, 'Copy failed: select it by hand'),
  )
}
function fromHash() {
  if (!location.hash) return
  try {
    const o = JSON.parse(decodeURIComponent(location.hash.slice(1))),
      next = o.v === LINK_VERSION ? { ...DEFAULTS } : { ...DEFAULTS, ...LINK_V1_DEFAULTS }
    for (const [k, v] of Object.entries(o)) if (valid(k, v)) next[k] = v
    // Links from before the modes carry the zone name's visibility alone, and the oldest ones name the corner label
    // and the zone name differently.
    if (o.game_hud_zone_name === false || o.show_zone_name === false) next.mode_zone_name = 'hidden'
    if (o.show_hud === false) next.show_corner_label = false
    T = next
  } catch {
    T = { ...DEFAULTS }
  }
}

// Wires a freshly rendered editor; the theme and the chosen screen stay between visits within the session.
export function mountThemeEditor(el) {
  root = el
  game = $('#game')
  g = game.getContext('2d')
  custom = null
  $('#copy').onclick = (e) => copy(e.target, $('#lua').textContent)
  $('#link').onclick = (e) =>
    copy(
      e.target,
      location.href.split('#')[0] + '#' + encodeURIComponent(JSON.stringify({ v: LINK_VERSION, ...diff() })),
    )
  $('#reset').onclick = () => {
    T = { ...DEFAULTS }
    sync()
  }
  $('#load').onclick = () => {
    const { next, unknown } = readTheme($('#paste').value),
      n = $('#pasteNote')
    T = next
    sync()
    n.textContent = unknown.length ? `Skipped, unknown or out of range: ${unknown.join(', ')}.` : 'Theme opened.'
    n.classList.toggle('warn', unknown.length > 0)
  }
  $('#shot').onchange = (e) => {
    const f = e.target.files[0]
    if (!f) return
    const i = new Image()
    i.onload = () => {
      custom = i
      $('#scenes')
        .querySelectorAll('button')
        .forEach((x) => {
          x.setAttribute('aria-pressed', false)
        })
      frame()
    }
    i.src = URL.createObjectURL(f)
  }
  buildControls()
  fromHash()
  sync()
  if (document.fonts)
    for (const f of [
      '400 20px "Exo 2"',
      '600 20px "Exo 2"',
      '400 20px "Noto Sans Mono"',
      '700 20px Oxanium',
      '600 20px Teko',
    ])
      document.fonts
        .load(f, 'AЯ1')
        .then(frame)
        .catch(() => {})
}
