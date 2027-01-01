import type { AstroTooClockItem } from './astrotoo';

/** Mirrors `StoreCategory` in `src-tauri/src/clock_store.rs`. */
export interface StoreCategory {
  classify_id: number;
  name: string;
  icon_url: string;
}

/** Mirrors `StoreClock` in `src-tauri/src/clock_store.rs`. */
export interface StoreClock {
  clock_id: number;
  name: string;
  preview_url: string;
  device_image_url: string;
  clock_type: number;
}

/** Mirrors `StoreClockDetail` in `src-tauri/src/clock_store.rs`. */
export interface StoreClockDetail {
  clock_id: number;
  name: string;
  preview_url: string;
  device_image_url: string;
  items: AstroTooClockItem[];
}

/** Mirrors `ClockConfigItem` in `src-tauri/src/clock_store.rs`. */
export interface ClockConfigItem {
  item_type: number;
  item_id: string;
  item_name: string;
  item_value: string;
  item_value_name: string;
  invisible: boolean;
  selection_ids: string[];
  selection_names: string[];
  show_by_other_item_id: string;
  show_by_other_item_value: string;
}

/** Mirrors `ClockConfig` in `src-tauri/src/clock_store.rs`. */
export interface ClockConfig {
  clock_id: number;
  items: ClockConfigItem[];
}

/** Mirrors `ClockConfigUpdateItem` in `src-tauri/src/clock_store.rs`. */
export interface ClockConfigUpdateItem {
  item_type: number;
  item_id: string;
  item_value: string;
  item_value_name: string;
}
