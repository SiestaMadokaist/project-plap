import { existsSync } from 'node:fs';

/**
 * Every environment variable of the service, in one place: nothing else reads `process.env`.
 * Most are set by terraform (`terraform/ec2.tf`, `environment`). The rest are in `envs/.env.ec2`,
 * which `make ec2-package` puts in the zip; what terraform sets wins over it.
 */
export interface Env {
  /** where errors are reported (none: nowhere) */
  SENTRY_DSN: string;
  SENTRY_ENV: string;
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
    SENTRY_DSN: source.SENTRY_DSN ?? '',
    SENTRY_ENV: source.SENTRY_ENV || 'ec2',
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

/** the dotenv file at the zip root; only on lambda, so a test or a local run reads no file */
function loadBundledFile(root: string | undefined): void {
  if (!root) return;
  const path = `${root}/.env.ec2`;
  // never over a variable that is already set
  if (existsSync(path)) process.loadEnvFile(path);
}

loadBundledFile(process.env.LAMBDA_TASK_ROOT);

export const ENV: Env = loadEnv(process.env);
