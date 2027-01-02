export const dateFormats = [
  {
    value: 'yyyy-mm-dd',
    label: 'yyyy-mm-dd',
  },
  {
    value: 'dd-mm-yyyy',
    label: 'dd-mm-yyyy',
  },
  {
    value: 'mm-dd-yyyy',
    label: 'mm-dd-yyyy',
  },
  {
    value: 'yyyy.mm.dd',
    label: 'yyyy.mm.dd',
  },
  {
    value: 'dd.mm.yyyy',
    label: 'dd.mm.yyyy',
  },
  {
    value: 'mm.dd.yyyy',
    label: 'mm.dd.yyyy',
  },
];

/**
 * Text alignment inside its area (1 left, 2 center, 3 right). Older configs
 * also have 0 (scroll) and 4 (left); both are drawn as left.
 * `labelKey` is under `textElement`.
 */
export const TEXT_ALIGNMENT_OPTIONS: { labelKey: string; value: number }[] = [
  { labelKey: 'alignLeft', value: 1 },
  { labelKey: 'alignCenter', value: 2 },
  { labelKey: 'alignRight', value: 3 },
];

/**
 * Fonts for text drawn into the screen image (utils/screenRender.ts), so any
 * font installed on the PC works. Values 0–7 keep the ids older configs saved.
 */
export const FONT_OPTIONS: { label: string; value: number; family: string }[] = [
  { label: 'Arial', value: 0, family: 'Arial, sans-serif' },
  { label: 'Times New Roman', value: 1, family: '"Times New Roman", serif' },
  { label: 'Verdana', value: 2, family: 'Verdana, sans-serif' },
  { label: 'Courier New', value: 3, family: '"Courier New", monospace' },
  { label: 'Georgia', value: 4, family: 'Georgia, serif' },
  { label: 'Garamond', value: 5, family: 'Garamond, "Times New Roman", serif' },
  { label: 'Comic Sans MS', value: 6, family: '"Comic Sans MS", sans-serif' },
  { label: 'Impact', value: 7, family: 'Impact, sans-serif' },
  { label: 'Segoe UI', value: 8, family: '"Segoe UI", sans-serif' },
  { label: 'Tahoma', value: 9, family: 'Tahoma, sans-serif' },
  { label: 'Consolas', value: 10, family: 'Consolas, monospace' },
];

export const DEFAULT_TEXT_FONT = 0;
export const DEFAULT_TEXT_ALIGNMENT = 1;
/** Font size in device pixels (the LCD is 128 × 128). */
export const DEFAULT_TEXT_SIZE = 16;
export const MIN_TEXT_SIZE = 6;
export const MAX_TEXT_SIZE = 64;

/**
 * Placeholders for live values, typed into a screen text as `{key}`. Keys must
 * match `placeholder_value` in src-tauri/src/live_screen.rs. `sample` stands in
 * for the value in the editor preview; `group` splits the value menu.
 * Power, clocks, VRAM and fans come from the sidecar (LibreHardwareMonitor).
 */
export const LIVE_VALUES: { key: string; labelKey: string; sample: string; group: string }[] = [
  { key: 'cpu', labelKey: 'cpu', sample: '42', group: 'cpu' },
  { key: 'cpu_temp', labelKey: 'cpuTemp', sample: '55', group: 'cpu' },
  { key: 'cpu_power', labelKey: 'cpuPower', sample: '65', group: 'cpu' },
  { key: 'cpu_clock', labelKey: 'cpuClock', sample: '4520', group: 'cpu' },
  { key: 'gpu', labelKey: 'gpu', sample: '37', group: 'gpu' },
  { key: 'gpu_temp', labelKey: 'gpuTemp', sample: '61', group: 'gpu' },
  { key: 'gpu_power', labelKey: 'gpuPower', sample: '212', group: 'gpu' },
  { key: 'gpu_clock', labelKey: 'gpuClock', sample: '2610', group: 'gpu' },
  { key: 'vram', labelKey: 'vram', sample: '43', group: 'gpu' },
  { key: 'vram_used', labelKey: 'vramUsed', sample: '5.1', group: 'gpu' },
  { key: 'ram', labelKey: 'ram', sample: '48', group: 'memory' },
  { key: 'ram_used', labelKey: 'ramUsed', sample: '7.6', group: 'memory' },
  { key: 'ram_total', labelKey: 'ramTotal', sample: '15.9', group: 'memory' },
  { key: 'disk', labelKey: 'disk', sample: '63', group: 'memory' },
  { key: 'fan_cpu', labelKey: 'fanCpu', sample: '1180', group: 'fans' },
  { key: 'fan_gpu', labelKey: 'fanGpu', sample: '1150', group: 'fans' },
  { key: 'fan_case', labelKey: 'fanCase', sample: '840', group: 'fans' },
  { key: 'fan_pump', labelKey: 'fanPump', sample: '2100', group: 'fans' },
  { key: 'net_down', labelKey: 'netDown', sample: '12.4', group: 'network' },
  { key: 'net_up', labelKey: 'netUp', sample: '0.8', group: 'network' },
  { key: 'time', labelKey: 'time', sample: '21:05', group: 'clock' },
  { key: 'time_us', labelKey: 'timeUs', sample: '9:05', group: 'clock' },
  { key: 'date', labelKey: 'date', sample: '07.03', group: 'clock' },
  { key: 'date_us', labelKey: 'dateUs', sample: '03/07', group: 'clock' },
  { key: 'uptime', labelKey: 'uptime', sample: '2d 04:12', group: 'clock' },
];

/**
 * Dota 2 values for the game screens (utils/dota2Screens.ts). Keys must match
 * VALUE_KEYS in src-tauri/src/dota2.rs; `sample` is shown in previews.
 */
export const DOTA2_VALUES: { key: string; sample: string }[] = [
  { key: 'dota_hero', sample: 'Shadow Fiend' },
  { key: 'dota_level', sample: '14' },
  { key: 'dota_state', sample: 'Level 14' },
  { key: 'dota_hp', sample: '1320' },
  { key: 'dota_max_hp', sample: '1650' },
  { key: 'dota_hp_bar', sample: '|'.repeat(46) },
  { key: 'dota_mana', sample: '610' },
  { key: 'dota_max_mana', sample: '900' },
  { key: 'dota_mana_bar', sample: '|'.repeat(39) },
  { key: 'dota_gold', sample: '1820' },
  { key: 'dota_gpm', sample: '512' },
  { key: 'dota_xpm', sample: '640' },
  { key: 'dota_buyback', sample: '1105' },
  { key: 'dota_kills', sample: '7' },
  { key: 'dota_deaths', sample: '2' },
  { key: 'dota_assists', sample: '11' },
  { key: 'dota_lh', sample: '143' },
  { key: 'dota_dn', sample: '12' },
  { key: 'dota_streak', sample: '3' },
  { key: 'dota_radiant', sample: '12' },
  { key: 'dota_dire', sample: '9' },
  { key: 'dota_clock', sample: '12:34' },
  { key: 'dota_daytime', sample: 'Night' },
];

/**
 * Counter-Strike 2 values for the game screens (utils/cs2Screens.ts). Keys must
 * match VALUE_KEYS in src-tauri/src/cs2.rs; `sample` is shown in previews.
 */
export const CS2_VALUES: { key: string; sample: string }[] = [
  { key: 'cs2_hp', sample: '82' },
  { key: 'cs2_hp_bar', sample: '|'.repeat(47) },
  { key: 'cs2_armor', sample: '95' },
  { key: 'cs2_armor_bar', sample: '|'.repeat(54) },
  { key: 'cs2_armor_type', sample: 'KEVLAR + HELM' },
  { key: 'cs2_money', sample: '4350' },
  { key: 'cs2_equip', sample: '5100' },
  { key: 'cs2_weapon', sample: 'M4A1-S' },
  { key: 'cs2_ammo', sample: '16/60' },
  { key: 'cs2_ammo_clip', sample: '16' },
  { key: 'cs2_ammo_reserve', sample: '60' },
  { key: 'cs2_kills', sample: '14' },
  { key: 'cs2_deaths', sample: '8' },
  { key: 'cs2_assists', sample: '3' },
  { key: 'cs2_mvps', sample: '2' },
  { key: 'cs2_score', sample: '31' },
  { key: 'cs2_round_kills', sample: '2' },
  { key: 'cs2_ct', sample: '7' },
  { key: 'cs2_t', sample: '4' },
  { key: 'cs2_round', sample: '12' },
  { key: 'cs2_map', sample: 'Mirage' },
  { key: 'cs2_bomb', sample: '--' },
  { key: 'cs2_phase', sample: 'LIVE' },
  { key: 'cs2_timer', sample: '1:25' },
];

/**
 * Media session ("Now playing") values (src-tauri/src/media_session.rs).
 * Keys must match `MEDIA_PLACEHOLDER_KEYS`; `sample` is shown in previews.
 */
export const MEDIA_VALUES: { key: string; sample: string }[] = [
  { key: 'media_title', sample: 'Get Lucky' },
  { key: 'media_artist', sample: 'Daft Punk' },
  { key: 'media_album', sample: 'Random Access Memories' },
  { key: 'media_status', sample: 'PLAYING' },
  { key: 'media_app', sample: 'Spotify' },
];

/**
 * AI coding assistant values (src-tauri/src/assistant.rs).
 * Includes global (`agent_*`), per-slot (`agent_s0_*`..`agent_s4_*`), and
 * issue #76 compatibility aliases (`claude_*`).
 */
const ASSISTANT_SLOT_SAMPLES: [string, string][] = [
  ['status', 'WORKING'],
  ['name', 'CLAUDE'],
  ['tool', 'Edit'],
  ['project', 'pixelhub'],
  ['model', 'Opus'],
  ['ctx', '42%'],
  ['cost', '$0.45'],
  ['limit', 'L18%'],
  ['meta', '42% $0.45'],
];

export const ASSISTANT_VALUES: { key: string; sample: string }[] = [
  ...ASSISTANT_SLOT_SAMPLES.map(([field, sample]) => ({ key: `agent_${field}`, sample })),
  { key: 'agent_count', sample: '2' },
  ...[0, 1, 2, 3, 4].flatMap((slot) =>
    ASSISTANT_SLOT_SAMPLES.map(([field, sample]) => ({
      key: `agent_s${slot}_${field}`,
      sample,
    })),
  ),
  { key: 'claude_status', sample: 'WORKING' },
  { key: 'claude_ctx', sample: '42%' },
  { key: 'claude_cost', sample: '$0.45' },
  { key: 'claude_limit', sample: 'L18%' },
];

/**
 * Device fonts for live values, checked on a Times Gate. The device draws live
 * values itself, so only its own fonts can be used, and an id it lacks hangs
 * the whole screen on "loading...": don't add ids without trying them.
 * `previewSize` approximates the glyph height for the editor preview.
 * `chars`, when set, are the only characters the font draws; the preview
 * drops the rest like the device does.
 */
export const DEVICE_FONTS: { value: number; noteKey?: string; previewSize: number; chars?: string }[] = [
  { value: 4, previewSize: 10 },
  { value: 2, previewSize: 10 },
  { value: 32, previewSize: 11 },
  { value: 52, previewSize: 10 },
  // On a Times Gate "F20 42% 55C" showed as "2042%55" (the % looks like a
  // slash): letters and spaces are skipped. Other punctuation is untested.
  { value: 20, noteKey: 'deviceFontDigits', previewSize: 14, chars: '0123456789%' },
  { value: 18, noteKey: 'deviceFontTiny', previewSize: 7 },
];
export const DEFAULT_DEVICE_FONT = 4;
/** Height of a live value's line on the device, in pixels. */
export const LIVE_TEXT_HEIGHT = 16;
/** ClockId of the "PC Monitor" dial (`PC_MONITOR_CLOCK_ID` in divoom_protocol.rs). */
export const PC_MONITOR_CLOCK_ID = 625;

/**
 * Text IDs available for a screen's texts. Starts at 1: the Times Gate ignores
 * `TextId: 0` in `Draw/SendHttpItemList` (live values).
 */
export const TEXT_IDS: number[] = [
  1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
];

export const commands = [
  'scan_devices',
  'set_brightness',
  'set_switch_screen',
  'set_temperature_mode',
  'set_mirror_mode',
  'set_24_hours_mode',
  'get_device_info',
  'upload_image_from_url',
  'upload_image_from_file',
  'reboot_device',
  'get_lcd_info',
  'activate_pc_monitor',
  'send_pc_metrics',
] as const;

/** Model names, as `hardware_to_device_type` in divoom_protocol.rs gives them. For devices added by IP. */
export const DEVICE_MODELS = [
  'Times Gate',
  'AstroToo',
  'Pixoo 64',
  'Pixoo 32',
  'Pixoo 16',
  'Ditoo',
  'Ditoo Plus',
  'Ditoo Pro',
  'Pixoo Max',
  'Pixoo Mini',
] as const;

// ---------------------------------------------------------------------------
// AstroToo (Hardware 530, 480×480 square display, LAN HTTP API on port 9000)
// ---------------------------------------------------------------------------

export const ASTROTOO_CANVAS_SIZE = 480;

/** AstroToo firmware AlignType: 4 = left, 3 = center, 5 = right. */
export const ASTROTOO_ALIGN_OPTIONS: { labelKey: string; value: number }[] = [
  { labelKey: 'alignLeft', value: 4 },
  { labelKey: 'alignCenter', value: 3 },
  { labelKey: 'alignRight', value: 5 },
];

/** General-purpose image / continuous-loop animation slots on AstroToo (each maps to a distinct firmware slot offset). */
export const ASTROTOO_IMAGE_SLOTS = [13, 173, 174, 175, 125, 126, 46, 47, 48] as const;

export interface AstroTooDispPreset {
  disp: number;
  group: 'image' | 'time' | 'date' | 'weather' | 'text';
  labelKey: string;
  sample: string;
  defaultW: number;
  defaultH: number;
  defaultSize: number;
  /** Auto-pick the next unused disp from ASTROTOO_IMAGE_SLOTS when adding. */
  autoSlot?: boolean;
  /** Place full-screen (0, 0, 480, 480) behind existing elements. */
  fullScreen?: boolean;
}

/** Verified display element IDs from AstroToo's `docs/generated/disp-catalog.json`. */
export const ASTROTOO_DISP_PRESETS: AstroTooDispPreset[] = [
  // Images & animations
  { disp: 13, group: 'image', labelKey: 'imageAnim', sample: 'GIF/WebP', defaultW: 200, defaultH: 200, defaultSize: 0, autoSlot: true },
  { disp: 13, group: 'image', labelKey: 'fullScreenAnim', sample: '480×480', defaultW: 480, defaultH: 480, defaultSize: 0, autoSlot: true, fullScreen: true },
  { disp: 348, group: 'image', labelKey: 'rotatingImage', sample: '360°', defaultW: 120, defaultH: 120, defaultSize: 0 },
  { disp: 131, group: 'image', labelKey: 'hourHand', sample: '12h', defaultW: 360, defaultH: 360, defaultSize: 0 },
  { disp: 132, group: 'image', labelKey: 'minHand', sample: '60m', defaultW: 360, defaultH: 360, defaultSize: 0 },
  { disp: 233, group: 'image', labelKey: 'secHand', sample: '60s', defaultW: 360, defaultH: 360, defaultSize: 0 },
  // Time
  { disp: 4, group: 'time', labelKey: 'hourMin', sample: '12:34', defaultW: 320, defaultH: 100, defaultSize: 96 },
  { disp: 5, group: 'time', labelKey: 'hourMinSec', sample: '12:34:56', defaultW: 380, defaultH: 90, defaultSize: 72 },
  { disp: 3, group: 'time', labelKey: 'hour', sample: '12', defaultW: 160, defaultH: 110, defaultSize: 112 },
  { disp: 2, group: 'time', labelKey: 'min', sample: '34', defaultW: 160, defaultH: 110, defaultSize: 112 },
  { disp: 1, group: 'time', labelKey: 'second', sample: '56', defaultW: 120, defaultH: 70, defaultSize: 64 },
  { disp: 15, group: 'time', labelKey: 'amPm', sample: 'PM', defaultW: 90, defaultH: 50, defaultSize: 36 },
  // Date
  { disp: 153, group: 'date', labelKey: 'yearMonDay', sample: '2027-01-01', defaultW: 300, defaultH: 56, defaultSize: 40 },
  { disp: 193, group: 'date', labelKey: 'monthDayYear', sample: '01-01-2027', defaultW: 300, defaultH: 56, defaultSize: 40 },
  { disp: 39, group: 'date', labelKey: 'engMonthDotDay', sample: 'JAN.01', defaultW: 220, defaultH: 56, defaultSize: 40 },
  { disp: 259, group: 'date', labelKey: 'weekMonthDay', sample: 'FRI 01/01', defaultW: 280, defaultH: 56, defaultSize: 38 },
  { disp: 6, group: 'date', labelKey: 'engWeek', sample: 'FRI', defaultW: 140, defaultH: 56, defaultSize: 40 },
  { disp: 31, group: 'date', labelKey: 'engWeekAll', sample: 'FRIDAY', defaultW: 240, defaultH: 56, defaultSize: 38 },
  { disp: 7, group: 'date', labelKey: 'year', sample: '2027', defaultW: 160, defaultH: 56, defaultSize: 44 },
  { disp: 27, group: 'date', labelKey: 'engMon', sample: 'JAN', defaultW: 140, defaultH: 56, defaultSize: 40 },
  { disp: 8, group: 'date', labelKey: 'day', sample: '01', defaultW: 100, defaultH: 56, defaultSize: 44 },
  // Weather & sensors
  { disp: 32, group: 'weather', labelKey: 'tempDigit', sample: '23', defaultW: 120, defaultH: 70, defaultSize: 56 },
  { disp: 54, group: 'weather', labelKey: 'weatherWord', sample: 'SUNNY', defaultW: 220, defaultH: 56, defaultSize: 36 },
  { disp: 19, group: 'weather', labelKey: 'noise', sample: '42 dB', defaultW: 180, defaultH: 56, defaultSize: 36 },
  // Custom text
  { disp: 49, group: 'text', labelKey: 'textMessage', sample: 'Hello', defaultW: 320, defaultH: 60, defaultSize: 40 },
];

export const ASTROTOO_FALLBACK_FONTS: { id: number; name: string }[] = [
  { id: 6, name: 'OPPOSans Heavy' },
  { id: 8, name: 'DS-Digital Bold' },
  { id: 12, name: 'Bebas Neue' },
  { id: 28, name: 'OPPOSans Medium' },
  { id: 34, name: 'Digital-7' },
  { id: 40, name: 'Tomorrow Bold' },
];
