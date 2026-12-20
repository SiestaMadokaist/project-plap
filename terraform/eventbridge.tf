locals {
  cron_schedules = {
    translate_deathflag = {
      schedule    = "cron(30 * * * ? *)"
      description = "Translate deathflag every hour at :30"
      input       = jsonencode({ pathParameters = { proxy = "cron/translate", data = { novel_id = "n4449cj" } } })
    }
    translate_re0 = {
      schedule    = "cron(0 * * * ? *)"
      description = "Translate rezero every hour at :00"
      input       = jsonencode({ pathParameters = { proxy = "cron/translate", data = { novel_id = "n2267be" } } })
    }
  }
}

resource "aws_cloudwatch_event_rule" "cron" {
  for_each            = local.cron_schedules
  name                = "${var.service_name}-${var.stage}-${each.key}"
  description         = each.value.description
  schedule_expression = each.value.schedule
  state               = "ENABLED"
}

resource "aws_cloudwatch_event_target" "cron" {
  for_each  = local.cron_schedules
  rule      = aws_cloudwatch_event_rule.cron[each.key].name
  target_id = "cron-lambda"
  arn       = aws_lambda_function.cron.arn
  input     = each.value.input
}

resource "aws_lambda_permission" "cron" {
  for_each      = local.cron_schedules
  statement_id  = "AllowEventBridgeInvoke-${each.key}"
  action        = "lambda:InvokeFunction"
  function_name = aws_lambda_function.cron.function_name
  principal     = "events.amazonaws.com"
  source_arn    = aws_cloudwatch_event_rule.cron[each.key].arn
}

# crates/reaper: the same function for each platform, five minutes apart (once dash is on), so each
# platform is looked at every ten minutes and the two never run together. `rate()` can't be aligned to the
# clock; `cron()` can.
locals {
  reaper_schedules = {
    ec2 = {
      schedule    = "cron(0/10 * * * ? *)"
      description = "Reap idle or overdue EC2 workers at :00, :10, ..."
      input       = jsonencode({ platform = "ec2" })
    }
    # dash is not implemented yet (its client, platform and the reaper's dash arm are todo!/refused),
    # so it is not scheduled: a run would only fail. Uncomment when `rg 'todo!\("(dash|platforms)'`
    # is empty and the reaper's handler runs it.
    # dash = {
    #   schedule    = "cron(5/10 * * * ? *)"
    #   description = "Reap idle or overdue dash workers at :05, :15, ..."
    #   input       = jsonencode({ platform = "dash" })
    # }
  }
}

resource "aws_cloudwatch_event_rule" "reaper" {
  for_each            = local.reaper_schedules
  name                = "${var.service_name}-${var.stage}-reaper-${each.key}"
  description         = each.value.description
  schedule_expression = each.value.schedule
  state               = "ENABLED"
}

resource "aws_cloudwatch_event_target" "reaper" {
  for_each  = local.reaper_schedules
  rule      = aws_cloudwatch_event_rule.reaper[each.key].name
  target_id = "reaper-lambda"
  arn       = aws_lambda_function.reaper.arn
  input     = each.value.input

  # no retry: see aws_lambda_function_event_invoke_config.reaper
  retry_policy {
    maximum_retry_attempts       = 0
    maximum_event_age_in_seconds = 60
  }
}

resource "aws_lambda_permission" "reaper" {
  for_each      = local.reaper_schedules
  statement_id  = "AllowEventBridgeInvoke-reaper-${each.key}"
  action        = "lambda:InvokeFunction"
  function_name = aws_lambda_function.reaper.function_name
  principal     = "events.amazonaws.com"
  source_arn    = aws_cloudwatch_event_rule.reaper[each.key].arn
}
