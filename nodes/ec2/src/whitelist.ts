import { isIP } from 'node:net';
import type { Rule } from './ports.ts';

export const PROTOCOLS = ['tcp', 'udp'] as const;

/** The only address a whitelist takes: a plain IPv4 or IPv6, never a range. */
export function cidrOf(ip: string): string {
  switch (isIP(ip)) {
    case 4:
      return `${ip}/32`;
    case 6:
      return `${ip}/128`;
    default:
      throw new BadRequest(`not an ip address: ${ip}`);
  }
}

/**
 * What to change so that `ip` is the one address the managed rules open: every managed rule of
 * another address of the same family goes (the whitelist follows the user around), and tcp and udp
 * are added for `ip` where they aren't yet.
 */
export function plan(managed: Rule[], ip: string): { revoke: Rule[]; authorize: Rule[] } {
  const target = cidrOf(ip);
  const v6 = target.includes(':');
  const sameFamily = (r: Rule) => r.cidr.includes(':') === v6;
  const revoke = managed.filter((r) => sameFamily(r) && r.cidr !== target);
  const authorize = PROTOCOLS.filter(
    (protocol) => !managed.some((r) => r.protocol === protocol && r.cidr === target),
  ).map((protocol) => ({ protocol, cidr: target }));
  return { revoke, authorize };
}

/** A request the caller got wrong: 400, and its message is for them. */
export class BadRequest extends Error {}
