import { DynamoDBClient, QueryCommand } from '@aws-sdk/client-dynamodb';
import type { UsersPort } from './authority.ts';

/** `UsersPort` on the users table of plap-api (`<stage>-users`), by its `address` index. */
export class DynamoUsers implements UsersPort {
  private readonly client: DynamoDBClient;
  private readonly table: string;

  constructor(client: DynamoDBClient, table: string) {
    this.client = client;
    this.table = table;
  }

  async roleOf(address: string): Promise<string | null> {
    const out = await this.client.send(
      new QueryCommand({
        TableName: this.table,
        IndexName: 'address',
        KeyConditionExpression: 'address = :address',
        ExpressionAttributeValues: { ':address': { S: address } },
        ProjectionExpression: '#role',
        ExpressionAttributeNames: { '#role': 'role' },
      }),
    );
    const [item] = out.Items ?? [];
    if (!item) return null;
    // a user kept before roles existed has none: a creator
    return item.role?.S ?? 'creator';
  }
}
