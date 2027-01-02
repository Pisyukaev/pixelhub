import type { AstroTooClockItem } from './astrotoo';
import type { TextElement } from './screen';

export interface McpServerStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  token: string;
  endpoint_url: string;
  error: string | null;
}

export interface McpServerSettingsUpdate {
  enabled: boolean;
  port: number;
}

export interface McpStaticTextItem {
  text: string;
  color?: string;
  x?: number | null;
  y?: number | null;
  font?: number | string | null;
  font_size?: number | null;
  align?: 'left' | 'center' | 'right' | null;
  valign?: 'top' | 'middle' | 'bottom' | null;
  bold?: boolean | null;
}

export interface McpLiveTextItem {
  id: number;
  template: string;
  x: number;
  y: number;
  width: number;
  font: number;
  color: string;
  align: number;
}

export type McpShape =
  | {
      type: 'rect';
      x: number;
      y: number;
      width: number;
      height: number;
      fill?: string;
      stroke?: string;
      stroke_width?: number;
      radius?: number;
      opacity?: number;
    }
  | {
      type: 'line';
      x1: number;
      y1: number;
      x2: number;
      y2: number;
      color: string;
      width?: number;
      opacity?: number;
    }
  | {
      type: 'circle';
      cx: number;
      cy: number;
      radius: number;
      fill?: string;
      stroke?: string;
      stroke_width?: number;
      opacity?: number;
    }
  | {
      type: 'progress_bar';
      x: number;
      y: number;
      width: number;
      height: number;
      value: number;
      max?: number;
      fill: string;
      track?: string;
      radius?: number;
      opacity?: number;
    }
  | {
      type: 'gradient';
      x?: number;
      y?: number;
      width?: number;
      height?: number;
      from: string;
      to: string;
      direction?: 'vertical' | 'horizontal' | 'diagonal';
      radius?: number;
      opacity?: number;
    };

export interface McpRenderScreenPayload {
  device_ip: string;
  screen_index: number;
  canvas_size: number;
  background?: string;
  scrim?: boolean | number;
  shapes: McpShape[];
  static_texts: McpStaticTextItem[];
  live_texts: McpLiveTextItem[];
  live_rendered_values?: Record<string, string>;
  astrotoo_items?: AstroTooClockItem[];
  include_preview?: boolean;
}

export interface McpRenderScreenResult {
  png_data_url?: string | null;
  preview_png_data_url?: string | null;
  animated_gif_data_url?: string | null;
  overlay_png_data_url?: string | null;
}

export interface McpSaveScreenPayload {
  device_ip: string;
  screen_index: number;
  image_stored?: string | null;
  image_data?: string | null;
  texts: TextElement[];
}

export interface McpSaveAstroTooPayload {
  device_ip: string;
  clock_id?: number;
  name?: string;
  background_color?: string;
  background_stored?: string | null;
  background_data?: string | null;
  items: AstroTooClockItem[];
}

export interface McpPcMonitorPayload {
  device_ip: string;
  enabled: boolean;
  screen_index?: number | null;
  disk?: string | null;
}

export interface McpAmbientLightEvent {
  ip_address: string;
  light: {
    on: boolean;
    brightness: number;
    effect: number;
    color: string;
  };
}
