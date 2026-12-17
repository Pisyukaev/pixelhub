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

// A device on the LAN that the cloud doesn't report: add it by IP (192.168.1.99 or 192.168.1.99:9000).
const lanOnlyIps = new Set(['192.168.1.99', '192.168.1.99:9000']);
// `__mockCloudDown(true)`: the cloud is unreachable (scan finds nothing, no LCD info);
// remembered devices are still shown and answer on the LAN.
let cloudDown = false;
const offlineIps = new Set<string>();
Object.assign(window as unknown as Record<string, unknown>, {
  __mockCloudDown: (on: boolean) => { cloudDown = on; },
  // `__mockDeviceOff('192.168.1.57', true)`: the device doesn't answer on the LAN.
  __mockDeviceOff: (ip: string, off: boolean) => { if (off) offlineIps.add(ip); else offlineIps.delete(ip); },
});

const answers = (ip: string) =>
  (lanOnlyIps.has(ip) || devices.some((d) => d.ip_address === ip)) && !offlineIps.has(ip);
/** Commands that go to the device itself (not to the cloud or the PC). */
const DEVICE_COMMANDS = new Set([
  'get_device_info', 'set_brightness', 'set_switch_screen', 'set_temperature_mode', 'set_mirror_mode',
  'set_24_hours_mode', 'reboot_device', 'set_ambient_light', 'upload_image_data', 'upload_animated_image', 'send_live_screen', 'send_pc_metrics',
  'activate_pc_monitor', 'select_lcd_clock',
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

// Dota 2: run `__mockDota2(true)` in the console to start a match, `(false)` to end it.
let dotaConfigInstalled = false;
let dotaMatchStart: number | null = null;
(window as unknown as { __mockDota2: (on: boolean) => void }).__mockDota2 = (on) => {
  dotaMatchStart = on ? Date.now() : null;
};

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
  };
  return template.replace(/\{([a-z_]+)\}/g, (_, key: string) => values[key] ?? (key.startsWith('dota_') ? '--' : '42'));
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
      const endpoint = args.ipAddress.endsWith(':9000') ? 'divoom_api' : 'post';
      throw `Failed to send command: error sending request for url (http://${args.ipAddress}/${endpoint})`;
    }
    switch (cmd) {
      case 'scan_devices':
        await delay(600);
        return cloudDown ? [] : devices;
      case 'check_device': {
        await delay(300);
        const ip = args.ipAddress as string;
        if (!answers(ip)) return 'unreachable';
        return tokenRequiredIps.has(ip) && !localTokens.has(ip) ? 'token_required' : 'online';
      }
      case 'probe_device': {
        await delay(300);
        const ip = args.ipAddress as string;
        if (!answers(ip)) {
          const endpoint = ip.endsWith(':9000') ? 'divoom_api' : 'post';
          return {
            status: 'unreachable',
            error: `Failed to send command: error sending request for url (http://${ip}/${endpoint})`,
          };
        }
        return {
          status: tokenRequiredIps.has(ip) && !localTokens.has(ip) ? 'token_required' : 'online',
          error: null,
        };
      }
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
      case 'fetch_image_base64':
        // A browser can't download cross-origin images for a canvas; return a
        // generated 128 × 128 gradient (or an animated GIF for `.gif` URLs).
        await delay(200);
        if (String(args.url ?? '').toLowerCase().includes('.gif')) {
          const frames = String(args.url).toLowerCase().includes('long') ? 75 : 8;
          return mockAnimatedGifDataUrl(frames);
        }
        return mockImageDataUrl();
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
      case 'get_dota2_status':
        return dota2Status();
      case 'get_dota2_setup':
        return { dota_path: 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\dota 2 beta', config_installed: dotaConfigInstalled };
      case 'install_dota2_gsi_config':
        await delay(300);
        dotaConfigInstalled = true;
        return `${(args.dotaPath as string | null) ?? 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\dota 2 beta'}\\game\\dota\\cfg\\gamestate_integration\\gamestate_integration_divoom_monitor.cfg`;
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
      case 'plugin:app|version':
        return '1.0.2-dev';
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
