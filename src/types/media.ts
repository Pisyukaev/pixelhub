export type MediaPlaybackStatus = 'playing' | 'paused' | 'stopped' | 'changing' | 'none';

export interface MediaSessionInfo {
  supported: boolean;
  active: boolean;
  status: MediaPlaybackStatus;
  title: string;
  artist: string;
  album: string;
  app_name: string;
  app_id: string;
  cover_hash: string | null;
  thumbnail: string | null;
  thumbnail_unchanged: boolean;
}

export interface MediaSettings {
  enabled: boolean;
  /** Screen index on Times Gate (0–4). */
  screenIndex: number;
  /** Show only while music/video is actively playing (with a short pause grace period). */
  onlyWhilePlaying: boolean;
  /** Draw title and artist over the bottom of the cover art. */
  showText: boolean;
}
