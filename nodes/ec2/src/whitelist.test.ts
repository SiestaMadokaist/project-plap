import assert from 'node:assert/strict';
import { test } from 'node:test';
import { BadRequest, cidrOf, plan } from './whitelist.ts';

test('an address becomes its own one-address range', () => {
  assert.equal(cidrOf('203.0.113.7'), '203.0.113.7/32');
  assert.equal(cidrOf('2001:db8::1'), '2001:db8::1/128');
});

test('nothing but a single address is a whitelist entry', () => {
  for (const bad of ['', '0.0.0.0/0', '10.0.0.0/8', 'example.com', '1.2.3', '1.2.3.4 ', '::/0']) {
    assert.throws(() => cidrOf(bad), BadRequest, bad);
  }
});

test('a new address gets tcp and udp, and the old one of its family goes', () => {
  const managed = [
    { protocol: 'tcp' as const, cidr: '198.51.100.1/32' },
    { protocol: 'udp' as const, cidr: '198.51.100.1/32' },
  ];
  const { revoke, authorize } = plan(managed, '203.0.113.7');
  assert.deepEqual(revoke, managed);
  assert.deepEqual(authorize, [
    { protocol: 'tcp', cidr: '203.0.113.7/32' },
    { protocol: 'udp', cidr: '203.0.113.7/32' },
  ]);
});

test('the address that is already open changes nothing, and only the missing protocol is added', () => {
  const both = [
    { protocol: 'tcp' as const, cidr: '203.0.113.7/32' },
    { protocol: 'udp' as const, cidr: '203.0.113.7/32' },
  ];
  assert.deepEqual(plan(both, '203.0.113.7'), { revoke: [], authorize: [] });
  const half = plan(both.slice(0, 1), '203.0.113.7');
  assert.deepEqual(half, { revoke: [], authorize: [{ protocol: 'udp', cidr: '203.0.113.7/32' }] });
});

test('an ipv6 address leaves the ipv4 one alone, and the other way round', () => {
  const v4 = [{ protocol: 'tcp' as const, cidr: '198.51.100.1/32' }];
  assert.deepEqual(plan(v4, '2001:db8::1').revoke, []);
  const v6 = [{ protocol: 'tcp' as const, cidr: '2001:db8::1/128' }];
  assert.deepEqual(plan(v6, '203.0.113.7').revoke, []);
});
