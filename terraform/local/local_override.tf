# DynamoDB Local does not support tagging, so the tags of ../dynamodb.tf never stick and
# applying them fails every time. Its global indexes also read back in a way terraform takes
# for a change, which it then tries by deleting an index with no name. So both are ignored
# once a table exists: they are still created with it. To change an index locally, delete the
# table and run `make dynamo-tables` again. Local only: production is unaffected.

resource "aws_dynamodb_table" "translations" {
  lifecycle {
    ignore_changes = [tags, tags_all, global_secondary_index]
  }
}

resource "aws_dynamodb_table" "users" {
  lifecycle {
    ignore_changes = [tags, tags_all, global_secondary_index]
  }
}

resource "aws_dynamodb_table" "hot_reloads" {
  lifecycle {
    ignore_changes = [tags, tags_all, global_secondary_index]
  }
}

resource "aws_dynamodb_table" "agent_commands" {
  lifecycle {
    ignore_changes = [tags, tags_all, global_secondary_index]
  }
}

resource "aws_dynamodb_table" "ws_connections" {
  lifecycle {
    ignore_changes = [tags, tags_all, global_secondary_index]
  }
}

resource "aws_dynamodb_table" "saved_models" {
  lifecycle {
    ignore_changes = [tags, tags_all]
  }
}
