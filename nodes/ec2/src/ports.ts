/** What an instance looks like to the callers: only what they act on. */
export interface InstanceView {
  id: string;
  /** `pending`, `running`, `stopping`, `stopped`, `shutting-down`, `terminated`, or `unknown` */
  state: string;
  type: string | null;
  publicIp: string | null;
  privateIp: string | null;
  name: string | null;
  /** a spot instance can't be stopped, only terminated */
  spot: boolean;
  /** ISO time it was launched */
  launchedAt: string | null;
}

/** One ingress rule of the managed whitelist: a protocol open to the whole port range of a CIDR. */
export interface Rule {
  protocol: 'tcp' | 'udp';
  cidr: string;
}

/** The managed rules a security group has now, and its id. */
export interface Whitelist {
  groupId: string;
  rules: Rule[];
}

/**
 * What a caller may choose when it spawns an instance, already checked. Everything else of a
 * launch (the tag, the instance profile, how many) is fixed by the service: see `SdkEc2.run`.
 */
export interface RunSpec {
  imageId?: string;
  instanceType?: string;
  launchTemplate?: { id: string; version?: string };
  spot: boolean;
}

/** The one DNS record the engine is reached by (e.g. `plap-engine.example.com`, an A record). */
export interface Dns {
  /** the record's name */
  readonly name: string;
  /** makes the record point at `ip` alone, whatever it pointed at before */
  point(ip: string): Promise<void>;
  /** removes the record, but only if it points at `ip` and nothing else; whether it did */
  release(ip: string): Promise<boolean>;
}

/** What the usecases need of EC2. The SDK stays behind it: see `ec2.ts`. */
export interface Ec2Port {
  /**
   * Our instances, and no others: the ones with our tag. Without `ids`, those not gone (not
   * terminated); with them, those of `ids` in any state, and the ones that aren't ours or don't
   * exist are not in the answer.
   */
  managed(ids?: string[]): Promise<InstanceView[]>;
  /** launches one instance, tagged as ours */
  run(spec: RunSpec): Promise<InstanceView>;
  start(id: string): Promise<void>;
  stop(id: string): Promise<void>;
  reboot(id: string): Promise<void>;
  terminate(id: string): Promise<void>;
  whitelist(groupName: string): Promise<Whitelist>;
  authorize(groupId: string, rules: Rule[]): Promise<void>;
  revoke(groupId: string, rules: Rule[]): Promise<void>;
}
