import { EC2Client } from '@aws-sdk/client-ec2';
import type { APIGatewayProxyEventV2, APIGatewayProxyResultV2 } from 'aws-lambda';
import { DynamoDBClient } from '@aws-sdk/client-dynamodb';
import * as Sentry from '@sentry/aws-serverless';
import { Authority } from './authority.ts';
import { Compute } from './compute.ts';
import { Route53Client } from '@aws-sdk/client-route-53';
import { Route53Dns } from './dns.ts';
import { SdkEc2 } from './ec2.ts';
import { ENV } from './env.ts';
import { signer } from './signed.ts';
import { DynamoUsers } from './users.ts';
import { BadRequest } from './whitelist.ts';

/**
 * The control plane of the GPU instance. Like plap-api, every route is a POST with a JSON body.
 * The caller is a user of plap-api with the role `api` or `worker` (plap-api itself, a worker),
 * and proves it on every request by signing it with its wallet: see `signedMessage`. There is no
 * session: the address that signed is looked up in the users table, and remembered for a day.
 *
 *   /compute/list                         -> { instances }   our instances, not gone: the ids to act on
 *   /compute/status    { instance_id }    -> { instance }
 *   /compute/spawn     { input, ip? }     -> { instance }    a new one, `pending`; see `parseSpawn`
 *   /compute/start     { instance_id, ip? } -> { instance }  (ip: whitelisted first; not for spot)
 *   /compute/stop      { instance_id }    -> { instance }    (not for spot)
 *   /compute/reboot    { instance_id }    -> { instance }
 *   /compute/terminate { instance_id }    -> { instance }
 *   /compute/whitelist { ip }             -> {}
 *   /compute/dns/set   { ip }             -> { name, ip }   points plap-engine at one of our instances
 *   /compute/dns/clear { ip }             -> { name, released }  takes it away, if it still is that ip
 *
 * An instance is named by what `list` or `spawn` gave: one that isn't ours (it has no tag of ours)
 * is refused as unknown.
 */
export function makeHandler(compute: Compute, authority: Authority, now: () => number) {
  return async (event: APIGatewayProxyEventV2): Promise<APIGatewayProxyResultV2> => {
    const reply = (statusCode: number, body: unknown): APIGatewayProxyResultV2 => ({
      statusCode,
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    });
    try {
      if (event.requestContext.http.method !== 'POST') {
        return reply(405, { error: 'POST only' });
      }
      const text = bodyText(event);
      const address = signer(
        {
          method: event.requestContext.http.method,
          path: event.rawPath,
          body: text,
          timestamp: event.headers['x-timestamp'],
          signature: event.headers['x-signature'],
        },
        now() / 1000,
      );
      if (address === null) return reply(401, { error: 'unauthorized' });
      if ((await authority.roleOf(address)) === null) return reply(403, { error: 'forbidden' });
      const body = parse(text);
      switch (event.rawPath) {
        case '/compute/list':
          return reply(200, { instances: await compute.list() });
        case '/compute/status':
          return reply(200, { instance: await compute.status(body.instance_id) });
        case '/compute/spawn':
          return reply(200, { instance: await compute.spawn(body.input, body.ip) });
        case '/compute/start':
          return reply(200, { instance: await compute.start(body.instance_id, body.ip) });
        case '/compute/stop':
          return reply(200, { instance: await compute.stop(body.instance_id) });
        case '/compute/reboot':
          return reply(200, { instance: await compute.reboot(body.instance_id) });
        case '/compute/terminate':
          return reply(200, { instance: await compute.terminate(body.instance_id) });
        case '/compute/whitelist':
          await compute.whitelist(body.ip);
          return reply(200, {});
        case '/compute/dns/set':
          return reply(200, await compute.dnsSet(body.ip));
        case '/compute/dns/clear':
          return reply(200, await compute.dnsClear(body.ip));
        default:
          return reply(404, { error: 'not found' });
      }
    } catch (err) {
      if (err instanceof BadRequest) return reply(400, { error: err.message });
      // what EC2 said stays in the logs: it can name accounts, groups and rules
      console.error(err);
      // caught here, so the wrapper around the handler never sees it
      Sentry.captureException(err);
      return reply(500, { error: 'internal error' });
    }
  };
}

/** the body as it was sent: what was signed */
function bodyText(event: APIGatewayProxyEventV2): string {
  if (!event.body) return '';
  return event.isBase64Encoded ? Buffer.from(event.body, 'base64').toString() : event.body;
}

function parse(text: string): Record<string, unknown> {
  if (text === '') return {};
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw new BadRequest('the body is not json');
  }
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new BadRequest('the body must be an object');
  }
  return value as Record<string, unknown>;
}

function fromEnv() {
  // the instances are in EC2_REGION; the users table is in the region this Lambda runs in
  const ec2 = new SdkEc2(new EC2Client({ region: ENV.EC2_REGION }), {
    tagKey: ENV.TAG_KEY,
    tagValue: 'true',
    instanceProfile: ENV.IAM_INSTANCE_PROFILE,
  });
  // the zone is global: its client doesn't need EC2_REGION
  const dns = ENV.HOSTED_ZONE_ID ? new Route53Dns(new Route53Client({}), ENV.HOSTED_ZONE_ID, ENV.DNS_NAME) : null;
  const compute = new Compute(ec2, dns, {
    securityGroup: ENV.SECURITY_GROUP,
    instanceTypes: ENV.INSTANCE_TYPES,
    maxInstances: ENV.MAX_INSTANCES,
  });
  const users = new DynamoUsers(new DynamoDBClient({}), `${ENV.STAGE}-users`);
  return makeHandler(compute, new Authority(users, Date.now), Date.now);
}

// errors only: no tracing. Without a DSN it reports nothing.
Sentry.init({ dsn: ENV.SENTRY_DSN, environment: ENV.SENTRY_ENV, tracesSampleRate: 0 });

// the wrapper sends what was captured before lambda freezes the process
export const handler = Sentry.wrapHandler(fromEnv());
