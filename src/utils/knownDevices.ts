import type { DivoomDevice } from '../types/device';
import { formatDeviceAddress, splitDeviceAddress } from './device';
import { stableDeviceKey } from './deviceIps';

/**
 * Devices seen in a scan or added by IP by hand, with their last IP. They are
 * shown and get their saved screens while the Divoom cloud is unavailable or
 * doesn't report them (discovery is cloud-based, see `scan_devices`).
 */
const STORAGE_KEY = 'known_devices';

export interface KnownDevice {
  name: string;
  mac_address: string | null;
  device_type: string;
  ip_address: string;
  device_id: number | null;
  /** Added by IP by hand: the cloud didn't report it. */
  manual?: boolean;
}

/** Devices added by hand have no cloud id or MAC: their IP is their key. */
function knownKey(device: DivoomDevice | KnownDevice): string {
  return stableDeviceKey(device as DivoomDevice) ?? `ip:${device.ip_address}`;
}

function toKnown(device: DivoomDevice, manual = false): KnownDevice {
  return {
    name: device.name,
    mac_address: device.mac_address,
    device_type: device.device_type,
    ip_address: device.ip_address!,
    device_id: device.device_id ?? null,
    ...(manual ? { manual } : {}),
  };
}

export function loadKnownDevices(): KnownDevice[] {
  try {
    const parsed = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '[]');
    return Array.isArray(parsed) ? parsed.filter((d) => d && typeof d.ip_address === 'string') : [];
  } catch {
    return [];
  }
}

function saveKnownDevices(devices: KnownDevice[]): void {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(devices));
}

/** True when the device (by cloud id, MAC or, for one added by hand, IP) is remembered. */
export function isKnownDevice(device: DivoomDevice): boolean {
  const key = knownKey(device);
  return loadKnownDevices().some((d) => knownKey(d) === key);
}

/**
 * Remembers the scanned devices at their current IPs. A remembered device whose
 * IP a scanned device has now is dropped: it has moved (and will be found at its
 * new IP), or it was this device, added by hand before the cloud reported it.
 */
export function rememberScannedDevices(scanned: DivoomDevice[]): void {
  const found = scanned.filter((d) => d.ip_address).map((d) => toKnown(d));
  const keys = new Set(found.map(knownKey));
  const ips = new Set(found.map((d) => d.ip_address));
  const rest = loadKnownDevices().filter((d) => !keys.has(knownKey(d)) && !ips.has(d.ip_address));
  saveKnownDevices([...found, ...rest]);
}

/** Remembers a device added by IP by hand. */
export function rememberManualDevice(device: DivoomDevice): void {
  const rest = loadKnownDevices().filter((d) => d.ip_address !== device.ip_address);
  saveKnownDevices([...rest, toKnown(device, true)]);
}

export function forgetDevice(ip: string): void {
  saveKnownDevices(loadKnownDevices().filter((d) => d.ip_address !== ip));
}

/**
 * Applies remembered custom ports (or explicit `preferredPorts` keyed by host IP)
 * to addresses returned by the Divoom cloud scan, and preserves known models
 * when the cloud reports `"Unknown Divoom Device"`.
 */
export function applyKnownPorts(
  scanned: DivoomDevice[],
  preferredPorts?: Record<string, number | null>,
): DivoomDevice[] {
  const known = loadKnownDevices();
  const portByKey = new Map<string, number>();
  const portsByHost = new Map<string, Set<number>>();
  const typeByKey = new Map<string, string>();
  const typesByHost = new Map<string, Set<string>>();

  for (const d of known) {
    const { host, port } = splitDeviceAddress(d.ip_address);
    const key = stableDeviceKey(d as DivoomDevice);
    if (port !== null) {
      if (key) portByKey.set(key, port);
      let set = portsByHost.get(host);
      if (!set) {
        set = new Set();
        portsByHost.set(host, set);
      }
      set.add(port);
    }
    if (d.device_type && d.device_type !== 'Unknown Divoom Device') {
      if (key) typeByKey.set(key, d.device_type);
      let set = typesByHost.get(host);
      if (!set) {
        set = new Set();
        typesByHost.set(host, set);
      }
      set.add(d.device_type);
    }
  }

  return scanned.map((device) => {
    if (!device.ip_address) return device;
    const { host, port } = splitDeviceAddress(device.ip_address);
    const key = stableDeviceKey(device);

    let resolvedPort: number | null | undefined;
    if (preferredPorts && Object.prototype.hasOwnProperty.call(preferredPorts, host)) {
      resolvedPort = preferredPorts[host];
    } else if (port !== null) {
      resolvedPort = port;
    } else if (key && portByKey.has(key)) {
      resolvedPort = portByKey.get(key);
    } else {
      const hostPorts = portsByHost.get(host);
      if (hostPorts && hostPorts.size === 1) {
        resolvedPort = hostPorts.values().next().value;
      }
    }

    let resolvedType = device.device_type;
    if (resolvedType === 'Unknown Divoom Device') {
      if (key && typeByKey.has(key)) {
        resolvedType = typeByKey.get(key)!;
      } else {
        const hostTypes = typesByHost.get(host);
        if (hostTypes && hostTypes.size === 1) {
          resolvedType = hostTypes.values().next().value!;
        }
      }
    }

    const formatted = formatDeviceAddress(host, resolvedPort);
    return formatted === device.ip_address && resolvedType === device.device_type
      ? device
      : { ...device, ip_address: formatted, device_type: resolvedType };
  });
}
