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
  /** Optional locally stored/referenced image or animation bound to this element (stripped on wire/export). */
  localAsset?: ScreenImage;
}

export interface AstroTooItemAssetUpload {
  item_index: number;
  data: string;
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
