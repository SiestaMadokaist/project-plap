# ---------------------------------------------------------------------------
# EC2 control plane (nodes/ec2, node + typescript): https://plap-ec2.ramadoka.com/compute/...
#   spawn / list / start / stop / reboot / terminate the GPU instances, and the ip whitelist of their
#   security group. The instances come and go (spot): the ones it may touch are the ones it tagged.
#
# Its own function, role and HTTP api, so that plap-api and the workers call it and not the other
# way round, and so that the rust lambdas hold no EC2 write access of their own for this.
# Callers are users of plap-api with the role `api` or `worker` (plap-api itself, a worker): each request
# is signed with their wallet, and the role is read from the users table (so the function reads it).
# The domain follows api_domain.tf (regional ACM cert, Route53 alias).
# ---------------------------------------------------------------------------

resource "aws_cloudwatch_log_group" "ec2" {
  name              = "/aws/lambda/${var.service_name}-${var.stage}-ec2"
  retention_in_days = var.log_retention_days
}

resource "aws_iam_role" "ec2" {
  name               = "${var.service_name}-${var.stage}-ec2-role"
  assume_role_policy = local.lambda_assume_role_policy
}

resource "aws_iam_role_policy_attachment" "ec2_basic_execution" {
  role       = aws_iam_role.ec2.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
}

locals {
  # every instance the control plane launches has this tag, and it only ever acts on ones that do
  ec2_tag_key = "plap:managed"
  # the instances are in their own region, not the one this function runs in
  ec2_arn = "arn:aws:ec2:${var.ec2_region}:${local.account_id}"
}

resource "aws_iam_role_policy" "ec2" {
  name = "${var.service_name}-${var.stage}-ec2-policy"
  role = aws_iam_role.ec2.id

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = concat(
      [
        {
          # who the signer is: its role, by wallet address (the table's `address` index)
          Sid      = "UsersByAddress"
          Effect   = "Allow"
          Action   = ["dynamodb:Query"]
          Resource = ["arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-users/index/address"]
        },
        {
          # Describe* can't be scoped to a resource (the code filters on the tag)
          Sid      = "Describe"
          Effect   = "Allow"
          Action   = ["ec2:DescribeInstances", "ec2:DescribeSecurityGroups"]
          Resource = ["*"]
        },
        {
          # the ip whitelist: rules of any security group in the account, the one it keeps is
          # chosen by name (var.ec2_security_group) because ids differ per region and rebuild
          Sid      = "Whitelist"
          Effect   = "Allow"
          Action   = ["ec2:AuthorizeSecurityGroupIngress", "ec2:RevokeSecurityGroupIngress"]
          Resource = ["${local.ec2_arn}:security-group/*"]
        },
        {
          # /compute/dns/*: one A record of the zone, and nothing else in it. The condition keys are
          # of the request, so a change to any other name or type, or any other action, is refused.
          Sid      = "EngineRecord"
          Effect   = "Allow"
          Action   = ["route53:ChangeResourceRecordSets"]
          Resource = ["arn:aws:route53:::hostedzone/${data.aws_route53_zone.root.zone_id}"]
          Condition = {
            "ForAllValues:StringEquals" = {
              "route53:ChangeResourceRecordSetsNormalizedRecordNames" = [var.ec2_engine_domain]
              "route53:ChangeResourceRecordSetsRecordTypes"           = ["A"]
              "route53:ChangeResourceRecordSetsActions"               = ["UPSERT", "DELETE"]
            }
          }
        },
        {
          # to read the record before deleting it (it is only deleted if it is still the caller's ip)
          Sid      = "EngineRecordRead"
          Effect   = "Allow"
          Action   = ["route53:ListResourceRecordSets"]
          Resource = ["arn:aws:route53:::hostedzone/${data.aws_route53_zone.root.zone_id}"]
        },
        {
          # whatever the code is told, only an instance with our tag can be touched
          Sid      = "ControlOurInstances"
          Effect   = "Allow"
          Action   = ["ec2:StartInstances", "ec2:StopInstances", "ec2:RebootInstances", "ec2:TerminateInstances"]
          Resource = ["${local.ec2_arn}:instance/*"]
          Condition = {
            StringEquals = { "aws:ResourceTag/${local.ec2_tag_key}" = "true" }
          }
        },
      ],
      # spawning is only there when types are given: with none, the function can't launch at all
      flatten([for _ in range(length(var.ec2_instance_types) > 0 ? 1 : 0) : [
        {
          # the instance itself: only the allowed types, and only if it is tagged as ours on launch
          Sid      = "SpawnInstance"
          Effect   = "Allow"
          Action   = ["ec2:RunInstances"]
          Resource = ["${local.ec2_arn}:instance/*"]
          Condition = {
            StringEquals = {
              "ec2:InstanceType"                    = var.ec2_instance_types
              "aws:RequestTag/${local.ec2_tag_key}" = "true"
            }
          }
        },
        {
          # the things a launch uses
          Sid    = "SpawnUses"
          Effect = "Allow"
          Action = ["ec2:RunInstances"]
          Resource = [
            "arn:aws:ec2:${var.ec2_region}::image/*",
            "${local.ec2_arn}:network-interface/*",
            "${local.ec2_arn}:security-group/*",
            "${local.ec2_arn}:subnet/*",
            "${local.ec2_arn}:volume/*",
            "${local.ec2_arn}:key-pair/*",
            "${local.ec2_arn}:launch-template/*",
          ]
        },
        {
          # the tag is put on at launch: only then
          Sid       = "TagOnLaunch"
          Effect    = "Allow"
          Action    = ["ec2:CreateTags"]
          Resource  = ["${local.ec2_arn}:instance/*"]
          Condition = { StringEquals = { "ec2:CreateAction" = "RunInstances" } }
        },
        {
          # the one profile a spawned instance runs as
          Sid       = "PassTheInstanceRole"
          Effect    = "Allow"
          Action    = ["iam:PassRole"]
          Resource  = ["arn:aws:iam::${local.account_id}:role/${var.ec2_instance_role}"]
          Condition = { StringEquals = { "iam:PassedToService" = "ec2.amazonaws.com" } }
        },
      ]]),
    )
  })
}

resource "aws_lambda_function" "ec2" {
  function_name    = "${var.service_name}-${var.stage}-ec2"
  role             = aws_iam_role.ec2.arn
  runtime          = "nodejs22.x"
  architectures    = ["arm64"]
  handler          = "index.handler"
  timeout          = 15
  memory_size      = 256
  filename         = "${local.dist_dir}/ec2.zip"
  source_code_hash = filebase64sha256("${local.dist_dir}/ec2.zip")

  environment {
    variables = {
      # the whole list: nodes/ec2/src/env.ts
      STAGE                = var.stage
      EC2_REGION           = var.ec2_region
      DNS_NAME             = var.ec2_engine_domain
      HOSTED_ZONE_ID       = data.aws_route53_zone.root.zone_id
      SECURITY_GROUP       = var.ec2_security_group
      TAG_KEY              = local.ec2_tag_key
      IAM_INSTANCE_PROFILE = var.ec2_instance_profile
      INSTANCE_TYPES       = join(",", var.ec2_instance_types)
      MAX_INSTANCES        = tostring(var.ec2_max_instances)
    }
  }

  depends_on = [
    aws_iam_role_policy_attachment.ec2_basic_execution,
    aws_cloudwatch_log_group.ec2,
  ]
}

resource "aws_apigatewayv2_api" "ec2" {
  name          = "${var.service_name}-${var.stage}-ec2"
  protocol_type = "HTTP"
  # no cors: browsers never call it
}

resource "aws_apigatewayv2_integration" "ec2" {
  api_id                 = aws_apigatewayv2_api.ec2.id
  integration_type       = "AWS_PROXY"
  integration_uri        = aws_lambda_function.ec2.invoke_arn
  payload_format_version = "2.0"
}

resource "aws_apigatewayv2_route" "ec2_default" {
  api_id    = aws_apigatewayv2_api.ec2.id
  route_key = "$default"
  target    = "integrations/${aws_apigatewayv2_integration.ec2.id}"
}

resource "aws_apigatewayv2_stage" "ec2" {
  api_id      = aws_apigatewayv2_api.ec2.id
  name        = "$default"
  auto_deploy = true

  # a few calls a minute is all it takes; every call that isn't ours still costs a table read
  default_route_settings {
    throttling_burst_limit = 10
    throttling_rate_limit  = 5
  }
}

resource "aws_lambda_permission" "ec2_http" {
  statement_id  = "AllowHTTPAPIInvoke"
  action        = "lambda:InvokeFunction"
  function_name = aws_lambda_function.ec2.function_name
  principal     = "apigateway.amazonaws.com"
  source_arn    = "${aws_apigatewayv2_api.ec2.execution_arn}/*/*"
}

resource "aws_acm_certificate" "ec2" {
  domain_name       = var.ec2_domain
  validation_method = "DNS"

  lifecycle {
    create_before_destroy = true
  }

  tags = {
    Service = var.service_name
    Stage   = var.stage
  }
}

resource "aws_route53_record" "ec2_cert_validation" {
  for_each = {
    for dvo in aws_acm_certificate.ec2.domain_validation_options : dvo.domain_name => {
      name   = dvo.resource_record_name
      type   = dvo.resource_record_type
      record = dvo.resource_record_value
    }
  }

  zone_id         = data.aws_route53_zone.root.zone_id
  name            = each.value.name
  type            = each.value.type
  records         = [each.value.record]
  ttl             = 60
  allow_overwrite = true
}

resource "aws_acm_certificate_validation" "ec2" {
  certificate_arn         = aws_acm_certificate.ec2.arn
  validation_record_fqdns = [for r in aws_route53_record.ec2_cert_validation : r.fqdn]
}

resource "aws_apigatewayv2_domain_name" "ec2" {
  domain_name = var.ec2_domain

  domain_name_configuration {
    certificate_arn = aws_acm_certificate_validation.ec2.certificate_arn
    endpoint_type   = "REGIONAL"
    security_policy = "TLS_1_2"
  }

  tags = {
    Service = var.service_name
    Stage   = var.stage
  }
}

resource "aws_apigatewayv2_api_mapping" "ec2" {
  api_id      = aws_apigatewayv2_api.ec2.id
  domain_name = aws_apigatewayv2_domain_name.ec2.id
  stage       = aws_apigatewayv2_stage.ec2.id
}

resource "aws_route53_record" "ec2_a" {
  zone_id = data.aws_route53_zone.root.zone_id
  name    = var.ec2_domain
  type    = "A"

  # a retried apply must be able to take over a record an interrupted one already made
  allow_overwrite = true

  alias {
    name                   = aws_apigatewayv2_domain_name.ec2.domain_name_configuration[0].target_domain_name
    zone_id                = aws_apigatewayv2_domain_name.ec2.domain_name_configuration[0].hosted_zone_id
    evaluate_target_health = false
  }
}

resource "aws_route53_record" "ec2_aaaa" {
  zone_id = data.aws_route53_zone.root.zone_id
  name    = var.ec2_domain
  type    = "AAAA"

  # a retried apply must be able to take over a record an interrupted one already made
  allow_overwrite = true

  alias {
    name                   = aws_apigatewayv2_domain_name.ec2.domain_name_configuration[0].target_domain_name
    zone_id                = aws_apigatewayv2_domain_name.ec2.domain_name_configuration[0].hosted_zone_id
    evaluate_target_health = false
  }
}
