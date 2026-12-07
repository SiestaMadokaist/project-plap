# ---------------------------------------------------------------------------
# Custom domain for the websocket: wss://plap-ws.ramadoka.com
#   Route53 (alias A/AAAA) -> API Gateway v2 regional domain -> the ws stage
#
# Mapped at the root, so the url has no /<stage> path. A websocket api can't share the HTTP
# api's domain name, hence its own. The api keeps pushing through the execute-api url
# (WS_MANAGEMENT_ENDPOINT in lambda.tf): it is internal, and what IAM is granted on.
# ---------------------------------------------------------------------------

resource "aws_acm_certificate" "ws" {
  domain_name       = var.ws_domain
  validation_method = "DNS"

  lifecycle {
    create_before_destroy = true
  }

  tags = {
    Service = var.service_name
    Stage   = var.stage
  }
}

resource "aws_route53_record" "ws_cert_validation" {
  for_each = {
    for dvo in aws_acm_certificate.ws.domain_validation_options : dvo.domain_name => {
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

resource "aws_acm_certificate_validation" "ws" {
  certificate_arn         = aws_acm_certificate.ws.arn
  validation_record_fqdns = [for r in aws_route53_record.ws_cert_validation : r.fqdn]
}

resource "aws_apigatewayv2_domain_name" "ws" {
  domain_name = var.ws_domain

  domain_name_configuration {
    certificate_arn = aws_acm_certificate_validation.ws.certificate_arn
    endpoint_type   = "REGIONAL"
    security_policy = "TLS_1_2"
  }

  tags = {
    Service = var.service_name
    Stage   = var.stage
  }
}

resource "aws_apigatewayv2_api_mapping" "ws" {
  api_id      = aws_apigatewayv2_api.ws.id
  domain_name = aws_apigatewayv2_domain_name.ws.id
  stage       = aws_apigatewayv2_stage.ws.id
}

resource "aws_route53_record" "ws_a" {
  zone_id = data.aws_route53_zone.root.zone_id
  name    = var.ws_domain
  type    = "A"

  alias {
    name                   = aws_apigatewayv2_domain_name.ws.domain_name_configuration[0].target_domain_name
    zone_id                = aws_apigatewayv2_domain_name.ws.domain_name_configuration[0].hosted_zone_id
    evaluate_target_health = false
  }
}

resource "aws_route53_record" "ws_aaaa" {
  zone_id = data.aws_route53_zone.root.zone_id
  name    = var.ws_domain
  type    = "AAAA"

  alias {
    name                   = aws_apigatewayv2_domain_name.ws.domain_name_configuration[0].target_domain_name
    zone_id                = aws_apigatewayv2_domain_name.ws.domain_name_configuration[0].hosted_zone_id
    evaluate_target_health = false
  }
}
