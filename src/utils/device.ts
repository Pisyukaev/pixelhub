export const DEFAULT_DEVICE_PORT = 80;
export const ALT_DEVICE_PORT = 9000;

const IPV4 = /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/;

export function isValidIpv4(ip: string): boolean {
  return IPV4.test(ip);
}

/** Parses an integer TCP port in `1..=65535`; returns `null` when empty or invalid. */
export function parsePort(raw: string | number | null | undefined): number | null {
  if (raw === null || raw === undefined) return null;
  const text = String(raw).trim();
  if (!/^\d{1,5}$/.test(text)) return null;
  const port = Number(text);
  return port >= 1 && port <= 65535 ? port : null;
}

/** True when a port input field is empty or a valid `1..=65535` TCP port. */
export function isValidPortInput(raw: string): boolean {
  return raw.trim() === '' || parsePort(raw) !== null;
}

/** Splits `"192.168.1.42:9000"` into `{ host, port }` when a valid port is present. */
export function splitDeviceAddress(address: string): { host: string; port: number | null } {
  const idx = address.indexOf(':');
  if (idx > 0 && idx === address.lastIndexOf(':')) {
    const host = address.slice(0, idx);
    const port = parsePort(address.slice(idx + 1));
    if (port !== null) return { host, port };
  }
  return { host: address, port: null };
}

/** Formats `host` + optional port, omitting the default port 80. */
export function formatDeviceAddress(host: string, port?: number | null): string {
  return !port || port === DEFAULT_DEVICE_PORT ? host : `${host}:${port}`;
}

/** True for `"<ipv4>"` or `"<ipv4>:<1..65535>"`. */
export function isValidDeviceAddress(address: string): boolean {
  if (!address) return false;
  const idx = address.indexOf(':');
  if (idx === -1) return isValidIpv4(address);
  if (idx !== address.lastIndexOf(':')) return false;
  return isValidIpv4(address.slice(0, idx)) && parsePort(address.slice(idx + 1)) !== null;
}

export function safeDecodeRouteId(routeId: string): string {
  try {
    return decodeURIComponent(routeId);
  } catch {
    return routeId;
  }
}

/** Device routes use the (URL-encoded) address as id; returns `ip` or `ip:port`, or null if not valid. */
export function parseDeviceIp(routeId: string | undefined): string | null {
  if (!routeId) return null;
  const decoded = safeDecodeRouteId(routeId);
  return isValidDeviceAddress(decoded) ? decoded : null;
}
