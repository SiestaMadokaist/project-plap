import {
  ChangeResourceRecordSetsCommand,
  ListResourceRecordSetsCommand,
  type Route53Client,
} from '@aws-sdk/client-route-53';
import type { Dns } from './ports.ts';

/** short, so a new instance is reached soon after it points the name at itself */
const TTL_SECONDS = 60;

/** `Dns` on Route53: one A record of one hosted zone. */
export class Route53Dns implements Dns {
  readonly name: string;
  private readonly client: Route53Client;
  private readonly zoneId: string;

  constructor(client: Route53Client, zoneId: string, name: string) {
    this.client = client;
    this.zoneId = zoneId;
    this.name = name;
  }

  async point(ip: string): Promise<void> {
    await this.client.send(
      new ChangeResourceRecordSetsCommand({
        HostedZoneId: this.zoneId,
        ChangeBatch: {
          Changes: [
            {
              Action: 'UPSERT',
              ResourceRecordSet: {
                Name: this.name,
                Type: 'A',
                TTL: TTL_SECONDS,
                ResourceRecords: [{ Value: ip }],
              },
            },
          ],
        },
      }),
    );
  }

  async release(ip: string): Promise<boolean> {
    const out = await this.client.send(
      new ListResourceRecordSetsCommand({
        HostedZoneId: this.zoneId,
        StartRecordName: this.name,
        StartRecordType: 'A',
        MaxItems: 1,
      }),
    );
    const [record] = out.ResourceRecordSets ?? [];
    const found = record?.Name?.replace(/\.$/, '') === this.name && record.Type === 'A';
    const values = record?.ResourceRecords?.map((r) => r.Value) ?? [];
    // a delete has to give the record exactly as it is; if it is not this ip's, it is not ours to remove
    if (!found || !record || values.length !== 1 || values[0] !== ip) return false;
    await this.client.send(
      new ChangeResourceRecordSetsCommand({
        HostedZoneId: this.zoneId,
        ChangeBatch: {
          Changes: [
            {
              Action: 'DELETE',
              ResourceRecordSet: {
                Name: record.Name ?? this.name,
                Type: 'A',
                TTL: record.TTL ?? TTL_SECONDS,
                ResourceRecords: [{ Value: ip }],
              },
            },
          ],
        },
      }),
    );
    return true;
  }
}
