/**
 * Every environment variable of the service, in one place: nothing else reads `process.env`.
 * They are set by terraform (`terraform/ec2.tf`, `environment`).
 */
export interface Env {
  /** picks the users table: `<STAGE>-users` */
  STAGE: string;
  /** where the instances are, and so the security group and the launch templates: not where this runs */
  EC2_REGION: string;
  /** the record the engine is reached at, and the hosted zone it is in (none: no dns routes) */
  DNS_NAME: string;
  HOSTED_ZONE_ID: string;
  /** the security group the ip whitelist lives in, by name */
  SECURITY_GROUP: string;
  /** the tag key every instance of ours has (its value is `true`) */
  TAG_KEY: string;
  /** the instance profile a spawned instance runs as, by name */
  IAM_INSTANCE_PROFILE: string;
  /** the only instance types `spawn` takes; none: it takes none */
  INSTANCE_TYPES: string[];
  /** how many of our instances may exist at once */
  MAX_INSTANCES: number;
}

/** from a source shaped like `process.env`; what is missing or unreadable falls to the safe side */
export function loadEnv(source: Record<string, string | undefined>): Env {
  const max = Number(source.MAX_INSTANCES);
  return {
    STAGE: source.STAGE || 'production',
    EC2_REGION: source.EC2_REGION || 'us-east-1',
    DNS_NAME: source.DNS_NAME || 'plap-engine.ramadoka.com',
    HOSTED_ZONE_ID: source.HOSTED_ZONE_ID ?? '',
    SECURITY_GROUP: source.SECURITY_GROUP || 'ec2-stable-diffusions',
    TAG_KEY: source.TAG_KEY || 'plap:managed',
    IAM_INSTANCE_PROFILE: source.IAM_INSTANCE_PROFILE ?? '',
    INSTANCE_TYPES: (source.INSTANCE_TYPES ?? '').split(',').map((t) => t.trim()).filter(Boolean),
    // not a whole number, or missing: one, the cheapest mistake
    MAX_INSTANCES: Number.isInteger(max) && max >= 0 && source.MAX_INSTANCES ? max : 1,
  };
}

export const ENV: Env = loadEnv(process.env);
