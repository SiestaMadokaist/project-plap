import type { Dns, Ec2Port, InstanceView, Rule, RunSpec, Whitelist } from './ports.ts';

export const ID = 'i-0123456789abcdef0';

export const IP = '198.51.100.9';

function instance(id: string, state: string): InstanceView {
  return { id, state, type: 'g5.xlarge', publicIp: state === 'terminated' ? null : IP, privateIp: '10.0.0.1', name: 'gpu', spot: false, launchedAt: null };
}

/** a record that remembers where it points; `null`: there is none */
export class FakeDns implements Dns {
  readonly name = 'plap-engine.example.com';
  record: string | null = null;
  async point(ip: string): Promise<void> {
    this.record = ip;
  }
  async release(ip: string): Promise<boolean> {
    if (this.record !== ip) return false;
    this.record = null;
    return true;
  }
}

/** an EC2 that remembers what it was asked. Its `instances` are all of ours: anything else doesn't exist. */
export class FakeEc2 implements Ec2Port {
  calls: string[] = [];
  instances: InstanceView[] = [instance(ID, 'stopped')];
  rules: Rule[] = [];
  spawned: RunSpec[] = [];

  private set(id: string, state: string): void {
    this.instances = this.instances.map((i) => (i.id === id ? { ...i, state } : i));
  }

  async managed(ids?: string[]): Promise<InstanceView[]> {
    if (ids === undefined) return this.instances.filter((i) => i.state !== 'terminated');
    return this.instances.filter((i) => ids.includes(i.id));
  }
  async run(spec: RunSpec): Promise<InstanceView> {
    this.calls.push('run');
    this.spawned.push(spec);
    const created = instance(`i-${String(this.instances.length).padStart(17, '0')}`, 'pending');
    this.instances.push(created);
    return created;
  }
  async start(id: string): Promise<void> {
    this.calls.push(`start ${id}`);
    this.set(id, 'pending');
  }
  async stop(id: string): Promise<void> {
    this.calls.push(`stop ${id}`);
    this.set(id, 'stopping');
  }
  async reboot(id: string): Promise<void> {
    this.calls.push(`reboot ${id}`);
  }
  async terminate(id: string): Promise<void> {
    this.calls.push(`terminate ${id}`);
    this.set(id, 'shutting-down');
  }
  async whitelist(): Promise<Whitelist> {
    return { groupId: 'sg-1', rules: this.rules };
  }
  async authorize(_: string, rules: Rule[]): Promise<void> {
    this.calls.push(`authorize ${rules.map((r) => `${r.protocol}:${r.cidr}`).join(',')}`);
    this.rules.push(...rules);
  }
  async revoke(_: string, rules: Rule[]): Promise<void> {
    this.calls.push(`revoke ${rules.map((r) => `${r.protocol}:${r.cidr}`).join(',')}`);
    this.rules = this.rules.filter((r) => !rules.some((x) => x.protocol === r.protocol && x.cidr === r.cidr));
  }
}
