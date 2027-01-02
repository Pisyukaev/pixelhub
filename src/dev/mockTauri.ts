/**
 * Dev-only Tauri IPC mock so the UI can be developed in a plain browser
 * (`pnpm dev`, http://localhost:1420) without the Rust backend or a device.
 * Loaded from main.ts only when `import.meta.env.DEV` and not inside Tauri.
 */
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks';

const devices = [
  {
    name: 'Times Gate',
    mac_address: 'a8:03:2a:11:22:33',
    device_type: 'Times Gate',
    ip_address: '192.168.1.42',
    signal_strength: null,
    is_connected: true,
    device_id: 300012345,
  },
  {
    name: 'Pixoo 64',
    mac_address: 'a8:03:2a:44:55:66',
    device_type: 'Pixoo 64',
    ip_address: '192.168.1.57',
    signal_strength: null,
    is_connected: true,
    device_id: 300067890,
  },
  {
    name: 'AstroToo',
    mac_address: 'a8:03:2a:77:88:99',
    device_type: 'AstroToo',
    ip_address: '192.168.1.88',
    signal_strength: null,
    is_connected: true,
    device_id: 300396998,
  },
];

const deviceSettings: Record<string, unknown> = {
  brightness: 70,
  rotation_flag: 0,
  date_format: 'dd.mm.yyyy',
  time24_flag: 1,
  temperature_mode: 0,
  mirror_flag: 0,
  light_switch: 1,
};

// Like newer Times Gate firmware: settings are only returned with a LocalToken.
const tokenRequiredIps = new Set(['192.168.1.42']);
const localTokens = new Map<string, number>();

// DHCP: `__mockMoveDevice('192.168.1.42', '192.168.1.77')` gives a device a new
// IP; the next scan (Rescan, or reload the page) finds it there.
(window as unknown as { __mockMoveDevice: (from: string, to: string) => void }).__mockMoveDevice = (from, to) => {
  const device = devices.find((d) => d.ip_address === from);
  if (!device) return;
  device.ip_address = to;
  if (tokenRequiredIps.delete(from)) tokenRequiredIps.add(to);
};

// A device on the LAN that the cloud doesn't report: add it by IP (192.168.1.99).
const lanOnlyIps = new Set(['192.168.1.99']);
// `__mockCloudDown(true)`: the cloud is unreachable (scan finds nothing, no LCD info);
// remembered devices are still shown and answer on the LAN.
let cloudDown = false;
const offlineIps = new Set<string>();

interface MockAssistantSession {
  session_id: string;
  agent: string;
  state: string;
  tool: string | null;
  project: string | null;
  model: string | null;
  context_pct: number | null;
  cost_usd: number | null;
  limit_pct: number | null;
  label: string | null;
  updated_at_ms: number;
  age_secs: number;
}

const mockAssistantSessions = new Map<string, MockAssistantSession>();
const mockAssistantIntegrations = [
  { agent: 'claude', detected: true, installed: false, statusline_installed: false, config_path: '~/.claude/settings.json', note: null },
  { agent: 'antigravity', detected: true, installed: false, statusline_installed: false, config_path: '~/.gemini/config/hooks.json', note: null },
  { agent: 'gemini', detected: true, installed: false, statusline_installed: false, config_path: '~/.gemini/settings.json', note: null },
  { agent: 'cursor', detected: true, installed: false, statusline_installed: false, config_path: '~/.cursor/hooks.json', note: null },
  { agent: 'codex', detected: false, installed: false, statusline_installed: false, config_path: '~/.codex/config.toml', note: null },
  { agent: 'opencode', detected: false, installed: false, statusline_installed: false, config_path: '~/.config/opencode/plugins/pixelhub-status.js', note: null },
];

function upsertMockAssistant(agent: string, state: string, opts: Record<string, unknown> = {}) {
  const id = String(opts.session_id ?? `mock-${agent}`);
  if (state === 'end') {
    mockAssistantSessions.delete(id);
    return;
  }
  const prev = mockAssistantSessions.get(id);
  mockAssistantSessions.set(id, {
    session_id: id,
    agent,
    state,
    tool: typeof opts.tool === 'string' ? opts.tool : state === 'working' ? 'Edit' : null,
    project: typeof opts.project === 'string' ? opts.project : prev?.project ?? 'pixelhub',
    model: typeof opts.model === 'string' ? opts.model : prev?.model ?? (agent === 'claude' ? 'Opus' : null),
    context_pct: typeof opts.context_pct === 'number' ? opts.context_pct : prev?.context_pct ?? 42,
    cost_usd: typeof opts.cost_usd === 'number' ? opts.cost_usd : prev?.cost_usd ?? (agent === 'claude' ? 0.45 : null),
    limit_pct: typeof opts.limit_pct === 'number' ? opts.limit_pct : prev?.limit_pct ?? (agent === 'claude' ? 18 : null),
    label: typeof opts.label === 'string' ? opts.label : null,
    updated_at_ms: Date.now(),
    age_secs: 0,
  });
}

Object.assign(window as unknown as Record<string, unknown>, {
  __mockCloudDown: (on: boolean) => { cloudDown = on; },
  // `__mockDeviceOff('192.168.1.57', true)`: the device doesn't answer on the LAN.
  __mockDeviceOff: (ip: string, off: boolean) => { if (off) offlineIps.add(ip); else offlineIps.delete(ip); },
  // `__mockAssistant('claude', 'waiting', { project: 'pixelhub', context_pct: 58 })`
  __mockAssistant: (agent: string, state: string, opts?: Record<string, unknown>) =>
    upsertMockAssistant(agent, state, opts ?? {}),
  __mockAssistantClear: () => { mockAssistantSessions.clear(); },
});

const answers = (ip: string) =>
  (lanOnlyIps.has(ip) || devices.some((d) => d.ip_address === ip)) && !offlineIps.has(ip);
/** Commands that go to the device itself (not to the cloud or the PC). */
const DEVICE_COMMANDS = new Set([
  'get_device_info', 'set_brightness', 'set_switch_screen', 'set_temperature_mode', 'set_mirror_mode',
  'set_24_hours_mode', 'reboot_device', 'set_ambient_light', 'set_timer', 'set_stopwatch',
  'set_noise_status', 'exit_tool_mode', 'upload_image_data', 'upload_animated_image', 'upload_pixoo_image_data', 'upload_pixoo_animated_image', 'send_live_screen', 'send_pc_metrics',
  'activate_pc_monitor', 'select_lcd_clock', 'select_clock', 'get_active_clock_id',
  'astrotoo_get_capabilities', 'astrotoo_get_clock_info', 'astrotoo_get_screen_snapshot',
  'astrotoo_get_fonts', 'astrotoo_create_watchface',
  'astrotoo_patch_watchface', 'astrotoo_share_watchface',
  'astrotoo_get_brightness', 'astrotoo_set_brightness',
  'astrotoo_set_switch_screen', 'astrotoo_set_time24_flag',
]);

// Mock AstroToo state (480×480 square display, LAN HTTP API on port 9000).
let astrotooNextClockId = 60002;
let astrotooBrightness = 80;
let astrotooScreenOn = true;
let astrotooTime24 = true;
const astrotooClockInfo = {
  clock_id: 60001,
  clock_name: 'Astro Neon',
  name_cn: 'Astro Neon',
  name_en: 'Astro Neon',
  items: [
    {
      item_id: 'DispItem_1',
      disp: 4,
      font: 6,
      size: 112,
      x: 50,
      y: 160,
      w: 380,
      h: 120,
      alig: 3,
      sep: 0,
      angle: 0,
      hier: 0,
      transp: 100,
      animation: 0,
      image_id: 0,
      image_addr: '',
      color_1: '#ffffff',
      color_2: '#000000',
      info: '',
    },
    {
      item_id: 'DispItem_2',
      disp: 153,
      font: 28,
      size: 38,
      x: 90,
      y: 292,
      w: 300,
      h: 52,
      alig: 3,
      sep: 0,
      angle: 0,
      hier: 1,
      transp: 100,
      animation: 0,
      image_id: 0,
      image_addr: '',
      color_1: '#8b95ff',
      color_2: '#000000',
      info: '',
    },
  ],
};

function mockAstroTooSnapshot(): string {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 480;
  const ctx = canvas.getContext('2d')!;
  const grad = ctx.createLinearGradient(0, 0, 480, 480);
  grad.addColorStop(0, '#0d1324');
  grad.addColorStop(1, '#1d1638');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 480, 480);
  ctx.strokeStyle = 'rgba(124, 124, 240, 0.35)';
  ctx.lineWidth = 4;
  ctx.strokeRect(20, 20, 440, 440);
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  ctx.fillStyle = '#ffffff';
  ctx.font = '700 112px "Segoe UI", sans-serif';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(`${hh}:${mm}`, 240, 215);
  ctx.fillStyle = '#9aa4ff';
  ctx.font = '600 32px "Segoe UI", sans-serif';
  ctx.fillText(astrotooClockInfo.clock_name, 240, 315);
  return canvas.toDataURL('image/png');
}

function mockStorePreview(title: string, hue: number, timeText = '12:34'): string {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 240;
  const ctx = canvas.getContext('2d')!;
  const grad = ctx.createLinearGradient(0, 0, 240, 240);
  grad.addColorStop(0, `hsl(${hue} 55% 18%)`);
  grad.addColorStop(1, `hsl(${(hue + 50) % 360} 50% 10%)`);
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 240, 240);
  ctx.strokeStyle = `hsla(${hue} 85% 70% / 0.45)`;
  ctx.lineWidth = 3;
  ctx.strokeRect(12, 12, 216, 216);
  ctx.fillStyle = '#ffffff';
  ctx.font = '700 56px "Segoe UI", sans-serif';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(timeText, 120, 108);
  ctx.fillStyle = `hsl(${hue} 90% 80%)`;
  ctx.font = '500 18px "Segoe UI", sans-serif';
  ctx.fillText(title.slice(0, 18), 120, 168);
  return canvas.toDataURL('image/png');
}

const MOCK_STORE_CATEGORIES = [
  { classify_id: 4, name: 'Classic', icon_url: '' },
  { classify_id: 24, name: 'Styled Pixel Art Clock', icon_url: '' },
  { classify_id: 26, name: 'Loop Playlists', icon_url: '' },
  { classify_id: 110, name: 'Multi-Info Dashboards', icon_url: '' },
  { classify_id: 108, name: 'Retro Tech', icon_url: '' },
];

const MOCK_LCD_CATEGORIES = [
  { classify_id: 4, name: 'Normal', icon_url: '' },
  { classify_id: 24, name: 'Pixel Art', icon_url: '' },
  { classify_id: 6, name: 'Financial', icon_url: '' },
  { classify_id: 12, name: 'Tools', icon_url: '' },
  { classify_id: 26, name: 'Plan', icon_url: '' },
];

const MOCK_LCD_CLOCKS: Record<number, { clock_id: number; name: string; hue: number; time: string }[]> = {
  4: [
    { clock_id: 108, name: 'Mondrian Pixel Art', hue: 20, time: '10:08' },
    { clock_id: 137, name: 'Neon Time', hue: 260, time: '22:15' },
    { clock_id: 12, name: 'Neon Clock', hue: 190, time: '12:00' },
    { clock_id: 139, name: 'Retro Flip', hue: 40, time: '14:30' },
  ],
  24: [
    { clock_id: 122, name: 'Wrist Watch', hue: 145, time: '09:41' },
    { clock_id: 132, name: 'Sleeping Kitty', hue: 315, time: '23:55' },
  ],
  6: [
    { clock_id: 196, name: 'U.S. Stocks', hue: 130, time: 'AAPL' },
    { clock_id: 7, name: 'Cryptocurrency', hue: 45, time: 'BTC' },
  ],
  12: [
    { clock_id: 104, name: 'Message Board', hue: 210, time: 'MSG' },
    { clock_id: 252, name: 'Twitch Stats', hue: 275, time: 'LIVE' },
  ],
  26: [
    { clock_id: 201, name: 'Plan1', hue: 280, time: 'PLAN' },
  ],
};

let mockPixooClockId = 108;

const MOCK_STORE_CLOCKS: Record<number, { clock_id: number; name: string; hue: number; time: string }[]> = {
  4: [
    { clock_id: 2214, name: 'Minimalist Time', hue: 230, time: '09:41' },
    { clock_id: 2122, name: 'Print Calendar', hue: 20, time: '14:20' },
    { clock_id: 2130, name: 'Grid Time', hue: 165, time: '18:05' },
    { clock_id: 2124, name: 'Megastructure Time', hue: 270, time: '22:15' },
    { clock_id: 3278, name: 'Jelly Time', hue: 320, time: '12:00' },
    { clock_id: 3301, name: 'Night Mono', hue: 205, time: '23:59' },
  ],
  24: [
    { clock_id: 4101, name: 'Pixel Sunrise', hue: 35, time: '07:30' },
    { clock_id: 4102, name: 'Neon Cat', hue: 300, time: '21:10' },
    { clock_id: 4103, name: 'Ocean Breeze', hue: 190, time: '15:45' },
    { clock_id: 4104, name: 'Forest Cabin', hue: 120, time: '08:15' },
  ],
  26: [
    { clock_id: 2264, name: 'Loop Playlist 1', hue: 280, time: 'LOOP' },
  ],
  110: [
    { clock_id: 5101, name: 'Desk Stats', hue: 215, time: '11:22' },
    { clock_id: 5102, name: 'Weather Hub', hue: 180, time: '16:40' },
    { clock_id: 5103, name: 'Pro Split', hue: 255, time: '19:00' },
  ],
  108: [
    { clock_id: 6101, name: 'Amber CRT', hue: 40, time: '10:08' },
    { clock_id: 6102, name: 'Matrix Green', hue: 135, time: '03:14' },
    { clock_id: 6103, name: 'Flip Retro', hue: 10, time: '17:55' },
  ],
};

const mockClockConfigs = new Map<number, {
  item_type: number;
  item_id: string;
  item_name: string;
  item_value: string;
  item_value_name: string;
  invisible: boolean;
  selection_ids: string[];
  selection_names: string[];
  show_by_other_item_id: string;
  show_by_other_item_value: string;
}[]>([
  [60001, [
    { item_type: 6, item_id: 'DispId', item_name: 'Widgets', item_value: '', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 1012, item_id: 'SubClockId_0', item_name: 'Sub widget', item_value: '1737', item_value_name: 'Cyber Currency', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 6, item_id: 'DispId', item_name: 'World clock', item_value: '', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 2, item_id: 'TimeSiwtch1', item_name: 'City 1', item_value: '1', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 8, item_id: 'WorldTimeSearch1', item_name: 'Select time zone', item_value: 'MSK-3#Moscow#', item_value_name: 'Europe/Moscow', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 2, item_id: 'TimeSiwtch2', item_name: 'City 2', item_value: '1', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 8, item_id: 'WorldTimeSearch2', item_name: 'Select time zone', item_value: 'GMT0BST,M3.5.0/1,M10.5.0#London#', item_value_name: 'Europe/London', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
  ]],
  [1737, [
    { item_type: 8, item_id: 'CurrencySearchV2ID1', item_name: 'Digital currency', item_value: 'BTC', item_value_name: 'Bitcoin (BTC)', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 8, item_id: 'CurrencySearchV2ID2', item_name: 'Digital currency', item_value: 'ETH', item_value_name: 'Ethereum (ETH)', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
  ]],
  [2264, [
    { item_type: 26, item_id: 'RestoreId', item_name: 'Reset clock settings', item_value: '', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 63, item_id: 'FrameDialList-,PlayTimeSec-', item_name: 'Display', item_value: '34,7', item_value_name: '10', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 34, item_id: 'FrameDialList0', item_name: 'Select clock', item_value: '2214', item_value_name: 'Minimalist Time', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 7, item_id: 'PlayTimeSec0', item_name: 'Play time', item_value: '60', item_value_name: '60s', invisible: false, selection_ids: ['30', '60', '180', '300', '600', '1800'], selection_names: ['30s', '60s', '3m', '5m', '10m', '30m'], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 34, item_id: 'FrameDialList1', item_name: 'Select clock', item_value: '4102', item_value_name: 'Neon Cat', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 7, item_id: 'PlayTimeSec1', item_name: 'Play time', item_value: '180', item_value_name: '3m', invisible: false, selection_ids: ['30', '60', '180', '300', '600', '1800'], selection_names: ['30s', '60s', '3m', '5m', '10m', '30m'], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 62, item_id: 'FrameDialList,PlayTimeSec', item_name: 'Select clock,Play time', item_value: '34,7', item_value_name: '10', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
  ]],
  [196, [
    { item_type: 6, item_id: 'text', item_name: 'Display options', item_value: '', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 2, item_id: 'SelectSwitchID1', item_name: 'ROW #1', item_value: '1', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 8, item_id: 'IEXStockSearchID1', item_name: 'Stock name', item_value: 'AAPL', item_value_name: 'Apple Inc', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: 'SelectSwitchID1', show_by_other_item_value: '1' },
    { item_type: 2, item_id: 'SelectSwitchID2', item_name: 'ROW #2', item_value: '0', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 8, item_id: 'IEXStockSearchID2', item_name: 'Stock name', item_value: 'NVDA', item_value_name: 'NVIDIA', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: 'SelectSwitchID2', show_by_other_item_value: '1' },
  ]],
  [104, [
    { item_type: 6, item_id: 'hklyb_text_shuruwenben', item_name: 'Text input', item_value: '', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 23, item_id: 'UserMessage', item_name: 'Type your text', item_value: 'Hello PixelHub!', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
  ]],
  [252, [
    { item_type: 104, item_id: 'text', item_name: 'Login', item_value: '1', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 8, item_id: 'TwitchActicveSearchV2', item_name: 'Select channel', item_value: 'shroud', item_value_name: 'shroud', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
  ]],
  [201, [
    { item_type: 26, item_id: 'RestoreId', item_name: 'Reset clock settings', item_value: '', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 2, item_id: 'DivoomSwitch0', item_name: 'ROW1', item_value: '1', item_value_name: '', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: '', show_by_other_item_value: '' },
    { item_type: 34, item_id: 'Pixoo64DialList0', item_name: 'Select clock', item_value: '108', item_value_name: 'Mondrian Pixel Art', invisible: false, selection_ids: [], selection_names: [], show_by_other_item_id: 'DivoomSwitch0', show_by_other_item_value: '1' },
    { item_type: 7, item_id: 'PlayTimeSec0', item_name: 'Play time', item_value: '60', item_value_name: '60s', invisible: false, selection_ids: ['30', '60', '180', '300'], selection_names: ['30s', '60s', '3m', '5m'], show_by_other_item_id: 'DivoomSwitch0', show_by_other_item_value: '1' },
  ]],
]);

const lcdClocks = [625, 137, 12, 0, 1061];
const dialNames: Record<number, string> = { 12: 'Neon Clock', 137: 'Neon Time', 1061: 'DOTA 2' };
// Whole-device dial: `__mockWholeDial()` picks it (as in the Divoom app),
// `__mockPerScreenDials()` goes back to per-screen dials (a new set).
let wholePickedAt = 0;
let lcdIndependence = 1;
Object.assign(window as unknown as Record<string, unknown>, {
  __mockWholeDial: () => { wholePickedAt = Date.now(); },
  __mockPerScreenDials: () => { lcdIndependence += 1; },
});
let closeToTray = true;
let autostart = false;
const mockLocalApi = {
  enabled: false,
  port: 47635,
  allow_lan: false,
  token: 'mock0123456789abcdef0123456789ab',
  default_device_ip: null as string | null,
};

const mockMcpServer = {
  enabled: false,
  port: 47636,
  token: 'mcp0123456789abcdef0123456789abc',
};

function mockMcpServerStatus() {
  return {
    enabled: mockMcpServer.enabled,
    running: mockMcpServer.enabled,
    port: mockMcpServer.port,
    token: mockMcpServer.token,
    endpoint_url: `http://127.0.0.1:${mockMcpServer.port}/mcp`,
    error: null as string | null,
  };
}

function mockLocalApiStatus() {
  const bindHost = mockLocalApi.allow_lan ? '0.0.0.0' : '127.0.0.1';
  return {
    enabled: mockLocalApi.enabled,
    running: mockLocalApi.enabled,
    port: mockLocalApi.port,
    allow_lan: mockLocalApi.allow_lan,
    token: mockLocalApi.token,
    default_device_ip: mockLocalApi.default_device_ip,
    bind_address: `${bindHost}:${mockLocalApi.port}`,
    local_url: `http://127.0.0.1:${mockLocalApi.port}`,
    lan_url: mockLocalApi.allow_lan ? `http://192.168.1.10:${mockLocalApi.port}` : null,
    error: null as string | null,
  };
}

const jitter = (base: number, spread: number) =>
  Math.max(0, Math.min(100, base + (Math.random() - 0.5) * spread));

/** Like jitter, without the 0–100 clamp: watts, MHz, RPM, bytes per second. */
const around = (base: number, spread: number) => Math.max(0, base + (Math.random() - 0.5) * spread);

function systemMetrics() {
  const gb = 1024 ** 3;
  return {
    cpu_usage: jitter(34, 20),
    cpu_temperature: jitter(56, 6),
    gpu_usage: jitter(18, 14),
    gpu_temperature: jitter(47, 4),
    memory_total: 32 * gb,
    memory_used: 13.4 * gb + Math.random() * 0.5 * gb,
    disks: [
      { name: 'System', mount_point: 'C:\\', total_space: 1000 * gb, available_space: 380 * gb, used_space: 620 * gb, usage_percent: 62 },
      { name: 'Data', mount_point: 'D:\\', total_space: 2000 * gb, available_space: 1500 * gb, used_space: 500 * gb, usage_percent: 25 },
    ],
    cpu_temperature_issue: null,
    cpu_power: around(65, 20),
    cpu_clock: around(4500, 300),
    gpu_power: around(120, 60),
    gpu_clock: around(2300, 300),
    vram_used: around(5200, 400),
    vram_total: 12227,
    fan_cpu: around(1180, 80),
    fan_gpu: around(1150, 60),
    fan_case: around(840, 40),
    fan_pump: around(2100, 60),
    net_down: around(600_000, 500_000),
    net_up: around(60_000, 50_000),
  };
}

// Games: `__mockDota2(true)` / `__mockCs2(true)` start matches;
// `__mockCs2Bomb('planted' | 'defusing' | 'defused' | 'exploded' | null)` sets the CS2 bomb state.
// Media: `__mockMedia('playing' | 'paused' | null | { title, artist, album, app_name, status })`.
let dotaConfigInstalled = false;
let dotaMatchStart: number | null = null;
let cs2ConfigInstalled = false;
let cs2MatchStart: number | null = null;
let cs2BombState: string | null = null;

interface MockMediaTrack {
  status: 'playing' | 'paused' | 'stopped';
  title: string;
  artist: string;
  album: string;
  app_name: string;
  cover_hash: string;
  thumbnail: string | null;
}

function mockCoverDataUrl(seedText: string): string {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 128;
  const ctx = canvas.getContext('2d')!;
  const hue = [...seedText].reduce((acc, ch) => (acc * 31 + ch.charCodeAt(0)) % 360, 210);
  const g = ctx.createLinearGradient(0, 0, 128, 128);
  g.addColorStop(0, `hsl(${hue} 72% 38%)`);
  g.addColorStop(1, `hsl(${(hue + 60) % 360} 68% 18%)`);
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, 128, 128);
  ctx.fillStyle = 'rgba(255, 255, 255, 0.22)';
  ctx.beginPath();
  ctx.arc(64, 48, 26, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = 'rgba(15, 23, 42, 0.65)';
  ctx.beginPath();
  ctx.arc(64, 48, 8, 0, Math.PI * 2);
  ctx.fill();
  return canvas.toDataURL('image/jpeg', 0.9);
}

let mockMediaTrack: MockMediaTrack | null = null;

function setMockMedia(input: unknown) {
  if (!input) {
    mockMediaTrack = null;
    return;
  }
  if (input === 'playing' || input === 'paused' || input === 'stopped') {
    const base = mockMediaTrack ?? {
      status: input,
      title: 'Get Lucky',
      artist: 'Daft Punk',
      album: 'Random Access Memories',
      app_name: 'Spotify',
      cover_hash: 'mock-get-lucky',
      thumbnail: mockCoverDataUrl('Get Lucky'),
    };
    mockMediaTrack = { ...base, status: input };
    return;
  }
  if (typeof input === 'object') {
    const partial = input as Partial<MockMediaTrack>;
    const title = partial.title ?? 'Get Lucky';
    mockMediaTrack = {
      status: partial.status ?? 'playing',
      title,
      artist: partial.artist ?? 'Daft Punk',
      album: partial.album ?? '',
      app_name: partial.app_name ?? 'Spotify',
      cover_hash: partial.cover_hash ?? `mock-${title}`,
      thumbnail: partial.thumbnail ?? mockCoverDataUrl(title),
    };
  }
}

function mediaStatusPayload(knownCoverHash?: string | null) {
  if (!mockMediaTrack) {
    return {
      supported: true,
      active: false,
      status: 'none',
      title: '',
      artist: '',
      album: '',
      app_name: '',
      app_id: '',
      cover_hash: null,
      thumbnail: null,
      thumbnail_unchanged: false,
    };
  }
  const unchanged = Boolean(knownCoverHash && knownCoverHash === mockMediaTrack.cover_hash);
  return {
    supported: true,
    active: true,
    status: mockMediaTrack.status,
    title: mockMediaTrack.title,
    artist: mockMediaTrack.artist,
    album: mockMediaTrack.album,
    app_name: mockMediaTrack.app_name,
    app_id: `${mockMediaTrack.app_name}.exe`,
    cover_hash: mockMediaTrack.cover_hash,
    thumbnail: unchanged ? null : mockMediaTrack.thumbnail,
    thumbnail_unchanged: unchanged,
  };
}

Object.assign(window as unknown as Record<string, unknown>, {
  __mockDota2: (on: boolean) => { dotaMatchStart = on ? Date.now() : null; },
  __mockCs2: (on: boolean) => { cs2MatchStart = on ? Date.now() : null; },
  __mockCs2Bomb: (state: string | null) => { cs2BombState = state; },
  __mockMedia: setMockMedia,
});

function cs2Status() {
  const t = cs2MatchStart === null ? 0 : Math.floor((Date.now() - cs2MatchStart) / 1000);
  const active = cs2MatchStart !== null;
  const timerSecs = cs2BombState === 'planted' || cs2BombState === 'defusing'
    ? Math.max(0, 40 - (t % 40))
    : Math.max(0, 115 - (t % 115));
  const timer = cs2BombState === 'defused'
    ? 'DEFUSED'
    : cs2BombState === 'exploded'
      ? 'BOOM'
      : `${Math.floor(timerSecs / 60)}:${String(timerSecs % 60).padStart(2, '0')}`;
  const game = {
    active,
    map_name: active ? 'de_mirage' : '',
    map_phase: active ? 'live' : null,
    round: 11,
    round_phase: active ? 'live' : null,
    round_win_team: null,
    ct_score: 7,
    t_score: 4,
    team: 'CT',
    health: Math.max(15, 92 - (t % 30)),
    armor: 95,
    helmet: true,
    defusekit: true,
    flashed: 0,
    money: 4350 + (t % 5) * 150,
    equip_value: 5100,
    round_kills: 2,
    round_killhs: 1,
    kills: 14 + Math.floor(t / 15),
    deaths: 8,
    assists: 3,
    mvps: 2,
    score: 31,
    weapon: active ? 'weapon_m4a1_silencer' : '',
    weapon_type: 'Rifle',
    ammo_clip: Math.max(0, 20 - (t % 12)),
    ammo_clip_max: 20,
    ammo_reserve: 60,
    bomb_state: cs2BombState,
    timer_phase: cs2BombState === 'planted' ? 'bomb' : cs2BombState === 'defusing' ? 'defuse' : 'live',
    timer_seconds: cs2BombState === 'defused' || cs2BombState === 'exploded' ? null : timerSecs,
  };
  const phase = cs2BombState === 'planted'
    ? 'BOMB!'
    : cs2BombState === 'defusing'
      ? 'DEFUSING'
      : cs2BombState === 'defused'
        ? 'DEFUSED'
        : cs2BombState === 'exploded'
          ? 'BOOM'
          : 'LIVE';
  const values: Record<string, string> = active
    ? {
      cs2_hp: String(game.health),
      cs2_hp_bar: '|'.repeat(Math.round((game.health / 100) * 57)),
      cs2_armor: String(game.armor),
      cs2_armor_bar: '|'.repeat(Math.round((game.armor / 100) * 57)),
      cs2_armor_type: 'KEVLAR + HELM',
      cs2_money: String(game.money),
      cs2_equip: String(game.equip_value),
      cs2_weapon: 'M4A1-S',
      cs2_ammo: `${game.ammo_clip}/${game.ammo_reserve}`,
      cs2_ammo_clip: String(game.ammo_clip),
      cs2_ammo_reserve: String(game.ammo_reserve),
      cs2_kills: String(game.kills),
      cs2_deaths: String(game.deaths),
      cs2_assists: String(game.assists),
      cs2_mvps: String(game.mvps),
      cs2_score: String(game.score),
      cs2_round_kills: String(game.round_kills),
      cs2_ct: String(game.ct_score),
      cs2_t: String(game.t_score),
      cs2_round: String(game.round + 1),
      cs2_map: 'Mirage',
      cs2_bomb: cs2BombState ? cs2BombState.toUpperCase() : '--',
      cs2_phase: phase,
      cs2_timer: timer,
    }
    : {};
  return { listening: true, port: 47632, error: null, connected: true, game, values };
}

function dota2Status() {
  const t = dotaMatchStart === null ? 0 : Math.floor((Date.now() - dotaMatchStart) / 1000);
  const game = {
    active: dotaMatchStart !== null,
    game_state: dotaMatchStart !== null ? 'DOTA_GAMERULES_STATE_GAME_IN_PROGRESS' : null,
    hero: dotaMatchStart !== null ? 'npc_dota_hero_juggernaut' : '',
    team: 'dire',
    level: 6 + Math.floor(t / 20),
    alive: t % 60 < 50,
    respawn_seconds: t % 60 < 50 ? 0 : 60 - (t % 60),
    health: 900 - (t % 30) * 10,
    max_health: 1100,
    mana: 300,
    max_mana: 420,
    gold: 600 + t * 7,
    gpm: 480,
    xpm: 520,
    buyback_cost: 700 + t,
    kills: Math.floor(t / 15),
    deaths: Math.floor(t / 60),
    assists: Math.floor(t / 10),
    last_hits: t * 2,
    denies: Math.floor(t / 4),
    kill_streak: Math.floor(t / 15) % 4,
    radiant_score: 4 + Math.floor(t / 12),
    dire_score: 6 + Math.floor(t / 15),
    clock_time: 300 + t,
    daytime: true,
    items: ['item_phase_boots', t > 20 ? 'item_battle_fury' : null, 'item_magic_wand', null, null, null],
    backpack: [null, null, null],
    neutral: null,
  };
  const clock = `${Math.floor(game.clock_time / 60)}:${String(game.clock_time % 60).padStart(2, '0')}`;
  const values: Record<string, string> = game.active
    ? {
      dota_hero: 'Juggernaut', dota_level: String(game.level),
      dota_state: game.alive ? `Level ${game.level}` : `Dead ${game.respawn_seconds}s`,
      dota_hp: String(game.health), dota_max_hp: String(game.max_health),
      dota_mana: String(game.mana), dota_max_mana: String(game.max_mana),
      dota_gold: String(game.gold), dota_gpm: String(game.gpm), dota_xpm: String(game.xpm),
      dota_buyback: String(game.buyback_cost), dota_kills: String(game.kills),
      dota_deaths: String(game.deaths), dota_assists: String(game.assists),
      dota_lh: String(game.last_hits), dota_dn: String(game.denies), dota_streak: String(game.kill_streak),
      dota_radiant: String(game.radiant_score), dota_dire: String(game.dire_score),
      dota_clock: clock, dota_daytime: 'Day',
    }
    : {};
  return { listening: true, port: 47631, error: null, connected: true, game, values };
}

const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));

// What was last sent to each screen, like src-tauri/src/screen_state.rs.
interface MockScreen {
  kind: 'image' | 'live' | 'dial';
  version: number;
  sentAt: number;
  image: string | null;
  texts: { template: string; x: number; y: number; width: number; font: number; color: string; align: number }[];
  clock_id: number | null;
  values: string[];
}
const sentScreens = new Map<string, (MockScreen | null)[]>();
let screenVersion = 1;

function setScreen(ip: string, index: number, screen: Omit<MockScreen, 'version' | 'sentAt'>) {
  const screens = sentScreens.get(ip) ?? [null, null, null, null, null];
  screens[index] = { ...screen, version: screenVersion++, sentAt: Date.now() };
  sentScreens.set(ip, screens);
}

function mockTemplate(template: string): string {
  const m = systemMetrics();
  const values: Record<string, string> = {
    cpu: String(Math.round(m.cpu_usage)),
    cpu_temp: String(Math.round(m.cpu_temperature)),
    gpu: String(Math.round(m.gpu_usage)),
    gpu_temp: String(Math.round(m.gpu_temperature)),
    ram: String(Math.round((m.memory_used / m.memory_total) * 100)),
    cpu_power: String(Math.round(m.cpu_power)),
    cpu_clock: String(Math.round(m.cpu_clock)),
    gpu_power: String(Math.round(m.gpu_power)),
    gpu_clock: String(Math.round(m.gpu_clock)),
    vram: String(Math.round((m.vram_used / m.vram_total) * 100)),
    vram_used: (m.vram_used / 1024).toFixed(1),
    fan_cpu: String(Math.round(m.fan_cpu)),
    fan_gpu: String(Math.round(m.fan_gpu)),
    fan_case: String(Math.round(m.fan_case)),
    fan_pump: String(Math.round(m.fan_pump)),
    net_down: ((m.net_down * 8) / 1e6).toFixed(1),
    net_up: ((m.net_up * 8) / 1e6).toFixed(1),
    time: new Date().toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' }),
    date: new Date().toLocaleDateString('ru-RU', { day: '2-digit', month: '2-digit' }),
    ...dota2Status().values,
    ...cs2Status().values,
    media_title: mockMediaTrack?.title ?? '--',
    media_artist: mockMediaTrack?.artist ?? '--',
    media_album: mockMediaTrack?.album ?? '--',
    media_status: mockMediaTrack ? mockMediaTrack.status.toUpperCase() : '--',
    media_app: mockMediaTrack?.app_name ?? '--',
  };
  return template.replace(/\{([a-z0-9_]+)\}/g, (_, key: string) =>
    values[key] ?? (key.startsWith('dota_') || key.startsWith('cs2_') ? '--' : '42'));
}

function deviceScreens(ip: string) {
  return (sentScreens.get(ip) ?? [null, null, null, null, null]).map((s) =>
    s && {
      ...s,
      sent_ago_ms: Date.now() - s.sentAt,
      texts: s.texts.map(({ template, ...t }) => ({ ...t, text: mockTemplate(template) })),
    });
}

/** A stand-in for a dial preview from the Divoom cloud. */
function mockDialDataUrl(clockId: number): string {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 128;
  const ctx = canvas.getContext('2d')!;
  ctx.fillStyle = '#10121a';
  ctx.fillRect(0, 0, 128, 128);
  const colour = `hsl(${(clockId * 47) % 360} 90% 60%)`;
  ctx.strokeStyle = colour;
  ctx.fillStyle = colour;
  ctx.lineWidth = 4;
  ctx.strokeRect(10, 30, 108, 60);
  ctx.font = 'bold 28px monospace';
  ctx.textAlign = 'center';
  ctx.fillText('12:00', 64, 70);
  ctx.font = '11px monospace';
  ctx.fillText(`dial ${clockId}`, 64, 112);
  return canvas.toDataURL('image/png');
}

function mockImageDataUrl(): string {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 128;
  const ctx = canvas.getContext('2d')!;
  const gradient = ctx.createLinearGradient(0, 0, 128, 128);
  gradient.addColorStop(0, '#6d5dfc');
  gradient.addColorStop(1, '#0bb5a5');
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, 128, 128);
  return canvas.toDataURL('image/png');
}

// PC Monitor loops (pc_monitor.rs): one send at a time, the delay doubles up
// to 30 s while the device fails, and a start on a running loop sends at once.
interface MockPcLoop {
  lcdIndex: number;
  disk: string | null;
  failures: number;
  timer?: number;
}
interface MockPcStatus {
  running: boolean;
  last_ok_at: number | null;
  error: string | null;
  failures: number;
  next_send_at: number | null;
}
const pcLoops = new Map<string, MockPcLoop>();
const pcStatus: Record<string, MockPcStatus> = {};

function pcDispData(disk: string | null): string[] {
  const m = systemMetrics();
  const chosen = m.disks.find((d) => d.mount_point === disk);
  const diskPct = chosen ? chosen.usage_percent : Math.max(...m.disks.map((d) => d.usage_percent));
  const pct = (v: number) => `${Math.round(v)}%`;
  return [
    pct(m.cpu_usage), pct(m.gpu_usage), `${Math.round(m.cpu_temperature)} C`, `${Math.round(m.gpu_temperature)} C`,
    pct((m.memory_used / m.memory_total) * 100), pct(diskPct),
  ];
}

function startPcLoop(ip: string, lcdIndex: number, disk: string | null, send: (args: Record<string, unknown>) => Promise<unknown>) {
  const existing = pcLoops.get(ip);
  if (existing) window.clearTimeout(existing.timer);
  const loop: MockPcLoop = { lcdIndex, disk, failures: 0 };
  pcLoops.set(ip, loop);
  const status = (pcStatus[ip] ??= { running: true, last_ok_at: null, error: null, failures: 0, next_send_at: null });
  status.running = true;
  const tick = async () => {
    try {
      await send({ ipAddress: ip, lcdIndex: loop.lcdIndex, dispData: pcDispData(loop.disk) });
      loop.failures = 0;
      Object.assign(status, { last_ok_at: Date.now(), error: null });
    } catch (e) {
      loop.failures += 1;
      status.error = `Failed to send PC metrics: ${String(e)}`;
    }
    if (pcLoops.get(ip) !== loop) return;
    const delay = loop.failures === 0 ? 2000 : Math.min(2000 * 2 ** (loop.failures - 1), 30000);
    Object.assign(status, { failures: loop.failures, next_send_at: Date.now() + delay });
    loop.timer = window.setTimeout(tick, delay);
  };
  void tick();
}

function stopPcLoop(ip: string) {
  const loop = pcLoops.get(ip);
  if (loop) window.clearTimeout(loop.timer);
  pcLoops.delete(ip);
  if (pcStatus[ip]) Object.assign(pcStatus[ip], { running: false, next_send_at: null });
}

/** Minimal valid looping animated GIF89a (4 × 4, 2-color table per frame) for dev mock. */
function mockAnimatedGifDataUrl(frameCount: number): string {
  const bytes: number[] = [];
  const push = (...vals: number[]) => bytes.push(...vals);
  // Header + Logical Screen Descriptor (4x4, no GCT)
  push(0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 4, 0, 4, 0, 0x00, 0, 0);
  // NETSCAPE2.0 looping extension (infinite)
  push(0x21, 0xff, 11, ...Array.from('NETSCAPE2.0', (c) => c.charCodeAt(0)), 3, 1, 0, 0, 0);
  const palette: [number, number, number][] = [
    [124, 124, 240], [56, 189, 248], [52, 211, 153], [251, 191, 36], [244, 114, 182],
  ];
  for (let i = 0; i < frameCount; i++) {
    const [r, g, b] = palette[i % palette.length];
    // Graphic Control Extension: delay 20 (200 ms)
    push(0x21, 0xf9, 4, 0x04, 20, 0, 0, 0);
    // Image Descriptor (4x4, LCT of 2 colors)
    push(0x2c, 0, 0, 0, 0, 4, 0, 4, 0, 0x80);
    // Local Color Table (2 colors: dark bg, bright accent)
    push(18, 20, 34, r, g, b);
    // LZW min code size = 2, clear(4) + 16 pixels (alternating bg/accent) + eoi(5)
    // Simple 2-bit uncompressed-ish stream: 16 identical pixels of index 1 -> LZW codes: 4, 1, 6, 7, 8, 9, 1, 5
    const idx = i % 2 === 0 ? 1 : 0;
    // Actually encode 4x4 = 16 pixels all of color `1` (each frame changes the LCT color!)
    // Min code size 2 -> clear=4, eoi=5. 16 pixels of `1`:
    // bit stream (LSB first, 3-bit codes): 4 (100), 1 (001), 6 (110), 7 (111), 8 (000 + next 4-bit)...
    // Even simpler: clear(4) before every 4 pixels so code width stays 3 bits!
    // 4, 1, 1, 1, 1, 4, 1, 1, 1, 1, 4, 1, 1, 1, 1, 4, 1, 1, 1, 1, 5 (21 codes * 3 bits = 63 bits = 8 bytes)
    void idx;
    const codes = [4, 1, 1, 1, 1, 4, 1, 1, 1, 1, 4, 1, 1, 1, 1, 4, 1, 1, 1, 1, 5];
    const lzw: number[] = [];
    let acc = 0;
    let bits = 0;
    for (const code of codes) {
      acc |= code << bits;
      bits += 3;
      while (bits >= 8) {
        lzw.push(acc & 0xff);
        acc >>= 8;
        bits -= 8;
      }
    }
    if (bits > 0) lzw.push(acc & 0xff);
    push(2, lzw.length, ...lzw, 0);
  }
  push(0x3b);
  let binary = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.slice(i, i + 0x8000));
  }
  return `data:image/gif;base64,${btoa(binary)}`;
}

export function installTauriMock() {
  mockWindows('main');
  const handle = async (cmd: string, payload: unknown): Promise<unknown> => {
    const args = (payload ?? {}) as Record<string, unknown>;
    // A device that is off (`__mockDeviceOff`) fails every command sent to it.
    if (typeof args.ipAddress === 'string' && DEVICE_COMMANDS.has(cmd) && !answers(args.ipAddress)) {
      await delay(500);
      throw `Failed to send command: error sending request for url (http://${args.ipAddress}/post)`;
    }
    switch (cmd) {
      case 'scan_devices':
        await delay(600);
        return cloudDown ? [] : devices;
      case 'check_device': {
        await delay(300);
        const ip = args.ipAddress as string;
        if (!answers(ip)) return 'unreachable';
        if (args.deviceType === 'AstroToo') return 'online';
        return tokenRequiredIps.has(ip) && !localTokens.has(ip) ? 'token_required' : 'online';
      }
      case 'astrotoo_get_capabilities':
        await delay(150);
        return { supports_clock_share: true, supports_separate_clock_previews: true };
      case 'astrotoo_get_clock_info':
        await delay(150);
        return structuredClone(astrotooClockInfo);
      case 'astrotoo_get_screen_snapshot':
        await delay(150);
        return mockAstroTooSnapshot();
      case 'astrotoo_get_brightness':
        await delay(120);
        return astrotooScreenOn ? astrotooBrightness : 0;
      case 'astrotoo_set_brightness': {
        const b = Math.max(0, Math.min(100, Math.round(Number(args.brightness) || 0)));
        astrotooBrightness = b;
        astrotooScreenOn = b > 0;
        return null;
      }
      case 'astrotoo_set_switch_screen':
        astrotooScreenOn = Boolean(args.on);
        return null;
      case 'astrotoo_set_time24_flag':
        astrotooTime24 = Boolean(args.is24h);
        void astrotooTime24;
        return null;
      case 'select_clock': {
        await delay(150);
        const cid = Number(args.clockId) || 0;
        if (args.deviceType === 'AstroToo') {
          astrotooClockInfo.clock_id = cid || astrotooClockInfo.clock_id;
        } else if (args.deviceType === 'Times Gate') {
          const idx = Number(args.lcdIndex ?? 0);
          if (idx >= 0 && idx < lcdClocks.length && cid > 0) lcdClocks[idx] = cid;
        } else if (cid > 0) {
          mockPixooClockId = cid;
        }
        return null;
      }
      case 'get_active_clock_id':
        await delay(100);
        return mockPixooClockId;
      case 'decode_dial_preview':
        await delay(80);
        return mockDialDataUrl(108);
      case 'astrotoo_get_fonts':
        await delay(120);
        return [
          { id: 6, font_type: 1, name: 'OPPOSans Heavy', available_locally: true },
          { id: 8, font_type: 1, name: 'DS-Digital Bold', available_locally: true },
          { id: 12, font_type: 1, name: 'Bebas Neue', available_locally: true },
          { id: 28, font_type: 1, name: 'OPPOSans Medium', available_locally: true },
          { id: 34, font_type: 1, name: 'Digital-7', available_locally: false },
          { id: 40, font_type: 1, name: 'Tomorrow Bold', available_locally: false },
        ];
      case 'astrotoo_get_device_clocks':
        await delay(200);
        return [
          { clock_id: 60001, status: 3, name: 'Astro Neon' },
          { clock_id: 60002, status: 0, name: 'Minimal Night' },
        ];
      case 'get_store_categories':
        await delay(150);
        return args.deviceType === 'AstroToo' ? MOCK_STORE_CATEGORIES : MOCK_LCD_CATEGORIES;
      case 'get_store_clocks': {
        await delay(200);
        const isAstro = args.deviceType === 'AstroToo';
        const map = isAstro ? MOCK_STORE_CLOCKS : MOCK_LCD_CLOCKS;
        const list = map[Number(args.classifyId)] ?? map[4] ?? [];
        const start = Math.max(1, Number(args.startNum) || 1) - 1;
        const end = Number(args.endNum) || 48;
        return list.slice(start, end).map((item) => {
          const url = mockStorePreview(item.name, item.hue, item.time);
          return {
            clock_id: item.clock_id,
            name: item.name,
            preview_url: url,
            device_image_url: '',
            clock_type: 0,
          };
        });
      }
      case 'get_store_clock_detail': {
        await delay(200);
        const isAstro = args.deviceType === 'AstroToo';
        const cid = Number(args.clockId) || (isAstro ? 2214 : 108);
        const flat = Object.values(isAstro ? MOCK_STORE_CLOCKS : MOCK_LCD_CLOCKS).flat();
        const found = flat.find((c) => c.clock_id === cid) ?? flat[0];
        return {
          clock_id: cid,
          name: found.name,
          preview_url: mockStorePreview(found.name, found.hue, found.time),
          device_image_url: '',
          items: structuredClone(astrotooClockInfo.items),
        };
      }
      case 'get_clock_config': {
        await delay(150);
        const cid = Number(args.clockId) || 0;
        const items = mockClockConfigs.get(cid) ?? [];
        return { clock_id: cid, items: structuredClone(items) };
      }
      case 'get_sub_clocks': {
        await delay(150);
        return [
          { clock_id: 1737, name: 'Cyber Currency', preview_url: mockStorePreview('BTC / ETH', 45, '$98k'), device_image_url: '', clock_type: 0 },
          { clock_id: 1739, name: 'U.S. Stocks', preview_url: mockStorePreview('US Stocks', 150, 'AAPL'), device_image_url: '', clock_type: 0 },
        ];
      }
      case 'set_clock_config': {
        await delay(200);
        const cid = Number(args.clockId) || 0;
        const existing = mockClockConfigs.get(cid) ?? [];
        const updates = (args.items as { item_type: number; item_id: string; item_value: string; item_value_name: string }[]) ?? [];
        const merged = updates.map((u) => {
          const prev =
            existing.find((e) => e.item_id === u.item_id && e.item_type === u.item_type) ??
            existing.find((e) => e.item_type === u.item_type);
          return {
            ...u,
            item_name: prev?.item_name ?? u.item_id,
            invisible: prev?.invisible ?? false,
            selection_ids: prev?.selection_ids ?? [],
            selection_names: prev?.selection_names ?? [],
            show_by_other_item_id: prev?.show_by_other_item_id ?? '',
            show_by_other_item_value: prev?.show_by_other_item_value ?? '',
          };
        });
        mockClockConfigs.set(cid, merged);
        return null;
      }
      case 'astrotoo_create_watchface': {
        await delay(300);
        const createdId = astrotooNextClockId++;
        astrotooClockInfo.clock_id = createdId;
        astrotooClockInfo.clock_name = String(args.clockName || 'New Watchface');
        astrotooClockInfo.name_en = astrotooClockInfo.clock_name;
        astrotooClockInfo.name_cn = astrotooClockInfo.clock_name;
        const assets = Array.isArray(args.itemAssets)
          ? new Set((args.itemAssets as { item_index: number }[]).map((a) => a.item_index))
          : new Set<number>();
        astrotooClockInfo.items = (structuredClone(args.items) as typeof astrotooClockInfo.items).map((it, idx) => ({
          ...it,
          ...(assets.has(idx) ? { image_addr: 'UserDefine' } : {}),
        }));
        return createdId;
      }
      case 'astrotoo_patch_watchface': {
        await delay(250);
        if (args.clockName) {
          astrotooClockInfo.clock_name = String(args.clockName);
          astrotooClockInfo.name_en = astrotooClockInfo.clock_name;
          astrotooClockInfo.name_cn = astrotooClockInfo.clock_name;
        }
        const assets = Array.isArray(args.itemAssets)
          ? new Set((args.itemAssets as { item_index: number }[]).map((a) => a.item_index))
          : new Set<number>();
        astrotooClockInfo.items = (structuredClone(args.items) as typeof astrotooClockInfo.items).map((it, idx) => ({
          ...it,
          ...(assets.has(idx) ? { image_addr: 'UserDefine' } : {}),
        }));
        return null;
      }
      case 'astrotoo_share_watchface':
        await delay(300);
        return {
          shared: true,
          clock_id: Number(args.clockId),
          status: args.shareToOthers ? 2 : 0,
          classify_id: args.classifyId ?? null,
          message_info: String(args.messageInfo || ''),
          uploaded_files: 2,
          reused_files: 0,
          deleted_files: 0,
        };
      case 'get_device_info':
        await delay(300);
        if (tokenRequiredIps.has(args.ipAddress as string) && !localTokens.has(args.ipAddress as string)) {
          throw 'LOCAL_TOKEN_REQUIRED: device needs a valid LocalToken to read settings';
        }
        return { ...deviceSettings };
      case 'store_screen_image':
        // A stored copy's name (src-tauri/src/image_store.rs); read back as a gradient.
        // A path with "missing" in it acts as a deleted file.
        if (String(args.path).includes('missing')) throw `Can't read ${args.path}: file not found`;
        return `${'0'.repeat(15)}1.png`;
      case 'read_stored_image':
        return mockImageDataUrl();
      case 'prune_stored_images':
        return 0;
      case 'fetch_image_base64': {
        // A browser can't download cross-origin images for a canvas; proxy CS2
        // weapon renders through Vite in dev and fall back to a gradient elsewhere.
        const url = String(args.url ?? '');
        let proxied: string | null = null;
        if (url.startsWith('https://community.akamai.steamstatic.com/')) {
          proxied = `/__dev_steam_econ${url.slice('https://community.akamai.steamstatic.com'.length)}`;
        } else if (url.startsWith('https://raw.githubusercontent.com/ByMykel/counter-strike-image-tracker/')) {
          proxied = `/__dev_cs2_assets${url.slice('https://raw.githubusercontent.com'.length)}`;
        }
        if (proxied) {
          try {
            const res = await fetch(proxied);
            if (res.ok) {
              const bytes = new Uint8Array(await res.arrayBuffer());
              let binary = '';
              for (let i = 0; i < bytes.length; i += 0x8000) {
                binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
              }
              return `data:${res.headers.get('content-type') || 'image/png'};base64,${btoa(binary)}`;
            }
          } catch {
            // Fall through to generated gradient.
          }
        }
        await delay(200);
        if (url.toLowerCase().includes('.gif')) {
          const frames = url.toLowerCase().includes('long') ? 75 : 8;
          return mockAnimatedGifDataUrl(frames);
        }
        return mockImageDataUrl();
      }
      case 'set_local_token':
        if (args.token == null) localTokens.delete(args.ipAddress as string);
        else localTokens.set(args.ipAddress as string, args.token as number);
        return null;
      case 'set_brightness':
        deviceSettings.brightness = args.value;
        return null;
      case 'set_switch_screen':
        deviceSettings.light_switch = args.value;
        return null;
      case 'set_temperature_mode':
        deviceSettings.temperature_mode = args.value;
        return null;
      case 'set_mirror_mode':
        deviceSettings.mirror_flag = args.value;
        return null;
      case 'set_24_hours_mode':
        deviceSettings.time24_flag = args.value;
        return null;
      case 'set_ambient_light': {
        const color = (args.light as { color: string }).color;
        if (!/^#[0-9a-f]{6}$/i.test(color)) throw `Invalid color "${color}", expected #rrggbb`;
        await delay(100);
        return null;
      }
      case 'set_timer':
      case 'set_noise_status':
        await delay(100);
        return null;
      case 'set_stopwatch': {
        const status = Number(args.status);
        if (!Number.isInteger(status) || status < 0 || status > 2) {
          throw `Invalid stopwatch status ${String(args.status)}, expected 0..=2`;
        }
        await delay(100);
        return null;
      }
      case 'exit_tool_mode':
        await delay(300);
        return null;
      case 'reboot_device':
      case 'upload_image_from_url':
      case 'upload_image_from_file':
        await delay(200);
        return null;
      case 'upload_image_data':
        await delay(200);
        setScreen(args.ipAddress as string, args.screenIndex as number, {
          kind: 'image', image: args.data as string, texts: [], clock_id: null, values: [],
        });
        return null;
      case 'upload_animated_image':
        await delay(300);
        setScreen(args.ipAddress as string, args.screenIndex as number, {
          kind: 'image', image: args.data as string, texts: [], clock_id: null, values: [],
        });
        return { total_frames: 10, sent_frames: 10, truncated: false };
      case 'send_live_screen':
        await delay(200);
        setScreen(args.ipAddress as string, args.screenIndex as number, {
          kind: 'live', image: args.background as string, texts: args.texts as MockScreen['texts'], clock_id: null, values: [],
        });
        return null;
      case 'send_pc_metrics': {
        await delay(200);
        const ip = args.ipAddress as string;
        const index = args.lcdIndex as number;
        const current = sentScreens.get(ip)?.[index];
        if (!current || (current.kind === 'dial' && current.clock_id === 625)) {
          setScreen(ip, index, { kind: 'dial', image: null, texts: [], clock_id: 625, values: args.dispData as string[] });
        }
        return null;
      }
      case 'get_dial_previews':
        await delay(400);
        return {
          independence: lcdIndependence,
          screens: lcdClocks.map((id) => ({
            clock_id: id,
            select_index: 0,
            name: dialNames[id] ?? null,
            image: id && id !== 625 ? mockDialDataUrl(id) : null,
          })),
          whole: wholePickedAt
            ? {
              clock_id: 1527,
              name: 'Duck Pop-up',
              selected_at: wholePickedAt,
              screens: [3001, 3002, 3003, 3004, 3005].map(mockDialDataUrl),
            }
            : null,
        };
      case 'get_device_screens':
        return deviceScreens(args.ipAddress as string);
      case 'get_lcd_info':
        await delay(300);
        if (cloudDown) throw 'Failed to request Divoom API: dns error';
        return {
          device_id: 300012345,
          channel_type: 1,
          lcd_independence: 1,
          independence_list: [
            { lcd_independence: 1, lcd_list: lcdClocks.map((id) => ({ lcd_clock_id: id, clock_image_pixel_id: id ? `group1/mock/${id}` : '', lcd_select_index: 0 })) },
          ],
        };
      case 'activate_pc_monitor':
        lcdClocks[args.lcdIndex as number] = 625;
        setScreen(args.ipAddress as string, args.lcdIndex as number, { kind: 'dial', image: null, texts: [], clock_id: 625, values: [] });
        return null;
      case 'get_system_metrics':
        return systemMetrics();
      case 'get_games_status':
        return { dota2: dota2Status(), cs2: cs2Status() };
      case 'get_media_session':
        return mediaStatusPayload((args.knownCoverHash as string | null) ?? null);
      case 'get_game_setup':
        if (args.game === 'cs2') {
          return {
            path: 'D:\\SteamLibrary\\steamapps\\common\\Counter-Strike Global Offensive',
            config_installed: cs2ConfigInstalled,
          };
        }
        return {
          path: 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\dota 2 beta',
          config_installed: dotaConfigInstalled,
        };
      case 'install_game_gsi_config':
        await delay(300);
        if (args.game === 'cs2') {
          cs2ConfigInstalled = true;
          return `${(args.gamePath as string | null) ?? 'D:\\SteamLibrary\\steamapps\\common\\Counter-Strike Global Offensive'}\\game\\csgo\\cfg\\gamestate_integration_divoom_monitor.cfg`;
        }
        dotaConfigInstalled = true;
        return `${(args.gamePath as string | null) ?? 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\dota 2 beta'}\\game\\dota\\cfg\\gamestate_integration\\gamestate_integration_divoom_monitor.cfg`;
      case 'get_cached_hero_gif':
        return null;
      case 'fetch_dota2_hero_video':
        throw new Error('Hero video is not mocked in browser dev mode');
      case 'encode_dota2_hero_gif':
        return (Array.isArray(args.frames) && typeof args.frames[0] === 'string') ? args.frames[0] : '';
      case 'get_live_screen_idle':
        return [0, 0, null, 0, 0];
      case 'select_lcd_clock':
        lcdClocks[args.lcdIndex as number] = args.clockId as number;
        setScreen(args.ipAddress as string, args.lcdIndex as number, {
          kind: 'dial', image: null, texts: [], clock_id: args.clockId as number, values: [],
        });
        return null;
      case 'set_tray_labels':
        return null;
      case 'set_tray_profiles':
        console.log('[mock] tray profiles', args.profiles);
        return null;
      case 'clear_device_screens':
        return null;
      case 'sync_profile_hotkeys':
        console.log('[mock] profile hotkeys', args.bindings);
        return [];
      case 'plugin:event|listen':
        return 0;
      case 'plugin:event|unlisten':
        return null;
      case 'set_power_schedule':
        console.log('[mock] power schedule', args.ipAddress, args.schedule);
        return null;
      case 'get_close_to_tray':
        return closeToTray;
      case 'set_close_to_tray':
        closeToTray = Boolean(args.enabled);
        return null;
      case 'get_local_api_status':
        return mockLocalApiStatus();
      case 'update_local_api_settings': {
        const next = (args.settings ?? {}) as {
          enabled: boolean;
          port: number;
          allow_lan: boolean;
          default_device_ip: string | null;
        };
        if (next.port < 1024) throw 'Port must be between 1024 and 65535';
        mockLocalApi.enabled = Boolean(next.enabled);
        mockLocalApi.port = Number(next.port);
        mockLocalApi.allow_lan = Boolean(next.allow_lan);
        mockLocalApi.default_device_ip = next.default_device_ip || null;
        return mockLocalApiStatus();
      }
      case 'regenerate_local_api_token':
        mockLocalApi.token = Array.from({ length: 32 }, () =>
          Math.floor(Math.random() * 16).toString(16),
        ).join('');
        return mockLocalApiStatus();
      case 'sync_local_api_context':
      case 'respond_local_api_request':
        return null;
      case 'upload_pixoo_image_data':
        setScreen(args.ipAddress as string, 0, {
          kind: 'image', image: args.data as string, texts: [], clock_id: null, values: [],
        });
        return null;
      case 'upload_pixoo_animated_image':
        setScreen(args.ipAddress as string, 0, {
          kind: 'image', image: args.data as string, texts: [], clock_id: null, values: [],
        });
        return { total_frames: 1, sent_frames: 1, truncated: false };
      case 'store_screen_image_bytes':
        return '0123456789abcdef.png';
      case 'get_mcp_server_status':
        return mockMcpServerStatus();
      case 'update_mcp_server_settings': {
        const next = (args.settings ?? {}) as {
          enabled: boolean;
          port: number;
        };
        if (next.port < 1024) throw 'Port must be between 1024 and 65535';
        mockMcpServer.enabled = Boolean(next.enabled);
        mockMcpServer.port = Number(next.port);
        return mockMcpServerStatus();
      }
      case 'regenerate_mcp_server_token':
        mockMcpServer.token = Array.from({ length: 32 }, () =>
          Math.floor(Math.random() * 16).toString(16),
        ).join('');
        return mockMcpServerStatus();
      case 'get_assistant_status':
        return {
          listening: true,
          port: 47633,
          error: null,
          sessions: [...mockAssistantSessions.values()],
        };
      case 'get_assistant_integrations':
        return mockAssistantIntegrations.map((i) => ({ ...i }));
      case 'install_assistant_hooks': {
        const agent = String(args.agent ?? '');
        const item = mockAssistantIntegrations.find((i) => i.agent === agent);
        if (!item) throw `Unsupported assistant: ${agent}`;
        item.installed = true;
        if (agent === 'claude' && args.includeStatusline) item.statusline_installed = true;
        return { ...item };
      }
      case 'uninstall_assistant_hooks': {
        const agent = String(args.agent ?? '');
        const item = mockAssistantIntegrations.find((i) => i.agent === agent);
        if (!item) throw `Unsupported assistant: ${agent}`;
        item.installed = false;
        item.statusline_installed = false;
        return { ...item };
      }
      case 'sync_assistant_slots':
        return null;
      case 'simulate_assistant_event': {
        const p = (args.payload ?? {}) as Record<string, unknown>;
        upsertMockAssistant(
          String(p.agent ?? 'claude'),
          String(p.state ?? 'working'),
          p,
        );
        return null;
      }
      case 'clear_assistant_sessions':
        mockAssistantSessions.clear();
        return null;
      case 'encode_agent_gif': {
        const frames = Array.isArray(args.frames) ? (args.frames as string[]) : [];
        return frames[0] ?? '';
      }
      case 'plugin:app|version':
        return '1.2.0-dev';
      case 'plugin:autostart|is_enabled':
        return autostart;
      case 'plugin:autostart|enable':
        autostart = true;
        return null;
      case 'plugin:autostart|disable':
        autostart = false;
        return null;
      case 'plugin:updater|check':
        await delay(500);
        return null;
      case 'plugin:dialog|open': {
        const filters = (args.options as { filters?: { extensions?: string[] }[] } | undefined)?.filters;
        if (filters?.some((f) => f.extensions?.includes('zip'))) return 'mock-pixelhub-backup.zip';
        return null;
      }
      case 'plugin:dialog|save':
        return 'mock-pixelhub-backup.zip';
      case 'export_backup': {
        const images = Array.isArray(args.images) ? (args.images as string[]) : [];
        sessionStorage.setItem('__mock_backup', JSON.stringify({ settings: args.settings, images }));
        return images.length;
      }
      case 'read_backup_file': {
        const saved = sessionStorage.getItem('__mock_backup');
        if (saved) return JSON.parse(saved);
        return {
          settings: JSON.stringify({
            format: 'pixelhub-backup',
            version: 1,
            app_version: '1.0.2-dev',
            created_at: new Date().toISOString(),
            storage: {
              known_devices: JSON.stringify([devices[0]]),
              'divoom-monitor-theme': 'dark',
              'pc_monitor_192.168.1.42': JSON.stringify({ enabled: true, lcdIndex: 0 }),
            },
            close_to_tray: true,
          }),
          images: [],
        };
      }
      case 'restore_backup_images': {
        const saved = sessionStorage.getItem('__mock_backup');
        if (!saved) return 0;
        const parsed = JSON.parse(saved) as { images?: string[] };
        return parsed.images?.length ?? 0;
      }
      case 'start_pc_monitor':
        startPcLoop(args.ipAddress as string, args.lcdIndex as number, (args.disk as string | null) ?? null,
          (sendArgs) => handle('send_pc_metrics', sendArgs));
        return null;
      case 'stop_pc_monitor':
        stopPcLoop(args.ipAddress as string);
        return null;
      case 'get_pc_monitor_status':
        return structuredClone(pcStatus);
      default:
        console.warn('[tauri-mock] unhandled command', cmd, args);
        return null;
    }
  };
  mockIPC(handle);
  console.info('[tauri-mock] Tauri IPC is mocked (browser dev mode)');
}
