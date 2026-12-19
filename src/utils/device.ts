import type { DivoomDevice } from '../types/device';

const IPV4 = /^(\d{1,3}\.){3}\d{1,3}$/;
const BT_ROUTE = /^bt:(([0-9A-Fa-f]{2}:){5}[0-9A-Fa-f]{2})$/;

/** Device routes use the (URL-encoded) IP as id; returns the IP or null if the id is not an IP. */
export function parseDeviceIp(routeId: string | undefined): string | null {
  if (!routeId) return null;
  const decoded = decodeURIComponent(routeId);
  return IPV4.test(decoded) ? decoded : null;
}

export function isBluetoothDevice(device: Pick<DivoomDevice, 'transport'> | null | undefined): boolean {
  return device?.transport === 'bluetooth';
}

export function bluetoothRouteId(mac: string): string {
  return encodeURIComponent(`bt:${mac.toUpperCase()}`);
}

export function parseBluetoothAddress(routeId: string | undefined): string | null {
  if (!routeId) return null;
  const decoded = decodeURIComponent(routeId);
  const match = BT_ROUTE.exec(decoded);
  return match ? match[1].toUpperCase() : null;
}

export function isBluetoothRouteId(routeId: string | undefined): boolean {
  return parseBluetoothAddress(routeId) !== null;
}

export function btMatrixSizeForModel(deviceType: string): 16 | 32 {
  return /max|32/i.test(deviceType) ? 32 : 16;
}
