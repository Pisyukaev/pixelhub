export interface ApiDeviceInfo {
  ip_address: string;
  name: string;
  device_type: string;
  device_id: number | null;
}

export interface ApiProfileInfo {
  device_ip: string;
  profile_id: string;
  profile_name: string;
  active: boolean;
}

export interface LocalApiStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  allow_lan: boolean;
  token: string;
  default_device_ip: string | null;
  bind_address: string;
  local_url: string;
  lan_url: string | null;
  error: string | null;
}

export interface LocalApiSettingsUpdate {
  enabled: boolean;
  port: number;
  allow_lan: boolean;
  default_device_ip: string | null;
}

export interface LocalApiScreenTextPayload {
  device_ip: string;
  screen_index: number;
  text: string;
  color?: string;
  background?: string;
  background_color?: string;
  font_size?: number;
  font?: number | string;
  align?: 'left' | 'center' | 'right';
  valign?: 'top' | 'middle' | 'bottom';
  x?: number;
  y?: number;
  bold?: boolean;
  scrim?: boolean | number;
}

export interface LocalApiApplyProfilePayload {
  device_ip: string;
  profile_id: string;
}

export interface LocalApiRequestEvent {
  request_id: number;
  action: 'screen_text' | 'apply_profile' | string;
  payload: unknown;
}
