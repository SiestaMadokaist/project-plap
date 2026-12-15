variable "region" {
  default = "ap-southeast-1"
}

variable "stage" {
  default = "production"
}

variable "service_name" {
  default = "rust-api"
}

variable "deploy_bucket" {
  default = "serverless.ramadoka.com"
}

variable "memory_size" {
  default = 512
}

variable "log_retention_days" {
  default = 7
}

variable "root_domain" {
  description = "Existing Route53 public hosted zone"
  default     = "ramadoka.com"
}

variable "frontend_domain" {
  description = "Hostname that serves the Leptos frontend"
  default     = "plap.ramadoka.com"
}

variable "api_domain" {
  description = "Custom domain for the HTTP API"
  default     = "plap-api.ramadoka.com"
}

variable "ws_domain" {
  description = "Custom domain for the websocket"
  default     = "plap-ws.ramadoka.com"
}

variable "frontend_bucket_name" {
  description = "S3 bucket for frontend assets (no dots — CloudFront OAC dislikes dotted bucket names)"
  default     = "plap-frontend-production"
}

variable "frontend_price_class" {
  description = "CloudFront price class. PriceClass_All keeps the Jakarta + Singapore edge locations active for lowest latency from Indonesia."
  default     = "PriceClass_All"
}

variable "ec2_domain" {
  description = "Custom domain for the EC2 control plane (nodes/ec2): called by plap-api and the workers, not by browsers"
  default     = "plap-ec2.ramadoka.com"
}

variable "ec2_region" {
  description = "Region the GPU instances are launched and controlled in. The control plane itself runs in var.region."
  default     = "us-east-1"
}

variable "ec2_engine_domain" {
  description = "The A record the GPU instance is reached at (ComfyUI, :8188): the control plane points it at an instance of its own when that asks to"
  default     = "plap-engine.ramadoka.com"
}

variable "ec2_instance_types" {
  description = "The only instance types /compute/spawn may launch (also enforced by IAM). Empty: it can't launch any."
  type        = list(string)
  default     = []
}

variable "ec2_max_instances" {
  description = "How many of its instances may exist at once, so a loop of spawns can't run up a bill"
  type        = number
  default     = 1
}

variable "ec2_instance_profile" {
  description = "Instance profile a spawned instance runs as (created outside this stack). Fixed here: a caller can't choose it."
  default     = "stable-diffusions-ec2"
}

variable "ec2_instance_role" {
  description = "The role in that profile: what the control plane may pass to a spawned instance"
  default     = "stable-diffusions-ec2"
}

variable "ec2_security_group" {
  description = "Name of the security group the control plane keeps the caller's ip whitelisted in"
  default     = "ec2-stable-diffusions"
}
