import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { APIGatewayProxyEventV2, APIGatewayProxyStructuredResultV2 } from 'aws-lambda';
import { Wallet } from 'ethers';
import { Authority, type UsersPort } from './authority.ts';
import { Compute } from './compute.ts';
import { FakeDns, FakeEc2, ID, IP } from './fake.ts';
import { makeHandler } from './handler.ts';
import { signedMessage } from './signed.ts';

const ACCOUNT_0 = new Wallet('0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80');
const OTHER = new Wallet('0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d');
const NOW = 1_797_034_352;
/** the lambda's clock, and the callers': they agree unless a test moves one */
const clock = { ms: NOW * 1000 };

/** a users table that says who has which role, and counts how often it was asked */
class FakeUsers implements UsersPort {
  asked = 0;
  roles = new Map<string, string>([[ACCOUNT_0.address.toLowerCase(), 'api']]);
  async roleOf(address: string): Promise<string | null> {
    this.asked += 1;
    return this.roles.get(address) ?? null;
  }
}

function setup() {
  const ec2 = new FakeEc2();
  const dns = new FakeDns();
  const users = new FakeUsers();
  clock.ms = NOW * 1000;
  const compute = new Compute(ec2, dns, { securityGroup: 'sg-name', instanceTypes: ['g5.xlarge'], maxInstances: 2 });
  const handle = makeHandler(compute, new Authority(users, () => clock.ms), () => clock.ms);
  return { ec2, dns, users, clock, handle };
}

/** a request signed by `wallet`, `ago` seconds ago */
async function signed(path: string, body: unknown, wallet: Wallet = ACCOUNT_0, ago = 0) {
  const text = typeof body === 'string' ? body : JSON.stringify(body);
  const timestamp = String(Math.floor(clock.ms / 1000) - ago);
  const signature = await wallet.signMessage(signedMessage('POST', path, timestamp, text));
  return event(path, text, { headers: { 'x-timestamp': timestamp, 'x-signature': signature } });
}

function event(path: string, text: string, over: Partial<APIGatewayProxyEventV2> = {}) {
  return {
    rawPath: path,
    headers: {},
    body: text,
    isBase64Encoded: false,
    requestContext: { http: { method: 'POST' } },
    ...over,
  } as unknown as APIGatewayProxyEventV2;
}

async function call(handle: ReturnType<typeof setup>['handle'], e: APIGatewayProxyEventV2) {
  const out = (await handle(e)) as APIGatewayProxyStructuredResultV2;
  return { status: out.statusCode, body: JSON.parse(out.body ?? '{}') };
}

test('start whitelists the caller first, then starts, and answers with the state', async () => {
  const { ec2, handle } = setup();
  const out = await call(handle, await signed('/compute/start', { instance_id: ID, ip: '203.0.113.7' }));
  assert.equal(out.status, 200);
  assert.equal(out.body.instance.state, 'pending');
  assert.deepEqual(ec2.calls, ['authorize tcp:203.0.113.7/32,udp:203.0.113.7/32', `start ${ID}`]);
});

test('start without an ip leaves the whitelist alone', async () => {
  const { ec2, handle } = setup();
  await call(handle, await signed('/compute/start', { instance_id: ID }));
  assert.deepEqual(ec2.calls, [`start ${ID}`]);
});

test('stop and reboot act on the instance, and status and list only read', async () => {
  const { ec2, handle } = setup();
  assert.equal((await call(handle, await signed('/compute/stop', { instance_id: ID }))).body.instance.state, 'stopping');
  assert.equal((await call(handle, await signed('/compute/reboot', { instance_id: ID }))).status, 200);
  assert.deepEqual(ec2.calls, [`stop ${ID}`, `reboot ${ID}`]);
  assert.equal((await call(handle, await signed('/compute/status', { instance_id: ID }))).status, 200);
  const list = await call(handle, await signed('/compute/list', ''));
  assert.deepEqual(list.body.instances.map((i: { id: string }) => i.id), [ID]);
  assert.equal(ec2.calls.length, 2);
});

test('an instance that is not on the list is never touched', async () => {
  const { ec2, handle } = setup();
  for (const instance_id of ['i-other', '', 7, null, undefined, ['i-0123456789abcdef0']]) {
    for (const path of ['/compute/start', '/compute/stop', '/compute/reboot', '/compute/status']) {
      const out = await call(handle, await signed(path, { instance_id }));
      assert.equal(out.status, 400, `${path} ${String(instance_id)}`);
    }
  }
  assert.deepEqual(ec2.calls, []);
});

test('a bad ip stops start before anything happens', async () => {
  const { ec2, handle } = setup();
  for (const ip of ['0.0.0.0/0', 'nope', 5]) {
    const out = await call(handle, await signed('/compute/start', { instance_id: ID, ip }));
    assert.equal(out.status, 400, String(ip));
  }
  assert.deepEqual(ec2.calls, []);
});

test('whitelist moves the open address', async () => {
  const { ec2, handle } = setup();
  await call(handle, await signed('/compute/whitelist', { ip: '198.51.100.1' }));
  await call(handle, await signed('/compute/whitelist', { ip: '203.0.113.7' }));
  assert.deepEqual(ec2.rules.map((r) => r.cidr), ['203.0.113.7/32', '203.0.113.7/32']);
  assert.equal((await call(handle, await signed('/compute/whitelist', {}))).status, 400);
});

test('a request is the signer of it, and only for its own route, body and time', async () => {
  const { ec2, users, clock, handle } = setup();
  const good = await signed('/compute/stop', { instance_id: ID });
  const { headers } = good;
  // the same signature on another route, another body, or an hour later
  const elsewhere = event('/compute/reboot', JSON.stringify({ instance_id: ID }), { headers });
  const other = event('/compute/stop', JSON.stringify({ instance_id: ID, x: 1 }), { headers });
  // a signature that doesn't fit the request recovers some other address: never one of ours
  for (const e of [elsewhere, other]) assert.ok([401, 403].includes((await call(handle, e)).status ?? 0));
  clock.ms += 3_600_000;
  assert.equal((await call(handle, good)).status, 401);
  clock.ms = NOW * 1000;
  assert.equal(users.asked, 2);
  // a signature from the future is as bad as one from the past
  assert.equal((await call(handle, await signed('/compute/stop', { instance_id: ID }, ACCOUNT_0, -61))).status, 401);
  assert.equal((await call(handle, await signed('/compute/stop', { instance_id: ID }, ACCOUNT_0, 61))).status, 401);
  assert.equal((await call(handle, await signed('/compute/stop', { instance_id: ID }, ACCOUNT_0, 59))).status, 200);
  assert.equal(users.asked, 3);
  assert.deepEqual(ec2.calls, [`stop ${ID}`]);
});

test('no signature, a broken one, or none of ours is refused before anything is read', async () => {
  const { ec2, users, handle } = setup();
  const text = JSON.stringify({ instance_id: ID });
  const none = event('/compute/stop', text);
  const junk = event('/compute/stop', text, { headers: { 'x-timestamp': String(NOW), 'x-signature': '0x1234' } });
  const noTime = event('/compute/stop', text, { headers: { 'x-signature': '0x' + '11'.repeat(65) } });
  const badTime = event('/compute/stop', text, { headers: { 'x-timestamp': 'soon', 'x-signature': '0x' + '11'.repeat(65) } });
  for (const e of [none, junk, noTime, badTime]) assert.equal((await call(handle, e)).status, 401);
  assert.equal(users.asked, 0);
  assert.deepEqual(ec2.calls, []);
});

test('a wallet that is not a user, or has another role, is forbidden', async () => {
  const { ec2, users, handle } = setup();
  const stranger = await call(handle, await signed('/compute/stop', { instance_id: ID }, OTHER));
  assert.equal(stranger.status, 403);
  users.roles.set(OTHER.address.toLowerCase(), 'creator');
  const creator = await call(handle, await signed('/compute/stop', { instance_id: ID }, OTHER));
  assert.equal(creator.status, 403);
  assert.deepEqual(ec2.calls, []);
  // a worker may
  users.roles.set(OTHER.address.toLowerCase(), 'worker');
  assert.equal((await call(handle, await signed('/compute/stop', { instance_id: ID }, OTHER))).status, 200);
});

test('a role found is remembered for a day, and a refusal never is', async () => {
  const { users, clock, handle } = setup();
  const call1 = async () => (await call(handle, await signed('/compute/status', { instance_id: ID }))).status;
  assert.equal(await call1(), 200);
  assert.equal(await call1(), 200);
  assert.equal(users.asked, 1);
  // taken away: still honoured until the day is over
  users.roles.delete(ACCOUNT_0.address.toLowerCase());
  clock.ms += 23 * 3_600_000;
  assert.equal(await call1(), 200);
  assert.equal(users.asked, 1);
  clock.ms += 2 * 3_600_000;
  assert.equal(await call1(), 403);
  assert.equal(users.asked, 2);
  // not remembered: every try asks again, and a grant works at once
  assert.equal(await call1(), 403);
  assert.equal(users.asked, 3);
  users.roles.set(ACCOUNT_0.address.toLowerCase(), 'api');
  assert.equal(await call1(), 200);
});

test('what is remembered for one role is not another address, nor another role', async () => {
  const { users, handle } = setup();
  await call(handle, await signed('/compute/status', { instance_id: ID }));
  // the same address is now a creator in the table, but the day's memory is of `api`
  users.roles.set(ACCOUNT_0.address.toLowerCase(), 'creator');
  assert.equal((await call(handle, await signed('/compute/status', { instance_id: ID }))).status, 200);
  // another wallet gets nothing from it
  assert.equal((await call(handle, await signed('/compute/status', { instance_id: ID }, OTHER))).status, 403);
});

const SPAWN = { ImageId: 'ami-0123456789abcdef0', InstanceType: 'g5.xlarge' };

test('spawn launches one, whitelisting the caller first, and answers while it is pending', async () => {
  const { ec2, handle } = setup();
  const out = await call(handle, await signed('/compute/spawn', {
    input: { ...SPAWN, InstanceMarketOptions: { MarketType: 'spot' } },
    ip: '203.0.113.7',
  }));
  assert.equal(out.status, 200);
  assert.equal(out.body.instance.state, 'pending');
  assert.deepEqual(ec2.calls, ['authorize tcp:203.0.113.7/32,udp:203.0.113.7/32', 'run']);
  assert.deepEqual(ec2.spawned, [{ imageId: SPAWN.ImageId, instanceType: 'g5.xlarge', spot: true }]);
  // and the new one is on the list for the callers to act on
  const list = await call(handle, await signed('/compute/list', ''));
  assert.equal(list.body.instances.length, 2);
});

test('spawn takes nothing a caller could use to run its own code, or run up a bill', async () => {
  const { ec2, handle } = setup();
  const refused = async (input: unknown, ip?: unknown) =>
    (await call(handle, await signed('/compute/spawn', { input, ip }))).status;
  for (const extra of [
    { UserData: 'run my script' },
    { IamInstanceProfile: { Name: 'admin' } },
    { SecurityGroupIds: ['sg-1'] },
    { KeyName: 'k' },
    { MaxCount: 50 },
    { TagSpecifications: [] },
    { InstanceType2: 'x' },
  ]) {
    assert.equal(await refused({ ...SPAWN, ...extra }), 400, JSON.stringify(extra));
  }
  // a type that isn't allowed, a bad ami, nothing to launch from, a market that isn't spot
  assert.equal(await refused({ ...SPAWN, InstanceType: 'p5.48xlarge' }), 400);
  assert.equal(await refused({ ImageId: 'ami-zzz', InstanceType: 'g5.xlarge' }), 400);
  assert.equal(await refused({ InstanceType: 'g5.xlarge' }), 400);
  assert.equal(await refused({ ...SPAWN, InstanceMarketOptions: { MarketType: 'capacity-block' } }), 400);
  assert.equal(await refused({ ...SPAWN, InstanceMarketOptions: { MarketType: 'spot', SpotOptions: {} } }), 400);
  assert.equal(await refused('ami-0123456789abcdef0'), 400);
  assert.equal(await refused(SPAWN, '0.0.0.0/0'), 400);
  assert.deepEqual(ec2.calls, []);
});

test('spawn can take a launch template in place of an image', async () => {
  const { ec2, handle } = setup();
  const input = { LaunchTemplate: { LaunchTemplateId: 'lt-0123456789abcdef0', Version: '$Latest' } };
  assert.equal((await call(handle, await signed('/compute/spawn', { input }))).status, 200);
  assert.deepEqual(ec2.spawned, [{ launchTemplate: { id: 'lt-0123456789abcdef0', version: '$Latest' }, spot: false }]);
  const named = { LaunchTemplate: { LaunchTemplateName: 'x' } };
  assert.equal((await call(handle, await signed('/compute/spawn', { input: named }))).status, 400);
});

test('there is a limit to how many instances exist, and none of the allowed types means no spawning', async () => {
  const { ec2, handle } = setup();
  assert.equal((await call(handle, await signed('/compute/spawn', { input: SPAWN }))).status, 200);
  // two now: the limit
  assert.equal((await call(handle, await signed('/compute/spawn', { input: SPAWN }))).status, 400);
  assert.equal(ec2.spawned.length, 1);
  // a terminated one is no longer counted
  await call(handle, await signed('/compute/terminate', { instance_id: ID }));
  ec2.instances = ec2.instances.map((i) => (i.id === ID ? { ...i, state: 'terminated' } : i));
  assert.equal((await call(handle, await signed('/compute/spawn', { input: SPAWN }))).status, 200);
  const closed = new Compute(new FakeEc2(), null, { securityGroup: 'g', instanceTypes: [], maxInstances: 5 });
  await assert.rejects(closed.spawn(SPAWN, undefined), /no instance type/);
});

test('terminate ends an instance of ours, and only of ours', async () => {
  const { ec2, handle } = setup();
  const out = await call(handle, await signed('/compute/terminate', { instance_id: ID }));
  assert.equal(out.body.instance.state, 'shutting-down');
  assert.equal((await call(handle, await signed('/compute/terminate', { instance_id: 'i-0aaaaaaaaaaaaaaaa' }))).status, 400);
  assert.deepEqual(ec2.calls, [`terminate ${ID}`]);
});

test('an instance points the engine name at itself, and takes it away when it goes', async () => {
  const { dns, handle } = setup();
  // the seeded instance is stopped: not coming up, not running
  const early = await call(handle, await signed('/compute/dns/set', { ip: IP }));
  assert.equal(early.status, 400);
  assert.equal(dns.record, null);
  await call(handle, await signed('/compute/start', { instance_id: ID }));
  const set = await call(handle, await signed('/compute/dns/set', { ip: IP }));
  assert.deepEqual(set.body, { name: 'plap-engine.example.com', ip: IP });
  assert.equal(dns.record, IP);
  // someone else's clear does nothing; its own does
  const other = await call(handle, await signed('/compute/dns/clear', { ip: '203.0.113.1' }));
  assert.deepEqual(other.body, { name: 'plap-engine.example.com', released: false });
  assert.equal(dns.record, IP);
  const clear = await call(handle, await signed('/compute/dns/clear', { ip: IP }));
  assert.equal(clear.body.released, true);
  assert.equal(dns.record, null);
});

test('the name can only be pointed at an address of ours', async () => {
  const { dns, handle } = setup();
  await call(handle, await signed('/compute/start', { instance_id: ID }));
  for (const ip of ['203.0.113.1', '10.0.0.1', '0.0.0.0', '2001:db8::1', 'example.com', '198.51.100.9/32', '', 5, null, undefined]) {
    const out = await call(handle, await signed('/compute/dns/set', { ip }));
    assert.equal(out.status, 400, String(ip));
  }
  assert.equal(dns.record, null);
});

test('a role of api or worker is all it takes to ask, and a stranger is never heard', async () => {
  const { dns, users, handle } = setup();
  await call(handle, await signed('/compute/start', { instance_id: ID }));
  const stranger = await call(handle, await signed('/compute/dns/set', { ip: IP }, OTHER));
  assert.equal(stranger.status, 403);
  users.roles.set(OTHER.address.toLowerCase(), 'worker');
  assert.equal((await call(handle, await signed('/compute/dns/set', { ip: IP }, OTHER))).status, 200);
  assert.equal(dns.record, IP);
});

test('without a hosted zone there are no dns routes', async () => {
  const ec2 = new FakeEc2();
  const compute = new Compute(ec2, null, { securityGroup: 'g', instanceTypes: [], maxInstances: 1 });
  await assert.rejects(compute.dnsSet(IP), /dns is not enabled/);
  await assert.rejects(compute.dnsClear(IP), /dns is not enabled/);
});

test('only POST, only known routes, only json objects', async () => {
  const { handle } = setup();
  const get = event('/compute/list', '', { requestContext: { http: { method: 'GET' } } } as never);
  assert.equal((await call(handle, get)).status, 405);
  assert.equal((await call(handle, await signed('/compute/launch', {}))).status, 404);
  assert.equal((await call(handle, await signed('/compute/stop', '{nope'))).status, 400);
  assert.equal((await call(handle, await signed('/compute/stop', '[1]'))).status, 400);
});

test('a failure inside says nothing of what it was', async () => {
  const { ec2, handle } = setup();
  ec2.start = async () => {
    throw new Error('arn:aws:iam::123456789012:role/secret is not authorized');
  };
  const quiet = console.error;
  console.error = () => {};
  try {
    const out = await call(handle, await signed('/compute/start', { instance_id: ID }));
    assert.equal(out.status, 500);
    assert.deepEqual(out.body, { error: 'internal error' });
  } finally {
    console.error = quiet;
  }
});
