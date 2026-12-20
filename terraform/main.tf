terraform {
  required_version = ">= 1.5"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 5.0"
    }
  }

  # The state bucket is not named here (a backend block cannot read variables, and the repo is
  # public): `make tf-init` passes it from the gitignored terraform/backend.hcl, see
  # terraform/backend.hcl.example.
  backend "s3" {
    key     = "terraform/rust-api/terraform.tfstate"
    encrypt = true
  }
}

provider "aws" {
  region = var.region
}

# CloudFront ACM certificates must be created in us-east-1.
provider "aws" {
  alias  = "us_east_1"
  region = "us-east-1"
}

data "aws_caller_identity" "current" {}
