import type { DeviceTransport, DivoomDevice } from '../types/device';
import { stableDeviceKey } from './deviceIps';

/**
 * Devices seen in a scan or added manually (by IP or Bluetooth MAC). They are
 * shown and (for Wi-Fi devices) get their saved screens while the Divoom cloud
 * is unavailable or doesn't report them.
 */
const STORAGE_KEY = 'known_devices';

export interface KnownDevice {
  name: string;
  mac_address: string | null;
  device_type: string;
  ip_address: string | null;
  device_id: number | null;
  transport?: DeviceTransport;
  /** Added by hand (IP or Bluetooth): the cloud didn't report it. */
  manual?: boolean;
}

/** Stable key: BT devices use `bt:<MAC>`, Wi-Fi uses cloud id / MAC / IP. */
function knownKey(device: DivoomDevice | KnownDevice): string {
  if (device.transport === 'bluetooth' && device.mac_address) {
    return `bt:${device.mac_address.toUpperCase()}`;
  }
  return stableDeviceKey(device as DivoomDevice) ?? `ip:${device.ip_address}`;
}

function toKnown(device: DivoomDevice, manual = false): KnownDevice {
  const isBt = device.transport === 'bluetooth';
  return {
    name: device.name,
    mac_address: isBt && device.mac_address ? device.mac_address.toUpperCase() : device.mac_address,
    device_type: device.device_type,
    ip_address: isBt ? null : device.ip_address,
    device_id: device.device_id ?? null,
    ...(isBt ? { transport: 'bluetooth' as const } : {}),
    ...(manual ? { manual } : {}),
  };
}

export function loadKnownDevices(): KnownDevice[] {
  try {
    const parsed = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '[]');
    return Array.isArray(parsed)
      ? parsed.filter(
          (d) =>
            d &&
            ((d.transport === 'bluetooth' && typeof d.mac_address === 'string') ||
              typeof d.ip_address === 'string'),
        )
      : [];
  } catch {
    return [];
  }
}

function saveKnownDevices(devices: KnownDevice[]): void {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(devices));
}

/** True when the device (by BT MAC, cloud id, MAC or, for one added by hand, IP) is remembered. */
export function isKnownDevice(device: DivoomDevice): boolean {
  const key = knownKey(device);
  return loadKnownDevices().some((d) => knownKey(d) === key);
}

/**
 * Remembers the scanned Wi-Fi devices at their current IPs. Remembered
 * Bluetooth devices are always preserved. A remembered Wi-Fi device whose IP
 * a scanned device has now is dropped: it has moved, or it was this device
 * added by hand before the cloud reported it.
 */
export function rememberScannedDevices(scanned: DivoomDevice[]): void {
  const found = scanned.filter((d) => d.transport !== 'bluetooth' && d.ip_address).map((d) => toKnown(d));
  const keys = new Set(found.map(knownKey));
  const ips = new Set(found.map((d) => d.ip_address));
  const rest = loadKnownDevices().filter((d) => {
    if (d.transport === 'bluetooth') return true;
    return !keys.has(knownKey(d)) && !(d.ip_address && ips.has(d.ip_address));
  });
  saveKnownDevices([...found, ...rest]);
}

/** Remembers a Wi-Fi device added by IP by hand. */
export function rememberManualDevice(device: DivoomDevice): void {
  const rest = loadKnownDevices().filter(
    (d) => d.transport === 'bluetooth' || d.ip_address !== device.ip_address,
  );
  saveKnownDevices([...rest, toKnown(device, true)]);
}

/** Remembers a Bluetooth device (keyed by uppercase MAC). */
export function rememberBluetoothDevice(device: DivoomDevice): void {
  const mac = device.mac_address?.toUpperCase();
  if (!mac) return;
  const key = `bt:${mac}`;
  const rest = loadKnownDevices().filter((d) => knownKey(d) !== key);
  saveKnownDevices([...rest, toKnown({ ...device, transport: 'bluetooth', mac_address: mac, ip_address: null }, true)]);
}

export function forgetDevice(ip: string): void {
  saveKnownDevices(loadKnownDevices().filter((d) => d.transport === 'bluetooth' || d.ip_address !== ip));
}

export function forgetBluetoothDevice(mac: string): void {
  const target = `bt:${mac.toUpperCase()}`;
  saveKnownDevices(loadKnownDevices().filter((d) => knownKey(d) !== target));
}
