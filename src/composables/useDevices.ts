import { ref } from 'vue';

import { probeDevice } from '../api/common';
import type { DivoomDevice } from '../types/device';
import { formatDeviceAddress, safeDecodeRouteId, splitDeviceAddress } from '../utils/device';
import { forgetDevice, loadKnownDevices, rememberManualDevice } from '../utils/knownDevices';
import { scanDevicesFollowingIps, sendSavedScreens } from './useDeviceMoves';

const MAX_AUTO_RETRIES = 3;
const RETRY_DELAY_MS = 3000;

/** Remembered devices missing from the scan. */
function rememberedDevices(scanned: DivoomDevice[]): DivoomDevice[] {
  const ips = new Set(scanned.map((d) => d.ip_address));
  return loadKnownDevices()
    .filter((d) => !ips.has(d.ip_address))
    .map((d) => ({ ...d, signal_strength: null, is_connected: false, remembered: true }));
}

// Module-level state: the device list is shared by the sidebar, the home page and device pages.
// Remembered devices are there from the start, so device pages and startup tasks don't wait for the cloud.
const devices = ref<DivoomDevice[]>(rememberedDevices([]));
const isScanning = ref(false);
const hasScanned = ref(false);
let initialScan: Promise<void> | null = null;

export function getDeviceRouteId(device: DivoomDevice): string {
  return encodeURIComponent(device.ip_address || device.mac_address || device.name);
}

/** Scans the cloud; returns how many devices it reported. Whether each one answers is `useDeviceStatus.ts`. */
async function scanWithPreferredPorts(preferredPorts?: Record<string, number | null>): Promise<number> {
  isScanning.value = true;
  try {
    const scanned = await scanDevicesFollowingIps({ resendScreens: true, preferredPorts });
    devices.value = [...scanned, ...rememberedDevices(scanned)];
    return scanned.length;
  } finally {
    isScanning.value = false;
    hasScanned.value = true;
  }
}

function scan(): Promise<number> {
  return scanWithPreferredPorts();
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
  | { status: 'unreachable'; error?: string | null };

/**
 * Adds a device by IP: it must answer on the LAN (no cloud connection required).
 * Reuses cloud metadata if already scanned at that host, and runs a background
 * cloud scan afterwards to reconcile device_id/MAC without blocking offline setups.
 */
async function addDeviceByIp(ip: string, model: string, name: string): Promise<AddDeviceResult> {
  const { host, port } = splitDeviceAddress(ip.trim());
  const address = formatDeviceAddress(host, port);

  const existing = devices.value.find((d) => d.ip_address === address);
  if (existing) return { status: 'exists', device: existing };

  const probe = await probeDevice(address);
  if (probe.status === 'unreachable') {
    return { status: 'unreachable', error: probe.error };
  }

  const sameHost = devices.value.find(
    (d) => !d.remembered && d.ip_address && splitDeviceAddress(d.ip_address).host === host,
  );
  const device: DivoomDevice = sameHost
    ? { ...sameHost, ip_address: address, is_connected: true }
    : {
        name: name.trim() || model,
        mac_address: null,
        device_type: model,
        ip_address: address,
        signal_strength: null,
        is_connected: true,
        device_id: null,
        remembered: true,
      };
  if (!sameHost) rememberManualDevice(device);
  devices.value = [
    ...devices.value.filter(
      (d) => d.ip_address !== address && (!sameHost || d.ip_address !== sameHost.ip_address),
    ),
    device,
  ];
  // Settings saved for this IP before (e.g. when the cloud still reported it) apply again.
  void sendSavedScreens(address);
  void scanWithPreferredPorts({ [host]: port });
  return { status: 'added', device };
}

/** Removes a remembered device from the list. Its settings stay, for when it is found or added again. */
function forgetRemembered(ip: string): void {
  forgetDevice(ip);
  devices.value = devices.value.filter((d) => !(d.remembered && d.ip_address === ip));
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
    const target = safeDecodeRouteId(routeId);
    return devices.value.find((d) => (d.ip_address || d.mac_address || d.name) === target) ?? null;
  }

  return {
    devices,
    isScanning,
    hasScanned,
    scan,
    ensureScanned,
    findByRouteId,
    addDeviceByIp,
    forgetRemembered,
    addDialogVisible,
    openAddDevice: () => {
      addDialogVisible.value = true;
    },
  };
}

export function isTimesGate(device: DivoomDevice | null): boolean {
  return device?.device_type === 'Times Gate';
}
