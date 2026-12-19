import { ref } from 'vue';

import { btDisconnect, btIsSupported, btListPairedDevices } from '../api/bluetooth';
import { checkDevice } from '../api/common';
import type { DivoomDevice } from '../types/device';
import { bluetoothRouteId, isBluetoothDevice } from '../utils/device';
import {
  forgetBluetoothDevice,
  forgetDevice,
  loadKnownDevices,
  rememberBluetoothDevice,
  rememberManualDevice,
} from '../utils/knownDevices';
import { scanDevicesFollowingIps, sendSavedScreens } from './useDeviceMoves';

const MAX_AUTO_RETRIES = 3;
const RETRY_DELAY_MS = 3000;

/** Remembered devices missing from the scan (Wi-Fi by IP, Bluetooth by MAC). */
function rememberedDevices(scanned: DivoomDevice[]): DivoomDevice[] {
  const ips = new Set(scanned.filter((d) => !isBluetoothDevice(d) && d.ip_address).map((d) => d.ip_address));
  const macs = new Set(
    scanned
      .filter((d) => isBluetoothDevice(d) && d.mac_address)
      .map((d) => d.mac_address!.toUpperCase()),
  );
  return loadKnownDevices()
    .filter((d) => {
      if (d.transport === 'bluetooth') {
        return !d.mac_address || !macs.has(d.mac_address.toUpperCase());
      }
      return Boolean(d.ip_address) && !ips.has(d.ip_address);
    })
    .map((d) => ({ ...d, signal_strength: null, is_connected: false, remembered: true }));
}

// Module-level state: the device list is shared by the sidebar, the home page and device pages.
// Remembered devices are there from the start, so device pages and startup tasks don't wait for the cloud.
const devices = ref<DivoomDevice[]>(rememberedDevices([]));
const isScanning = ref(false);
const hasScanned = ref(false);
let initialScan: Promise<void> | null = null;

function safeDecode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

export function getDeviceRouteId(device: DivoomDevice): string {
  if (isBluetoothDevice(device) && device.mac_address) {
    return bluetoothRouteId(device.mac_address);
  }
  return encodeURIComponent(device.ip_address || device.mac_address || device.name);
}

/** Scans the cloud (and paired Classic Bluetooth Divoom devices when supported). */
async function scan(): Promise<number> {
  isScanning.value = true;
  try {
    const wifiScanned = await scanDevicesFollowingIps({ resendScreens: true });
    let btScanned: DivoomDevice[] = [];
    try {
      if (await btIsSupported()) {
        const paired = await btListPairedDevices();
        const knownByMac = new Map(
          loadKnownDevices()
            .filter((d) => d.transport === 'bluetooth' && d.mac_address)
            .map((d) => [d.mac_address!.toUpperCase(), d]),
        );
        btScanned = paired
          .filter((d) => d.is_divoom)
          .map((d) => {
            const mac = d.address.toUpperCase();
            const saved = knownByMac.get(mac);
            return {
              name: saved?.name ?? d.name,
              mac_address: mac,
              device_type: saved?.device_type ?? d.guessed_model,
              ip_address: null,
              signal_strength: null,
              is_connected: d.is_connected,
              device_id: null,
              transport: 'bluetooth' as const,
            };
          });
      }
    } catch (err) {
      console.warn('Bluetooth paired device scan failed:', err);
    }
    const scanned = [...wifiScanned, ...btScanned];
    devices.value = [...scanned, ...rememberedDevices(scanned)];
    return scanned.length;
  } finally {
    isScanning.value = false;
    hasScanned.value = true;
  }
}

async function scanWithRetry() {
  for (let attempt = 0; attempt <= MAX_AUTO_RETRIES; attempt++) {
    if ((await scan()) > 0) return;
    if (attempt < MAX_AUTO_RETRIES) {
      await new Promise((resolve) => setTimeout(resolve, RETRY_DELAY_MS));
    }
  }
}

export type AddDeviceResult =
  | { status: 'added' | 'exists'; device: DivoomDevice }
  | { status: 'unreachable' };

/**
 * Adds a device by IP: it must answer on the LAN. If the cloud reports a device
 * at that IP, its record (model, id) is used; otherwise the given model and name.
 */
async function addDeviceByIp(ip: string, model: string, name: string): Promise<AddDeviceResult> {
  const existing = devices.value.find((d) => d.ip_address === ip);
  if (existing) return { status: 'exists', device: existing };

  if ((await checkDevice(ip)) === 'unreachable') return { status: 'unreachable' };

  await scan();
  const scanned = devices.value.find((d) => d.ip_address === ip && !d.remembered);
  if (scanned) return { status: existing ? 'exists' : 'added', device: scanned };

  const device: DivoomDevice = {
    name: name.trim() || model,
    mac_address: null,
    device_type: model,
    ip_address: ip,
    signal_strength: null,
    is_connected: true,
    device_id: null,
    remembered: true,
  };
  rememberManualDevice(device);
  devices.value = [...devices.value.filter((d) => d.ip_address !== ip), device];
  // Settings saved for this IP before (e.g. when the cloud still reported it) apply again.
  void sendSavedScreens(ip);
  return { status: 'added', device };
}

/** Removes a remembered Wi-Fi device from the list. Its settings stay, for when it is found or added again. */
function forgetRemembered(ip: string): void {
  forgetDevice(ip);
  devices.value = devices.value.filter((d) => !(d.remembered && !isBluetoothDevice(d) && d.ip_address === ip));
}

/** Adds (or updates) a paired Bluetooth Divoom device by MAC address. */
function addBluetoothDevice(mac: string, model: string, name: string): DivoomDevice {
  const upperMac = mac.toUpperCase();
  const device: DivoomDevice = {
    name: name.trim() || model,
    mac_address: upperMac,
    device_type: model,
    ip_address: null,
    signal_strength: null,
    is_connected: false,
    device_id: null,
    transport: 'bluetooth',
    remembered: true,
  };
  rememberBluetoothDevice(device);
  devices.value = [
    ...devices.value.filter(
      (d) => !(isBluetoothDevice(d) && d.mac_address?.toUpperCase() === upperMac),
    ),
    device,
  ];
  return device;
}

/** Disconnects and forgets a Bluetooth device from the list. */
async function forgetBluetooth(mac: string): Promise<void> {
  const upperMac = mac.toUpperCase();
  try {
    await btDisconnect(upperMac);
  } catch {
    // Ignore disconnect errors when removing.
  }
  forgetBluetoothDevice(upperMac);
  devices.value = devices.value.filter(
    (d) => !(isBluetoothDevice(d) && d.mac_address?.toUpperCase() === upperMac),
  );
}

const addDialogVisible = ref(false);

export function useDevices() {
  /** Runs the initial discovery (with retries) once per app session. */
  function ensureScanned() {
    if (!initialScan) {
      initialScan = scanWithRetry();
    }
    return initialScan;
  }

  /** Reactive when called inside a computed/template. */
  function findByRouteId(routeId: string): DivoomDevice | null {
    const target = safeDecode(routeId);
    return devices.value.find((d) => safeDecode(getDeviceRouteId(d)) === target) ?? null;
  }

  return {
    devices,
    isScanning,
    hasScanned,
    scan,
    ensureScanned,
    findByRouteId,
    addDeviceByIp,
    addBluetoothDevice,
    forgetRemembered,
    forgetBluetooth,
    addDialogVisible,
    openAddDevice: () => {
      addDialogVisible.value = true;
    },
  };
}

export function isTimesGate(device: DivoomDevice | null): boolean {
  return device?.device_type === 'Times Gate';
}
