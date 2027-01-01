export type GameId = 'dota2' | 'cs2';

export interface GameSetup {
  path: string | null;
  config_installed: boolean;
}

export interface GameSettings {
  enabled: boolean;
  /** The preset the layout started from; missing in older settings = default. */
  preset?: string;
  /** Widget per screen: the preset with the user's changes; missing = the preset as is. */
  screens?: (string | null)[];
}

/** Mirrors `Dota2Game` in src-tauri/src/dota2.rs (snake_case kept). */
export interface Dota2Game {
  active: boolean;
  game_state: string | null;
  /** Internal name, e.g. `npc_dota_hero_antimage`; empty before the pick. */
  hero: string;
  team: 'radiant' | 'dire' | string | null;
  level: number;
  alive: boolean;
  respawn_seconds: number;
  health: number;
  max_health: number;
  mana: number;
  max_mana: number;
  gold: number;
  gpm: number;
  xpm: number;
  buyback_cost: number;
  kills: number;
  deaths: number;
  assists: number;
  last_hits: number;
  denies: number;
  kill_streak: number;
  radiant_score: number;
  dire_score: number;
  clock_time: number;
  daytime: boolean;
  /** Internal item names of slots 0–5 (`item_blink`), null for an empty slot. */
  items: (string | null)[];
  backpack: (string | null)[];
  neutral: string | null;
}

export interface Dota2Status {
  listening: boolean;
  port: number;
  error: string | null;
  /** Dota sent something recently. */
  connected: boolean;
  game: Dota2Game;
  /** Current text of every `{dota_*}` placeholder. */
  values: Record<string, string>;
}

/** Mirrors `Cs2Game` in src-tauri/src/cs2.rs (snake_case kept). */
export interface Cs2Game {
  active: boolean;
  map_name: string;
  map_phase: string | null;
  round: number;
  round_phase: string | null;
  round_win_team: string | null;
  ct_score: number;
  t_score: number;
  team: 'CT' | 'T' | string | null;
  health: number;
  armor: number;
  helmet: boolean;
  defusekit: boolean;
  flashed: number;
  money: number;
  equip_value: number;
  round_kills: number;
  round_killhs: number;
  kills: number;
  deaths: number;
  assists: number;
  mvps: number;
  score: number;
  weapon: string;
  weapon_type: string | null;
  ammo_clip: number | null;
  ammo_clip_max: number | null;
  ammo_reserve: number | null;
  bomb_state: string | null;
  timer_phase: string | null;
  timer_seconds: number | null;
}

export interface Cs2Status {
  listening: boolean;
  port: number;
  error: string | null;
  /** CS2 sent something recently. */
  connected: boolean;
  game: Cs2Game;
  /** Current text of every `{cs2_*}` placeholder. */
  values: Record<string, string>;
}

export interface GamesStatus {
  dota2: Dota2Status;
  cs2: Cs2Status;
}
