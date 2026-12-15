import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { EC2Client, RunInstancesCommandInput } from '@aws-sdk/client-ec2';

import { SdkEc2 } from './ec2.ts';
import type { RunSpec } from './ports.ts';

/** what `run` asks EC2 for */
async function launched(spec: RunSpec): Promise<RunInstancesCommandInput> {
  const sent: RunInstancesCommandInput[] = [];
  const client = {
    send: async (command: { input: RunInstancesCommandInput }) => {
      sent.push(command.input);
      return { Instances: [{ InstanceId: 'i-1', State: { Name: 'pending' } }] };
    },
  } as unknown as EC2Client;
  const ec2 = new SdkEc2(client, { tagKey: 'plap:managed', tagValue: 'true', instanceProfile: 'gpu-profile' });
  await ec2.run(spec);
  return sent[0]!;
}

test('a launch template brings its own instance profile', async () => {
  const input = await launched({ launchTemplate: { id: 'lt-1', version: '3' }, spot: false });
  assert.equal(input.IamInstanceProfile, undefined);
  assert.deepEqual(input.LaunchTemplate, { LaunchTemplateId: 'lt-1', Version: '3' });
});

test('without a template the configured profile is attached', async () => {
  const input = await launched({ imageId: 'ami-1', instanceType: 'g6.xlarge', spot: true });
  assert.deepEqual(input.IamInstanceProfile, { Name: 'gpu-profile' });
});
