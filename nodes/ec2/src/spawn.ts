import type { RunSpec } from './ports.ts';
import { BadRequest } from './whitelist.ts';

/**
 * What a caller may put in `input` of `/compute/spawn`: the same names as the EC2 RunInstances
 * input, but only these. Anything else (UserData, IamInstanceProfile, SecurityGroupIds, KeyName,
 * counts, tags ...) is refused rather than ignored, because a caller that could set them could
 * run its own code with our instance profile. Those come from the launch template, or are fixed
 * by the service.
 */
export const SPAWN_KEYS = ['ImageId', 'InstanceType', 'LaunchTemplate', 'InstanceMarketOptions'];

function object(value: unknown, what: string, allowed: string[]): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new BadRequest(`${what} must be an object`);
  }
  for (const key of Object.keys(value)) {
    if (!allowed.includes(key)) {
      throw new BadRequest(`${what}.${key} can't be set here; only ${allowed.join(', ')}`);
    }
  }
  return value as Record<string, unknown>;
}

function text(value: unknown, what: string, shape: RegExp): string {
  if (typeof value !== 'string' || !shape.test(value)) throw new BadRequest(`${what} is not valid`);
  return value;
}

export function parseSpawn(input: unknown): RunSpec {
  const given = object(input, 'input', SPAWN_KEYS);
  const spec: RunSpec = { spot: false };
  if (given.ImageId !== undefined) {
    spec.imageId = text(given.ImageId, 'ImageId', /^ami-[0-9a-f]{8,17}$/);
  }
  if (given.InstanceType !== undefined) {
    spec.instanceType = text(given.InstanceType, 'InstanceType', /^[a-z0-9-]+\.[a-z0-9]+$/);
  }
  if (given.LaunchTemplate !== undefined) {
    const template = object(given.LaunchTemplate, 'LaunchTemplate', ['LaunchTemplateId', 'Version']);
    spec.launchTemplate = {
      id: text(template.LaunchTemplateId, 'LaunchTemplateId', /^lt-[0-9a-f]{8,17}$/),
      ...(template.Version === undefined
        ? {}
        : { version: text(template.Version, 'Version', /^(\d{1,6}|\$Latest|\$Default)$/) }),
    };
  }
  if (given.InstanceMarketOptions !== undefined) {
    const market = object(given.InstanceMarketOptions, 'InstanceMarketOptions', ['MarketType']);
    if (market.MarketType !== 'spot') throw new BadRequest('MarketType can only be spot');
    spec.spot = true;
  }
  if (spec.imageId === undefined && spec.launchTemplate === undefined) {
    throw new BadRequest('an ImageId or a LaunchTemplate is needed');
  }
  return spec;
}
