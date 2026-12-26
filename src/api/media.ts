import { invoke } from '@tauri-apps/api/core';

import type { MediaSessionInfo } from '../types/media';

export function getMediaSession(knownCoverHash?: string | null): Promise<MediaSessionInfo> {
  return invoke<MediaSessionInfo>('get_media_session', {
    knownCoverHash: knownCoverHash ?? null,
  });
}
