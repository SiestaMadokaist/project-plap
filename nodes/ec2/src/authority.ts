/** The roles that may call the control plane. Any other role, or none, is ignored. */
export const ALLOWED_ROLES = ['api', 'worker'] as const;
export type Role = (typeof ALLOWED_ROLES)[number];

/** What the authority needs of the users table. */
export interface UsersPort {
  /** the role of the user with this wallet address, or `null` if there is no such user */
  roleOf(address: string): Promise<string | null>;
}

const DAY_MS = 24 * 60 * 60 * 1000;

function isAllowed(role: string | null): role is Role {
  return (ALLOWED_ROLES as readonly string[]).includes(role ?? '');
}

/**
 * Whether an address may call: it belongs to a user whose role is `api` or `worker`.
 *
 * What is found is remembered for a day, as `<address>:<role>` (never just the address, so one
 * role can't pass for another), in this container's memory. A role that was taken away is still
 * honoured until then or until the Lambda is redeployed or recycled, which empties it. A user that
 * isn't allowed is not remembered: it is asked again every time, so a grant takes effect at once.
 */
export class Authority {
  private readonly users: UsersPort;
  /** milliseconds, like `Date.now` */
  private readonly now: () => number;
  private readonly remembered = new Map<string, number>();

  constructor(users: UsersPort, now: () => number) {
    this.users = users;
    this.now = now;
  }

  async roleOf(address: string): Promise<Role | null> {
    const now = this.now();
    for (const role of ALLOWED_ROLES) {
      const until = this.remembered.get(`${address}:${role}`);
      if (until !== undefined && until > now) return role;
    }
    const role = await this.users.roleOf(address);
    if (!isAllowed(role)) return null;
    this.remembered.set(`${address}:${role}`, now + DAY_MS);
    return role;
  }
}
