/**
 * Where guests open the jukebox: the address in the QR code.
 */

/** An IPv4 address of a home network. */
export function isLanAddress(host: string): boolean {
  const parts = host.split('.').map(Number);
  if (parts.length !== 4 || parts.some((n) => !Number.isInteger(n) || n < 0 || n > 255)) return false;
  const [a, b] = parts;
  return a === 10 || (a === 192 && b === 168) || (a === 172 && b >= 16 && b <= 31) || (a === 169 && b === 254);
}

/**
 * Addresses to offer, best first. The one this page was opened with works on this network already; names like
 * `localhost` or a computer's name often don't work on a phone, so those never come from here.
 */
export function guestAddresses(page: { origin: string; hostname: string }, serverUrls: string[]): string[] {
  const own = isLanAddress(page.hostname) ? [page.origin] : [];
  return [...new Set([...own, ...serverUrls])];
}

/** The code sits behind `#`, so it never reaches a server log. */
export function guestLink(address: string, code: string): string {
  return `${address}/jukebox#${code}`;
}
