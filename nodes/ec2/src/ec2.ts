import {
  AuthorizeSecurityGroupIngressCommand,
  DescribeInstancesCommand,
  DescribeSecurityGroupsCommand,
  RebootInstancesCommand,
  RevokeSecurityGroupIngressCommand,
  RunInstancesCommand,
  StartInstancesCommand,
  StopInstancesCommand,
  TerminateInstancesCommand,
  type EC2Client,
  type Instance,
  type IpPermission,
} from '@aws-sdk/client-ec2';
import type { Ec2Port, InstanceView, Rule, RunSpec, Whitelist } from './ports.ts';

/** marks the rules this service owns, so it only ever touches rules it made itself */
export const RULE_MARKER = 'managed-ip-whitelist';

function permissions(rules: Rule[], described: boolean): IpPermission[] {
  return rules.map((rule) => {
    const v6 = rule.cidr.includes(':');
    const description = described ? RULE_MARKER : undefined;
    return {
      IpProtocol: rule.protocol,
      FromPort: 0,
      ToPort: 65535,
      ...(v6
        ? { Ipv6Ranges: [{ CidrIpv6: rule.cidr, Description: description }] }
        : { IpRanges: [{ CidrIp: rule.cidr, Description: description }] }),
    };
  });
}

function view(i: Instance): InstanceView {
  return {
    id: i.InstanceId ?? '',
    state: i.State?.Name ?? 'unknown',
    type: i.InstanceType ?? null,
    publicIp: i.PublicIpAddress ?? null,
    privateIp: i.PrivateIpAddress ?? null,
    name: i.Tags?.find((t) => t.Key === 'Name')?.Value ?? null,
    spot: i.InstanceLifecycle === 'spot',
    launchedAt: i.LaunchTime?.toISOString() ?? null,
  };
}

export interface SdkEc2Config {
  /** the tag every instance of ours has, set at launch and filtered on everywhere else */
  tagKey: string;
  tagValue: string;
  /** the instance profile spawned instances run as: fixed here, never a caller's choice */
  instanceProfile: string;
}

/** `Ec2Port` on the AWS SDK. */
export class SdkEc2 implements Ec2Port {
  private readonly client: EC2Client;
  private readonly config: SdkEc2Config;

  constructor(client: EC2Client, config: SdkEc2Config) {
    this.client = client;
    this.config = config;
  }

  async managed(ids?: string[]): Promise<InstanceView[]> {
    const { tagKey, tagValue } = this.config;
    const filters = [{ Name: `tag:${tagKey}`, Values: [tagValue] }];
    if (ids === undefined) {
      filters.push({ Name: 'instance-state-name', Values: ['pending', 'running', 'stopping', 'stopped'] });
    }
    try {
      const out = await this.client.send(
        new DescribeInstancesCommand({ Filters: filters, ...(ids ? { InstanceIds: ids } : {}) }),
      );
      return (out.Reservations ?? []).flatMap((r) => r.Instances ?? []).map(view);
    } catch (err) {
      // an id that doesn't exist is an instance that isn't ours
      if (err instanceof Error && err.name.startsWith('InvalidInstanceID')) return [];
      throw err;
    }
  }

  async run(spec: RunSpec): Promise<InstanceView> {
    const { tagKey, tagValue, instanceProfile } = this.config;
    if (!spec.launchTemplate && !instanceProfile) throw new Error('IAM_INSTANCE_PROFILE is not set');
    const out = await this.client.send(
      new RunInstancesCommand({
        MinCount: 1,
        MaxCount: 1,
        ImageId: spec.imageId,
        InstanceType: spec.instanceType as never,
        ...(spec.launchTemplate
          ? { LaunchTemplate: { LaunchTemplateId: spec.launchTemplate.id, Version: spec.launchTemplate.version } }
          : {}),
        ...(spec.spot ? { InstanceMarketOptions: { MarketType: 'spot' as const } } : {}),
        // a launch template brings its own profile: sending one as well is refused when the
        // template names it by ARN. Which role may be passed is still limited by our IAM policy.
        ...(spec.launchTemplate ? {} : { IamInstanceProfile: { Name: instanceProfile } }),
        TagSpecifications: [{ ResourceType: 'instance', Tags: [{ Key: tagKey, Value: tagValue }] }],
      }),
    );
    const [instance] = out.Instances ?? [];
    if (!instance) throw new Error('RunInstances launched nothing');
    return view(instance);
  }

  async start(id: string): Promise<void> {
    await this.client.send(new StartInstancesCommand({ InstanceIds: [id] }));
  }

  async stop(id: string): Promise<void> {
    await this.client.send(new StopInstancesCommand({ InstanceIds: [id] }));
  }

  async reboot(id: string): Promise<void> {
    await this.client.send(new RebootInstancesCommand({ InstanceIds: [id] }));
  }

  async terminate(id: string): Promise<void> {
    await this.client.send(new TerminateInstancesCommand({ InstanceIds: [id] }));
  }

  async whitelist(groupName: string): Promise<Whitelist> {
    const out = await this.client.send(
      new DescribeSecurityGroupsCommand({ Filters: [{ Name: 'group-name', Values: [groupName] }] }),
    );
    const [group] = out.SecurityGroups ?? [];
    if (!group?.GroupId) throw new Error(`security group not found: ${groupName}`);
    const rules: Rule[] = [];
    for (const perm of group.IpPermissions ?? []) {
      if (perm.IpProtocol !== 'tcp' && perm.IpProtocol !== 'udp') continue;
      for (const range of perm.IpRanges ?? []) {
        if (range.Description === RULE_MARKER && range.CidrIp) {
          rules.push({ protocol: perm.IpProtocol, cidr: range.CidrIp });
        }
      }
      for (const range of perm.Ipv6Ranges ?? []) {
        if (range.Description === RULE_MARKER && range.CidrIpv6) {
          rules.push({ protocol: perm.IpProtocol, cidr: range.CidrIpv6 });
        }
      }
    }
    return { groupId: group.GroupId, rules };
  }

  async authorize(groupId: string, rules: Rule[]): Promise<void> {
    try {
      await this.client.send(
        new AuthorizeSecurityGroupIngressCommand({
          GroupId: groupId,
          IpPermissions: permissions(rules, true),
        }),
      );
    } catch (err) {
      // someone else made the same rule meanwhile: it is there, which is what was asked
      if (err instanceof Error && err.name === 'InvalidPermission.Duplicate') return;
      throw err;
    }
  }

  async revoke(groupId: string, rules: Rule[]): Promise<void> {
    await this.client.send(
      new RevokeSecurityGroupIngressCommand({
        GroupId: groupId,
        IpPermissions: permissions(rules, false),
      }),
    );
  }
}
