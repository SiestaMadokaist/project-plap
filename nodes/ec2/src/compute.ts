import { isIP } from 'node:net';
import type { Dns, Ec2Port, InstanceView } from './ports.ts';
import { parseSpawn } from './spawn.ts';
import { BadRequest, cidrOf, plan } from './whitelist.ts';

export interface ComputeConfig {
  /** the security group the whitelist rules live in */
  securityGroup: string;
  /** the only instance types that may be spawned; none: nothing can be */
  instanceTypes: string[];
  /** how many of our instances may exist at once, so a loop of spawns can't run up a bill */
  maxInstances: number;
}

const INSTANCE_ID = /^i-[0-9a-f]{8,17}$/;

/** a single IPv4 address: the record is an A record */
function ipv4(ip: unknown): string {
  if (typeof ip !== 'string' || isIP(ip) !== 4) throw new BadRequest('ip must be an IPv4 address');
  return ip;
}

export class Compute {
  private readonly ec2: Ec2Port;
  /** none: there are no dns routes */
  private readonly dns: Dns | null;
  private readonly config: ComputeConfig;

  constructor(ec2: Ec2Port, dns: Dns | null, config: ComputeConfig) {
    this.ec2 = ec2;
    this.dns = dns;
    this.config = config;
  }

  /** an instance of ours: what a request names, or it is refused. Nothing else is ever touched. */
  private async ours(id: unknown): Promise<InstanceView> {
    if (typeof id !== 'string' || !INSTANCE_ID.test(id)) throw new BadRequest('unknown instance');
    const [instance] = await this.ec2.managed([id]);
    if (!instance) throw new BadRequest('unknown instance');
    return instance;
  }

  /** every instance of ours that isn't gone: the callers get the ids to act on from here */
  async list(): Promise<InstanceView[]> {
    return this.ec2.managed();
  }

  async status(id: unknown): Promise<InstanceView> {
    return this.ours(id);
  }

  /**
   * Launches one instance from what the caller chose (`parseSpawn`), whitelisting its `ip` first.
   * The caller then waits for it on `status`: it is `pending` when this answers.
   */
  async spawn(input: unknown, ip: unknown): Promise<InstanceView> {
    const spec = parseSpawn(input);
    const { instanceTypes, maxInstances } = this.config;
    if (instanceTypes.length === 0) throw new BadRequest('no instance type is allowed to spawn');
    if (spec.instanceType !== undefined && !instanceTypes.includes(spec.instanceType)) {
      throw new BadRequest(`InstanceType must be one of ${instanceTypes.join(', ')}`);
    }
    if (ip !== undefined && ip !== null) cidrOf(typeof ip === 'string' ? ip : '');
    if ((await this.ec2.managed()).length >= maxInstances) {
      throw new BadRequest(`there are already ${maxInstances} instances`);
    }
    if (ip !== undefined && ip !== null) await this.whitelist(ip);
    return this.ec2.run(spec);
  }

  /** makes `ip` the whitelisted address of this instance's group, then starts the instance */
  async start(id: unknown, ip: unknown): Promise<InstanceView> {
    const instance = await this.ours(id);
    if (ip !== undefined && ip !== null) await this.whitelist(ip);
    await this.ec2.start(instance.id);
    return this.ours(instance.id);
  }

  async stop(id: unknown): Promise<InstanceView> {
    const instance = await this.ours(id);
    await this.ec2.stop(instance.id);
    return this.ours(instance.id);
  }

  async reboot(id: unknown): Promise<InstanceView> {
    const instance = await this.ours(id);
    await this.ec2.reboot(instance.id);
    return this.ours(instance.id);
  }

  /** for good: the way a spot instance goes (it can't be stopped) */
  async terminate(id: unknown): Promise<InstanceView> {
    const instance = await this.ours(id);
    await this.ec2.terminate(instance.id);
    return this.ours(instance.id);
  }

  /**
   * Points the engine's name at `ip`, which has to be the public address of an instance of ours
   * that is coming up or running: the name is where plap-api sends its jobs, so a caller can't
   * aim it at an address that isn't one of ours. The instance itself calls this, once it is up.
   */
  async dnsSet(ip: unknown): Promise<{ name: string; ip: string }> {
    const dns = this.enabledDns();
    const address = ipv4(ip);
    const live = ['pending', 'running'];
    const instances = await this.ec2.managed();
    if (!instances.some((i) => i.publicIp === address && live.includes(i.state))) {
      throw new BadRequest('that is not the address of one of our instances');
    }
    await dns.point(address);
    return { name: dns.name, ip: address };
  }

  /**
   * Takes the name away if it still points at `ip`: an instance that is going away calls this, and
   * does nothing to the name if a newer instance has taken it over.
   */
  async dnsClear(ip: unknown): Promise<{ name: string; released: boolean }> {
    const dns = this.enabledDns();
    return { name: dns.name, released: await dns.release(ipv4(ip)) };
  }

  private enabledDns(): Dns {
    if (this.dns === null) throw new BadRequest('dns is not enabled');
    return this.dns;
  }

  /** opens every port of the group to `ip` alone (of its family): the rest it owns are revoked */
  async whitelist(ip: unknown): Promise<void> {
    if (typeof ip !== 'string') throw new BadRequest('ip is needed');
    const group = await this.ec2.whitelist(this.config.securityGroup);
    const { revoke, authorize } = plan(group.rules, ip);
    if (revoke.length > 0) await this.ec2.revoke(group.groupId, revoke);
    if (authorize.length > 0) await this.ec2.authorize(group.groupId, authorize);
  }
}
