locals {
  account_id = data.aws_caller_identity.current.account_id

  lambda_assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "lambda.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })
}

# =========================================================================
# api
# =========================================================================

resource "aws_iam_role" "api" {
  name               = "${var.service_name}-${var.stage}-api-role"
  assume_role_policy = local.lambda_assume_role_policy
}

resource "aws_iam_role_policy_attachment" "api_basic_execution" {
  role       = aws_iam_role.api.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
}

resource "aws_iam_role_policy" "api" {
  name = "${var.service_name}-${var.stage}-api-policy"
  role = aws_iam_role.api.id

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # CPModel::run -> AgentCommandRepository::insert (cp_model.rs) is PutItem-only today, but api is
        # meant to manage the queue directly (reorder priority, delete, push new), not just push - so this
        # grants the full set now even though the reorder/delete routes/usecases aren't wired yet. Query
        # needs the stage-priority GSI resource ARN in addition to the base table ARN.
        Sid    = "AgentCommandsReadWrite"
        Effect = "Allow"
        Action = ["dynamodb:PutItem", "dynamodb:Query", "dynamodb:UpdateItem", "dynamodb:DeleteItem"]
        Resource = [
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-agent_commands",
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-agent_commands/index/stage-priority",
        ]
      },
      {
        # NotifyNewFile (usecases/ws/notify.rs): find a user's connections, drop dead ones,
        # and push to them.
        Sid    = "WsRoomRead"
        Effect = "Allow"
        Action = ["dynamodb:Query", "dynamodb:DeleteItem"]
        Resource = [
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-ws_connections",
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-ws_connections/index/username",
        ]
      },
      {
        Sid      = "WsPush"
        Effect   = "Allow"
        Action   = ["execute-api:ManageConnections"]
        Resource = ["${aws_apigatewayv2_api.ws.execution_arn}/${var.stage}/POST/@connections/*"]
      },
      {
        # DDBUserRepository (user.rs), wired into ApiRepos (bin/api/bootstrap/repo.rs): get/put/delete
        # by `username` on the base table; find/login look up by wallet address via Query on the
        # `address` GSI, so that index ARN is needed alongside the base table.
        Sid    = "UsersReadWrite"
        Effect = "Allow"
        Action = ["dynamodb:GetItem", "dynamodb:PutItem", "dynamodb:UpdateItem", "dynamodb:DeleteItem", "dynamodb:Query"]
        Resource = [
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-users",
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-users/index/address",
        ]
      },
      {
        # DDBWorkerRepository (infras/repos/dynamo/worker.rs): `claim` Scans the table
        # and UpdateItems the slot it takes; `transition` (a spawn confirming or giving up);
        # `get` and `touch_activity` in presign_attributed. The rows are made by hand, so no
        # PutItem and no DeleteItem.
        Sid    = "WorkersReadWrite"
        Effect = "Allow"
        Action = ["dynamodb:GetItem", "dynamodb:Scan", "dynamodb:UpdateItem"]
        Resource = [
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-workers",
        ]
      },
      {
        # DDBSavedModelRepository: list Queries one user; add and delete write one row.
        Sid      = "SavedModelsReadWrite"
        Effect   = "Allow"
        Action   = ["dynamodb:Query", "dynamodb:PutItem", "dynamodb:DeleteItem"]
        Resource = ["arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-saved_models"]
      },
      {
        # GetListModel::run -> storage.ls() on the model bucket (list.rs).
        Sid      = "ModelBucketList"
        Effect   = "Allow"
        Action   = ["s3:ListBucket"]
        Resource = ["arn:aws:s3:::${var.model_bucket}"]
      },
      {
        # PreviewSvc::exec -> storage.read() (get_object) for the .civitai.json, and
        # storage.presigned_get() for the preview image — both need GetObject on the
        # objects, a separate grant from ListBucket above.
        # DeleteSvc::run -> storage.delete() (models/delete.rs) on model_storage removes
        # entries the frontend selects from the browsed comfyui/ tree, so DeleteObject
        # is scoped the same way as the GetObject read above.
        Sid      = "ModelBucketObjectReadDelete"
        Effect   = "Allow"
        Action   = ["s3:GetObject", "s3:DeleteObject"]
        Resource = ["arn:aws:s3:::${var.model_bucket}/comfyui/*"]
      },
      {
        # S3SshKeys::key (infras/ssh_keys.rs) -> storage.read() of worker/sshkey/<provider>: the private
        # keys InitWorkerSvc logs in to a rented machine with. WORKER_BUCKET is the model bucket, WORKER_ROOTDIR
        # is `worker/` and NOT under comfyui/, so none of the grants above (nor the model endpoints that
        # read or presign a path under MODEL_ROOTDIR) reach it. Read only: the owner puts the keys there
        # with the aws cli, and the api never writes, lists or deletes one.
        Sid      = "SshKeyRead"
        Effect   = "Allow"
        Action   = ["s3:GetObject"]
        Resource = ["arn:aws:s3:::${var.model_bucket}/worker/sshkey/*"]
      },
      {
        # S3RecipeRepository (infras/repos/multi/recipe.rs): a user's Ollama recipes. RECIPE_BUCKET is the
        # model bucket for now, RECIPE_ROOTDIR is `recipes/`, outside comfyui/. Change this with either.
        # Listing is ModelBucketList's; these three are read, write and delete.
        Sid      = "RecipeObjects"
        Effect   = "Allow"
        Action   = ["s3:GetObject", "s3:PutObject", "s3:DeleteObject"]
        Resource = ["arn:aws:s3:::${var.model_bucket}/recipes/*"]
      },
      {
        # var.output_bucket = OUTPUT_BUCKET (ApiClients, output_storage), objects written with PublicRead ACL.
        # DeleteObject: DeleteSvc::run -> storage.delete() (models/delete.rs) also has to clear generated
        # artifacts out of the output bucket.
        Sid    = "OutputBucketReadWrite"
        Effect = "Allow"
        Action = ["s3:GetObject", "s3:PutObject", "s3:PutObjectAcl", "s3:DeleteObject", "s3:ListBucket"]
        Resource = [
          "arn:aws:s3:::${var.output_bucket}",
          "arn:aws:s3:::${var.output_bucket}/*",
        ]
      },
      {
        # BillSvc (usecases/billing/bill.rs): the account's costs for the owner's dashboard.
        # Cost Explorer has no resource-level permissions, hence "*"; every call is charged, which is
        # why the usecase keeps the answer a day (cost-ec2.json) and only asks again when it is old.
        Sid      = "CostExplorerRead"
        Effect   = "Allow"
        Action   = ["ce:GetCostAndUsage"]
        Resource = ["*"]
      },
      {
        # S3BillingCache: BILLING_BUCKET / BILLING_ROOTDIR, i.e. s3://<var.model_bucket>/cost-explorers/.
        # Get/Put on that folder only. No ListBucket here (the cache reads one exact key); if the
        # impl lists to see whether the file is there, widen this to the prefix, nothing more.
        Sid      = "BillingCacheReadWrite"
        Effect   = "Allow"
        Action   = ["s3:GetObject", "s3:PutObject"]
        Resource = ["arn:aws:s3:::${var.model_bucket}/cost-explorers/*"]
      },
      {
        # LaunchCompute/ManageCompute/ListCompute (hq/controls/*.rs), wired into
        # HQInstanceLaunch/HQInstanceControl/HQInstanceList in bin/api/routes/authorized.rs.
        # Spot actions kept from an earlier "in case I can spawn spot instance" pass - RunInstances
        # alone (with InstanceMarketOptions, see EC2::launch's `spot` param) is enough for spot-at-launch;
        # the RequestSpotInstances family is only needed for the older standalone Spot Request workflow.
        # Keep both until you pick one.
        Sid    = "ComputeControl"
        Effect = "Allow"
        Action = [
          "ec2:DescribeInstances",
          "ec2:StartInstances",
          "ec2:StopInstances",
          "ec2:TerminateInstances",
          "ec2:RebootInstances",
          "ec2:RunInstances",
          "ec2:CreateTags",
          "ec2:RequestSpotInstances",
          "ec2:CancelSpotInstanceRequests",
          "ec2:DescribeSpotInstanceRequests",
          "ec2:DescribeSpotPriceHistory",
        ]
        Resource = ["*"]
      },
      {
        # Pairs with ComputeControl above - RunInstances launches with whichever instance
        # profile is attached to the (hand-managed, not in this terraform config) launch
        # template LaunchConfig.template_id points at. Today that's the pre-existing
        # `stable-diffusions-ec2` role (created 2023, outside terraform); `diffusion_agent`
        # is this project's own not-yet-attached replacement (see its resource block below -
        # "Attach this profile to it manually until that's automated"). Grant both so launch
        # keeps working through that migration; drop `stable-diffusions-ec2` once the launch
        # template is switched to the `diffusion_agent` profile.
        Sid    = "PassRoleForSpotLaunch"
        Effect = "Allow"
        Action = ["iam:PassRole"]
        Resource = [
          aws_iam_role.diffusion_agent.arn,
          "arn:aws:iam::${local.account_id}:role/stable-diffusions-ec2",
        ]
      },
      {
        # LaunchCompute::exec -> HotReloadRepository::launch_config (hotreload.rs), GetItem by the
        # caller's own (username, "launch") key - never Query. This was missing even though
        # LaunchCompute has called it since it was wired in; only the cron role had HotReloadRead*
        # (for the not-yet-built launch/config endpoints note below), not api - surfaced as
        # DynamoDB AccessDeniedException on every launch attempt.
        Sid      = "HotReloadRead"
        Effect   = "Allow"
        Action   = ["dynamodb:GetItem"]
        Resource = ["arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-hot_reloads"]
      },
    ]
  })
}

# =========================================================================
# ws
# =========================================================================

resource "aws_iam_role" "ws" {
  name               = "${var.service_name}-${var.stage}-ws-role"
  assume_role_policy = local.lambda_assume_role_policy
}

resource "aws_iam_role_policy_attachment" "ws_basic_execution" {
  role       = aws_iam_role.ws.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
}

resource "aws_iam_role_policy" "ws" {
  name = "${var.service_name}-${var.stage}-ws-policy"
  role = aws_iam_role.ws.id

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # ConnectSvc / DisconnectSvc (usecases/ws). The ws lambda only joins and removes; pushing
        # is the api's.
        Sid      = "WsConnectionsWrite"
        Effect   = "Allow"
        Action   = ["dynamodb:PutItem", "dynamodb:DeleteItem"]
        Resource = ["arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-ws_connections"]
      },
    ]
  })
}

# =========================================================================
# cron
# =========================================================================

resource "aws_iam_role" "cron" {
  name               = "${var.service_name}-${var.stage}-cron-role"
  assume_role_policy = local.lambda_assume_role_policy
}

resource "aws_iam_role_policy_attachment" "cron_basic_execution" {
  role       = aws_iam_role.cron.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
}

resource "aws_iam_role_policy" "cron" {
  name = "${var.service_name}-${var.stage}-cron-policy"
  role = aws_iam_role.cron.id

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # translations/run.rs, translations/init.rs -> TranslationRepository (translation.rs: put_item, query
        # against the base table only, no index_name() call, so no GSI/LSI resource ARN needed).
        Sid      = "TranslationsWrite"
        Effect   = "Allow"
        Action   = ["dynamodb:PutItem", "dynamodb:Query"]
        Resource = ["arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-translations"]
      },
      {
        # translations/run.rs -> output_storage.write() (run.rs:114). TL_BUCKET in .env.production.
        Sid      = "TranslationOutputWrite"
        Effect   = "Allow"
        Action   = ["s3:PutObject", "s3:PutObjectAcl"]
        Resource = ["arn:aws:s3:::stardust-frontiers/project-translation/*"]
      },
      {
        # HotReloadRepository::launch_config + set (infras/repos/dynamo/hotreload.rs), for
        # the not-yet-built launch/config endpoints. GetItem/PutItem only, keyed by the
        # full (username, context) primary key - never Query.
        Sid      = "HotReloadReadWrite"
        Effect   = "Allow"
        Action   = ["dynamodb:GetItem", "dynamodb:PutItem"]
        Resource = ["arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-hot_reloads"]
      },
      {
        Sid      = "OutputBucketWrite"
        Effect   = "Allow"
        Action   = ["s3:PutObject", "s3:PutObjectAcl"]
        Resource = ["arn:aws:s3:::${var.output_bucket}/*"]
      },
    ]
  })
}

# =========================================================================
# reaper
# =========================================================================

resource "aws_iam_role" "reaper" {
  name               = "${var.service_name}-${var.stage}-reaper-role"
  assume_role_policy = local.lambda_assume_role_policy
}

resource "aws_iam_role_policy_attachment" "reaper_basic_execution" {
  role       = aws_iam_role.reaper.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
}

resource "aws_iam_role_policy" "reaper" {
  name = "${var.service_name}-${var.stage}-reaper-policy"
  role = aws_iam_role.reaper.id

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # DDBWorkerRepository (infras/repos/dynamo/worker.rs): `list` is a Scan, and `transition` an UpdateItem (the reaper sets slots right). No
        # claim, no touch: those are the api's. It reaches EC2 through plap-ec2 over HTTP, signed
        # as an `api` user, so it has no ec2:* here, and dash has no AWS at all.
        Sid    = "WorkersReadHeal"
        Effect = "Allow"
        Action = ["dynamodb:Scan", "dynamodb:UpdateItem"]
        Resource = [
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-workers",
        ]
      },
    ]
  })
}

# =========================================================================
# diffusion-agent (EC2 instance profile - not a Lambda role)
# =========================================================================

resource "aws_iam_role" "diffusion_agent" {
  name = "${var.service_name}-${var.stage}-diffusion-agent-role"

  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "ec2.amazonaws.com" }
      Action    = "sts:AssumeRole"
    }]
  })
}

# NOTE: no aws_instance/launch_template resource exists in this terraform config yet - the box itself is
# still managed by hand (see `make deploy-bin`). Attach this profile to it manually until that's automated.
resource "aws_iam_instance_profile" "diffusion_agent" {
  name = "${var.service_name}-${var.stage}-diffusion-agent-profile"
  role = aws_iam_role.diffusion_agent.name
}

resource "aws_iam_role_policy" "diffusion_agent" {
  name = "${var.service_name}-${var.stage}-diffusion-agent-policy"
  role = aws_iam_role.diffusion_agent.id

  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        # CommandQ::on_interval (query, via the stage-priority GSI) + CommandHandler::record_progress
        # (set_progress: get() [base-table query] + put_item on the failed/done paths, update_item on the
        # in-progress path). agent_command.rs.
        Sid    = "AgentCommandsReadWrite"
        Effect = "Allow"
        Action = ["dynamodb:Query", "dynamodb:PutItem", "dynamodb:UpdateItem"]
        Resource = [
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-agent_commands",
          "arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-agent_commands/index/stage-priority",
        ]
      },
      {
        # IdleTerminator::optimization -> HotReloadRepository::bill_optimization
        # (trigger/idle_terminator.rs), keyed by the box's own Username tag. GetItem
        # only - one (username, "bill") item by its full key, never Query.
        Sid      = "HotReloadRead"
        Effect   = "Allow"
        Action   = ["dynamodb:GetItem"]
        Resource = ["arn:aws:dynamodb:${var.region}:${local.account_id}:table/${var.stage}-hot_reloads"]
      },
      {
        # EC2DiffusionClients::new - model_storage (bootstrap/client.rs). MODEL_BUCKET in .env.diffusion.
        Sid      = "ModelBucketList"
        Effect   = "Allow"
        Action   = ["s3:ListBucket"]
        Resource = ["arn:aws:s3:::${var.model_bucket}"]
      },
      {
        Sid      = "ModelBucketObjectReadWrite"
        Effect   = "Allow"
        Action   = ["s3:GetObject", "s3:PutObject"]
        Resource = ["arn:aws:s3:::${var.model_bucket}/*"]
      },
      {
        # EC2DiffusionClients::new - output_storage, PublicRead ACL. OUTPUT_BUCKET in .env.diffusion.
        Sid      = "OutputBucketWrite"
        Effect   = "Allow"
        Action   = ["s3:PutObject", "s3:PutObjectAcl"]
        Resource = ["arn:aws:s3:::${var.output_bucket}/*"]
      },
      {
        # ComputeEngine::{stop,terminate,reboot}, called via IdleTerminator -> ManageCompute
        # (trigger/idle_terminator.rs) when the box has sat idle past its bill-optimization
        # tolerance. No ec2:StartInstances here on purpose - a stopped instance can't call
        # StartInstances on itself; that's the api role's job (see ComputeControl above),
        # triggered externally.
        # DescribeTags: EC2Agent::username (infras/compute_agent/ec2.rs) reads its own
        # `Username` tag back at boot - the tag EC2::launch stamps on RunInstances - so
        # IdleTerminator knows which HotReloadRepository record to read.
        # NOTE on "handle if own self is spot instances": that's an IMDS concern, not an IAM one - spot
        # interruption notices come from http://169.254.169.254/latest/meta-data/spot/instance-action,
        # same unauthenticated metadata endpoint EC2Agent already polls for ip()/instance_id()/region() in
        # infras/compute_agent/ec2.rs. No extra IAM action covers "detect my own spot termination"; added
        # none here. If you instead want the agent to check its own state via the EC2 API rather than IMDS,
        # DescribeInstances (below) already covers that.
        Sid    = "SelfComputeControl"
        Effect = "Allow"
        Action = [
          "ec2:DescribeInstances",
          "ec2:DescribeTags",
          "ec2:StopInstances",
          "ec2:TerminateInstances",
          "ec2:RebootInstances",
        ]
        Resource = ["*"]
      },
    ]
  })
}
