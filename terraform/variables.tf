variable "region" {
  default = "ap-southeast-1"
}

variable "stage" {
  default = "production"
}

variable "service_name" {
  default = "rust-api"
}

variable "memory_size" {
  default = 512
}

variable "log_retention_days" {
  default = 7
}

variable "root_domain" {
  description = "Existing Route53 public hosted zone (e.g. example.com). No default: every domain below comes from terraform.tfvars (gitignored, see terraform.tfvars.example)"
}

variable "frontend_domain" {
  description = "Hostname that serves the Leptos frontend"
}

variable "api_domain" {
  description = "Custom domain for the HTTP API"
}

variable "ws_domain" {
  description = "Custom domain for the websocket"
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
}

variable "ec2_region" {
  description = "Region the GPU instances are launched and controlled in. The control plane itself runs in var.region."
  default     = "us-east-1"
}

variable "ec2_engine_domain" {
  description = "The A record the GPU instance is reached at (ComfyUI, :8188): the control plane points it at an instance of its own when that asks to"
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

variable "model_bucket" {
  description = "Existing S3 bucket holding the ComfyUI model tree (comfyui/...), the worker binary and the billing cache (cost-explorers/...). No default: set it in terraform.tfvars."
  type        = string
}

variable "output_bucket" {
  description = "Existing S3 bucket for generated files (OUTPUT_BUCKET). Objects are written with a public-read ACL. No default: set it in terraform.tfvars."
  type        = string
}

variable "prompts_bucket" {
  description = "Existing S3 bucket with the language models' system prompts under prompts/ (PROMPTS_BUCKET). No default: set it in terraform.tfvars."
  type        = string
}
