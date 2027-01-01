import { invoke } from '@tauri-apps/api/core';

import type { GameId, GameSetup, GamesStatus } from '../types/games';

export const getGamesStatus = (): Promise<GamesStatus> => invoke<GamesStatus>('get_games_status');

export const getGameSetup = (game: GameId): Promise<GameSetup> =>
  invoke<GameSetup>('get_game_setup', { game });

/** Writes the GSI config into `gamePath` (or the detected install); returns the file written. */
export const installGameGsiConfig = (game: GameId, gamePath?: string): Promise<string> =>
  invoke<string>('install_game_gsi_config', { game, gamePath: gamePath ?? null });

/** Per screen: seconds since the device last fetched its live screen, or null if not live. */
export const getLiveScreenIdle = (ipAddress: string): Promise<(number | null)[]> =>
  invoke<(number | null)[]>('get_live_screen_idle', { ipAddress });

export const selectLcdClock = (
  ipAddress: string,
  deviceId: number,
  lcdIndependence: number,
  lcdIndex: number,
  clockId: number,
): Promise<void> =>
  invoke('select_lcd_clock', { ipAddress, deviceId, lcdIndependence, lcdIndex, clockId });

export const getCachedHeroGif = (hero: string): Promise<string | null> =>
  invoke<string | null>('get_cached_hero_gif', { hero });

export const fetchDota2HeroVideo = (hero: string): Promise<ArrayBuffer> =>
  invoke<ArrayBuffer>('fetch_dota2_hero_video', { hero });

export const encodeDota2HeroGif = (hero: string, frames: string[], delayMs: number): Promise<string> =>
  invoke<string>('encode_dota2_hero_gif', { hero, frames, delayMs });
