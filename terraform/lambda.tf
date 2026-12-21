locals {
  dist_dir = "${path.module}/../dist"
}

resource "aws_lambda_function" "api" {
  function_name    = "${var.service_name}-${var.stage}-api"
  role             = aws_iam_role.api.arn
  runtime          = "provided.al2023"
  architectures    = ["arm64"]
  handler          = "bootstrap"
  # api gateway gives up at 29 s. Setting up a dash machine logs in to it over ssh (up to 15 s)
  timeout          = 29
  memory_size      = var.memory_size
  filename         = "${local.dist_dir}/api.zip"
  source_code_hash = filebase64sha256("${local.dist_dir}/api.zip")

  environment {
    variables = {
      # api.zip bundles .env.api (not .env.${stage}) — it carries the auth/storage
      # config the other functions don't need. See the `package` target in the Makefile.
      ENV_PATH = ".env.api"
      # where the api pushes websocket messages to (infras/push.rs)
      WS_MANAGEMENT_ENDPOINT = "https://${aws_apigatewayv2_api.ws.id}.execute-api.${var.region}.amazonaws.com/${var.stage}"
    }
  }

  depends_on = [
    aws_iam_role_policy_attachment.api_basic_execution,
    aws_cloudwatch_log_group.api,
  ]
}

resource "aws_lambda_function" "ws" {
  function_name    = "${var.service_name}-${var.stage}-ws"
  role             = aws_iam_role.ws.arn
  runtime          = "provided.al2023"
  architectures    = ["arm64"]
  handler          = "bootstrap"
  timeout          = 10
  memory_size      = var.memory_size
  filename         = "${local.dist_dir}/ws.zip"
  source_code_hash = filebase64sha256("${local.dist_dir}/ws.zip")

  environment {
    variables = {
      # ws.zip bundles .env.ws
      ENV_PATH = ".env.ws"
      # set here rather than in the dotenv file (a real process env var wins over it)
      SENTRY_ENV = "ws"
      # picks the DynamoDB tables
      STAGE = var.stage
    }
  }

  depends_on = [
    aws_iam_role_policy_attachment.ws_basic_execution,
    aws_cloudwatch_log_group.ws,
  ]
}

resource "aws_lambda_function" "cron" {
  function_name    = "${var.service_name}-${var.stage}-cron"
  role             = aws_iam_role.cron.arn
  runtime          = "provided.al2023"
  architectures    = ["arm64"]
  handler          = "bootstrap"
  timeout          = 900
  memory_size      = var.memory_size
  filename         = "${local.dist_dir}/cron.zip"
  source_code_hash = filebase64sha256("${local.dist_dir}/cron.zip")

  environment {
    variables = {
      ENV_PATH   = ".env.${var.stage}"
      SENTRY_ENV = "cron"
    }
  }

  depends_on = [
    aws_iam_role_policy_attachment.cron_basic_execution,
    aws_cloudwatch_log_group.cron,
  ]
}

# crates/reaper: ends the machines of the workers that outlived their lifetime or went quiet.
# One function, one schedule per platform (eventbridge.tf): ec2 at :00 every ten minutes; dash
# (at :05) is not scheduled until it is implemented.
resource "aws_lambda_function" "reaper" {
  function_name = "${var.service_name}-${var.stage}-reaper"
  role          = aws_iam_role.reaper.arn
  runtime       = "provided.al2023"
  architectures = ["arm64"]
  handler       = "bootstrap"
  # the only total the run has: it reads what is left from the lambda context
  # (crates/reaper/src/main.rs), and holds back REAPER_NOTIFY_RESERVE_SECS of it for the report.
  # Longer than a call (REAPER_CALL_TIMEOUT_SECS, 10).
  timeout          = 20
  memory_size      = var.memory_size
  filename         = "${local.dist_dir}/reaper.zip"
  source_code_hash = filebase64sha256("${local.dist_dir}/reaper.zip")

  environment {
    variables = {
      # reaper.zip bundles .env.reaper: everything else (stage, sentry, discord, plap-ec2,
      # dash, timeouts) is in it, not here. See the `package` target in the Makefile.
      ENV_PATH = ".env.reaper"
    }
  }

  depends_on = [
    aws_iam_role_policy_attachment.reaper_basic_execution,
    aws_cloudwatch_log_group.reaper,
  ]
}

# No retry: a run that failed is not repeated, the next schedule is its retry (and what it left
# undone, it finds again). A repeat of a kill that half-worked would only race the next run.
resource "aws_lambda_function_event_invoke_config" "reaper" {
  function_name          = aws_lambda_function.reaper.function_name
  maximum_retry_attempts = 0
}
