import assert from 'node:assert/strict';
import { test } from 'node:test';
import { loadEnv } from './env.ts';

test('what terraform sets is read, lists split and trimmed', () => {
  const env = loadEnv({
    SENTRY_DSN: 'https://k@sentry.example/1',
    SENTRY_ENV: 'ec2-test',
    STAGE: 'staging',
    EC2_REGION: 'us-east-2',
    DNS_NAME: 'engine.example.com',
    HOSTED_ZONE_ID: 'Z123',
    SECURITY_GROUP: 'gpu-sg',
    TAG_KEY: 'x:managed',
    IAM_INSTANCE_PROFILE: 'gpu-profile',
    INSTANCE_TYPES: 'g5.xlarge, g4dn.xlarge,,',
    MAX_INSTANCES: '3',
  });
  assert.deepEqual(env, {
    SENTRY_DSN: 'https://k@sentry.example/1',
    SENTRY_ENV: 'ec2-test',
    STAGE: 'staging',
    EC2_REGION: 'us-east-2',
    DNS_NAME: 'engine.example.com',
    HOSTED_ZONE_ID: 'Z123',
    SECURITY_GROUP: 'gpu-sg',
    TAG_KEY: 'x:managed',
    IAM_INSTANCE_PROFILE: 'gpu-profile',
    INSTANCE_TYPES: ['g5.xlarge', 'g4dn.xlarge'],
    MAX_INSTANCES: 3,
  });
});

test('nothing set falls to the safe side: production, no types, one instance', () => {
  const env = loadEnv({});
  assert.equal(env.SENTRY_DSN, '');
  assert.equal(env.SENTRY_ENV, 'ec2');
  assert.equal(env.STAGE, 'production');
  assert.equal(env.EC2_REGION, 'us-east-1');
  assert.equal(env.DNS_NAME, 'plap-engine.ramadoka.com');
  assert.equal(env.HOSTED_ZONE_ID, '');
  assert.equal(env.SECURITY_GROUP, 'ec2-stable-diffusions');
  assert.equal(env.TAG_KEY, 'plap:managed');
  assert.equal(env.IAM_INSTANCE_PROFILE, '');
  assert.deepEqual(env.INSTANCE_TYPES, []);
  assert.equal(env.MAX_INSTANCES, 1);
});

test('a limit that is not a whole number is one, and zero stops spawning', () => {
  for (const bad of ['', 'many', '1.5', '-2']) assert.equal(loadEnv({ MAX_INSTANCES: bad }).MAX_INSTANCES, 1, bad);
  assert.equal(loadEnv({ MAX_INSTANCES: '0' }).MAX_INSTANCES, 0);
});
