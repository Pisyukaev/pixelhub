import type { ScreenImage } from './screen';

/** Mirrors `AstroTooCapabilities` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooCapabilities {
  supports_clock_share: boolean;
  supports_separate_clock_previews: boolean;
}

/** Mirrors `AstroTooClockItem` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooClockItem {
  item_id: string;
  disp: number;
  font: number;
  size: number;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Alignment: `4` = left, `3` = center, `5` = right. */
  alig: number;
  sep: number;
  angle: number;
  hier: number;
  transp: number;
  animation: number;
  image_id: number;
  image_addr: string;
  color_1: string;
  color_2: string;
  info: string;
}

/** Mirrors `AstroTooClockInfo` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooClockInfo {
  clock_id: number;
  clock_name: string;
  name_cn: string;
  name_en: string;
  items: AstroTooClockItem[];
}

/** Mirrors `AstroTooFont` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooFont {
  id: number;
  font_type: number;
  name: string;
  available_locally: boolean;
}

/** Mirrors `AstroTooDeviceClock` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooDeviceClock {
  clock_id: number;
  status: number | null;
  name: string;
}

/** Mirrors `AstroTooShareResult` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooShareResult {
  shared: boolean;
  clock_id: number;
  status: number | null;
  classify_id: number | null;
  message_info: string;
  uploaded_files: number;
  reused_files: number;
  deleted_files: number;
}

/** Mirrors `AstroTooStoreCategory` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooStoreCategory {
  classify_id: number;
  name: string;
  icon_url: string;
}

/** Mirrors `AstroTooStoreClock` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooStoreClock {
  clock_id: number;
  name: string;
  preview_url: string;
  device_image_url: string;
  clock_type: number;
}

/** Mirrors `AstroTooStoreClockDetail` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooStoreClockDetail {
  clock_id: number;
  name: string;
  preview_url: string;
  device_image_url: string;
  items: AstroTooClockItem[];
}

/** Mirrors `AstroTooClockConfigItem` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooClockConfigItem {
  item_type: number;
  item_id: string;
  item_name: string;
  item_value: string;
  item_value_name: string;
  invisible: boolean;
  selection_ids: string[];
  selection_names: string[];
}

/** Mirrors `AstroTooClockConfig` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooClockConfig {
  clock_id: number;
  items: AstroTooClockConfigItem[];
}

/** Mirrors `AstroTooClockConfigUpdateItem` in `src-tauri/src/astrotoo_protocol.rs`. */
export interface AstroTooClockConfigUpdateItem {
  item_type: number;
  item_id: string;
  item_value: string;
  item_value_name: string;
}

/** Locally persisted AstroToo watchface design (`astrotoo_watchfaces_<ip>`). */
export interface SavedAstroTooWatchface {
  id: string;
  name: string;
  clockId: number;
  backgroundColor: string;
  backgroundImage?: ScreenImage;
  items: AstroTooClockItem[];
  updatedAt: number;
}
