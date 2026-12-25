STAGE     ?= production
FUNCTIONS := api ws cron reaper
DIST_DIR  := dist
# every dotenv lives here (gitignored)
ENV_DIR   := $(CURDIR)/envs

TF_VARS := -var="stage=$(STAGE)"

# Pulled from terraform outputs (empty until the stack is applied).
FRONTEND_BUCKET          = $(shell cd terraform && terraform output -raw frontend_bucket 2>/dev/null)
FRONTEND_DISTRIBUTION_ID = $(shell cd terraform && terraform output -raw frontend_distribution_id 2>/dev/null)
API_URL                  = $(shell cd terraform && terraform output -raw api_url 2>/dev/null)

.PHONY: all fullcheck ci-build ci-lint ci-test ci-typos ci-frontend verify check lint fmt test typos build package plan deploy trusted-deploy run api-run api-watch \
        api-invoke ws-invoke cron-invoke tf-init clean \
        external-build api-build api-sanity api-package api-deploy ws-build ws-package ws-deploy \
        ec2-test ec2-build ec2-package ec2-deploy trusted-watch trusted-build reaper-build reaper-package reaper-deploy frontend-serve frontend-build frontend-deploy \
        coverage coverage-summary coverage-lcov dynamo dynamo-tables pm2 pm2-stop \
        pm2build local-build api-start trusted-start frontend-start

all: verify build

# --- code quality ---

verify: check lint test typos

check:
	cargo check -p backend

lint:
	cargo clippy -p backend --features datatransfer

fix:
	cargo fix -p backend --allow-dirty --allow-staged --features datatransfer

fmt:
	cargo fmt

test:
	cargo test -p backend --features="datatransfer"

typos:
	typos

# What a PR to main runs: one `ci-<job>` per job of .github/workflows/ci.yml, same commands.
# Keep the two in step. All jobs run even if one fails, like on GitHub.
CI_JOBS := build lint test typos frontend

ci-build:
	cargo check --all-targets

ci-lint:
	cargo clippy --workspace --all-targets --features backend/datatransfer

# frontend is wasm-only: ci-frontend checks it
ci-test:
	cargo test --workspace --exclude frontend --features backend/datatransfer

ci-typos:
	typos

ci-frontend:
	cargo check -p frontend --target wasm32-unknown-unknown

fullcheck:
	@failed=""; \
	for job in $(CI_JOBS); do \
		echo "=== $$job"; \
		$(MAKE) --no-print-directory ci-$$job || failed="$$failed $$job"; \
	done; \
	echo "=== fullcheck"; \
	for job in $(CI_JOBS); do \
		case " $$failed " in *" $$job "*) echo "  FAIL $$job" ;; *) echo "  ok   $$job" ;; esac; \
	done; \
	untracked=$$(git ls-files --others --exclude-standard); \
	if [ -n "$$untracked" ]; then \
		echo "note: untracked files are used here but GitHub won't have them until committed:"; \
		echo "$$untracked" | sed 's/^/    /'; \
	fi; \
	test -z "$$failed"

# frontend is wasm-only (won't build for the host target). --ignore-run-fail still
# emits the report while the pkg/domain fixture tests are red.
COV := --workspace --exclude frontend --features datatransfer --ignore-run-fail

coverage:
	cargo llvm-cov $(COV) --html

coverage-summary:
	cargo llvm-cov $(COV)

coverage-lcov:
	cargo llvm-cov $(COV) --lcov --output-path lcov.info

# --- build & package ---
# Requires: cargo-lambda (cargo install cargo-lambda)

# extra cargo flags for the lambda builds
FEATURES ?=
build:
	cargo lambda build -p backend --release --arm64 $(FEATURES) --bin api --bin ws --bin cron
	cargo lambda build -p reaper --release --arm64 $(FEATURES)

# Each function ships its own dotenv at the zip root, loaded via ENV_PATH (see lambda.tf).
# api needs the auth/storage vars in envs/.env.api, ws runs on envs/.env.ws, cron on envs/.env.production,
# reaper on envs/.env.reaper.
# api-sanity first: a wrong api env stops every route that packages (deploy, plan), not only api-deploy
package: api-sanity build ec2-package
	mkdir -p $(DIST_DIR)
	@for fn in $(FUNCTIONS); do \
		case $$fn in api) env=$(ENV_DIR)/.env.api ;; ws) env=$(ENV_DIR)/.env.ws ;; reaper) env=$(ENV_DIR)/.env.reaper ;; *) env=$(ENV_DIR)/.env.production ;; esac; \
		echo "unzipped size $$fn: $$(du -h target/lambda/$$fn/bootstrap | cut -f1) ($$env)"; \
		rm -f $(DIST_DIR)/$$fn.zip; \
		zip -j $(DIST_DIR)/$$fn.zip target/lambda/$$fn/bootstrap $$env; \
	done

# --- deploy just the api function (skips ws/cron, still WIP) ---

api-build:
	cargo lambda build -p backend --release --arm64 $(FEATURES) --bin api

# Reads the api's env the way the api does and stops, before anything is built for the lambda or
# zipped: a wrong value (BILLING_REGION not us-east-1, a tax that isn't a number) stops the deploy
# here and not at the first request. A host build: the arm64 lambda binary can't run on this machine.
api-sanity:
	SANITY_RUN=true ENV_PATH=$(ENV_DIR)/.env.api cargo run -p backend --bin api

api-package: api-sanity api-build
	mkdir -p $(DIST_DIR)
	@echo "unzipped size api: $$(du -h target/lambda/api/bootstrap | cut -f1)"
	rm -f $(DIST_DIR)/api.zip
	zip -j $(DIST_DIR)/api.zip target/lambda/api/bootstrap $(ENV_DIR)/.env.api

# for now deprecated because the migration from direct aws lambda logic to axum-server
# reaper-package too: terraform reads every lambda's zip (filebase64sha256) even for a -target apply,
# so a missing dist/reaper.zip fails this one.
api-deploy: api-package reaper-package
	cd terraform && terraform apply -target=aws_lambda_function.api -auto-approve $(TF_VARS)

# --- deploy the GPU box's worker: build it and put it where the box downloads it from at boot ---
# A running box doesn't see it: copy it there again and `pm2 restart worker-trusted`.
# A native build, not a cross build: it needs an x86_64 machine, and the box's glibc must be at
# least this machine's (built on Ubuntu 24.04, it won't start on 22.04).
# MODEL_BUCKET is the same bucket as terraform's model_bucket; no default (the repo is public):
# `make trusted-deploy MODEL_BUCKET=...`, or export it in your shell.
MODEL_BUCKET ?=
TRUSTED_S3 ?= s3://$(MODEL_BUCKET)/comfyui/setup/worker-trusted
# the box's env file (it holds the wallet key: the bucket stays private)
TRUSTED_ENV ?= $(ENV_DIR)/.env.trusted.remote
TRUSTED_ENV_S3 ?= s3://$(MODEL_BUCKET)/comfyui/setup/worker-trusted.env

trusted-build:
	cargo build --release --config 'profile.release.strip=true' -p backend --features datatransfer --bin worker-trusted

trusted-deploy: trusted-build
	@test -n "$(strip $(MODEL_BUCKET))" || { echo "MODEL_BUCKET is not set: make trusted-deploy MODEL_BUCKET=<bucket>"; exit 1; }
	aws s3 cp target/release/worker-trusted $(TRUSTED_S3)
	aws s3 cp $(TRUSTED_ENV) $(TRUSTED_ENV_S3)

# --- deploy the websocket: its function, table, domain, and both roles' access to them ---
# The api needs `make api-deploy` too: that is what gives it the code that pushes, and
# WS_MANAGEMENT_ENDPOINT.

ws-build:
	cargo lambda build -p backend --release --arm64 $(FEATURES) --bin ws

# ws reads envs/.env.ws (see lambda.tf); it needs the api's AUTH_SECRET in there
ws-package: ws-build
	mkdir -p $(DIST_DIR)
	@echo "unzipped size ws: $$(du -h target/lambda/ws/bootstrap | cut -f1)"
	rm -f $(DIST_DIR)/ws.zip
	zip -j $(DIST_DIR)/ws.zip target/lambda/ws/bootstrap $(ENV_DIR)/.env.ws

# no -auto-approve: it changes IAM and tables, so read the plan first
ws-deploy: ws-package
	cd terraform && terraform apply $(TF_VARS) \
		-target=aws_dynamodb_table.ws_connections \
		-target=aws_lambda_function.ws \
		-target=aws_iam_role_policy.ws \
		-target=aws_iam_role_policy.api \
		-target=aws_lambda_permission.ws \
		-target=aws_apigatewayv2_stage.ws \
		-target=aws_apigatewayv2_api_mapping.ws \
		-target=aws_route53_record.ws_a \
		-target=aws_route53_record.ws_aaaa

# --- deploy the reaper: ends the machines of workers past their lifetime or gone quiet ---
# crates/reaper, one lambda; its schedules are in terraform/eventbridge.tf (ec2 only for now:
# dash is not implemented). It reads the workers table, so that goes first. It runs on
# envs/.env.reaper (see the `package` target).

reaper-build:
	cargo lambda build -p reaper --release --arm64 $(FEATURES)

reaper-package: reaper-build
	mkdir -p $(DIST_DIR)
	@echo "unzipped size reaper: $$(du -h target/lambda/reaper/bootstrap | cut -f1)"
	rm -f $(DIST_DIR)/reaper.zip
	zip -j $(DIST_DIR)/reaper.zip target/lambda/reaper/bootstrap $(ENV_DIR)/.env.reaper

# no -auto-approve: it changes IAM and a table, so read the plan first. The slot rows are made
# by hand afterwards (todos/feats/workers-are-slots.md, step 2).
reaper-deploy: reaper-package
	cd terraform && terraform apply $(TF_VARS) \
		-target=aws_dynamodb_table.workers \
		-target=aws_cloudwatch_log_group.reaper \
		-target=aws_iam_role.reaper \
		-target=aws_iam_role_policy_attachment.reaper_basic_execution \
		-target=aws_iam_role_policy.reaper \
		-target=aws_lambda_function.reaper \
		-target=aws_lambda_function_event_invoke_config.reaper \
		-target=aws_cloudwatch_event_rule.reaper \
		-target=aws_cloudwatch_event_target.reaper \
		-target=aws_lambda_permission.reaper

# --- ec2 control plane (nodes/ec2, node + typescript) ---
# Bundled by esbuild into one file: the lambda runtime already has the aws sdk.
# envs/.env.ec2 goes into the zip next to it (SENTRY_DSN, see nodes/ec2/src/env.ts).
ec2-test:
	cd nodes/ec2 && npm ci --no-audit --no-fund && npm run typecheck && npm test

ec2-build:
	cd nodes/ec2 && npm ci --no-audit --no-fund && npm run build

ec2-package: ec2-build
	mkdir -p $(DIST_DIR)
	rm -f $(DIST_DIR)/ec2.zip
	zip -j $(DIST_DIR)/ec2.zip nodes/ec2/build/index.js $(ENV_DIR)/.env.ec2

# no -auto-approve: it changes IAM, a certificate and dns, so read the plan first. Needs
# ec2_instance_types (a gitignored terraform/terraform.tfvars), see variables.tf.
ec2-deploy: ec2-package
	cd terraform && terraform apply $(TF_VARS) \
		-target=aws_lambda_function.ec2 \
		-target=aws_iam_role_policy.ec2 \
		-target=aws_lambda_permission.ec2_http \
		-target=aws_apigatewayv2_stage.ec2 \
		-target=aws_apigatewayv2_route.ec2_default \
		-target=aws_apigatewayv2_api_mapping.ec2 \
		-target=aws_route53_record.ec2_a \
		-target=aws_route53_record.ec2_aaaa

# --- external worker: a plain binary for the GPU machine, uploaded to S3 by hand ---
# Built for this machine's OS/arch (use `make external-build EXTERNAL_TARGET=<triple>` to
# cross-build, the target must be installed: `rustup target add <triple>`).

EXTERNAL_TARGET ?=

external-build:
	cargo build -p backend --bin worker-external --release $(if $(EXTERNAL_TARGET),--target $(EXTERNAL_TARGET))
	mkdir -p $(DIST_DIR)
	cp target/$(if $(EXTERNAL_TARGET),$(EXTERNAL_TARGET)/)release/worker-external $(DIST_DIR)/worker-external
	@echo "built: $(DIST_DIR)/worker-external ($$(du -h $(DIST_DIR)/worker-external | cut -f1))"

# --- frontend (Leptos CSR, requires: cargo install trunk) ---

# Build-time config (API base, bucket names) is baked into the wasm by
# crates/frontend/build.rs. envs/.env.frontend (gitignored) is exported into the process env, the
# only place build.rs reads. A release build without the required keys fails there (see build.rs).
FRONTEND_ENV = set -a; [ ! -f $(ENV_DIR)/.env.frontend ] || . $(ENV_DIR)/.env.frontend; set +a;

frontend-serve:
	$(FRONTEND_ENV) cd crates/frontend && trunk serve

# PLAP_API_LOCAL is set from terraform's api_url output when the stack is applied,
# so a shipped bundle targets the deployed API.
# pinned: trunk's default download of a newer wasm-opt times out
WASM_OPT_VERSION ?= version_123

frontend-build:
	$(FRONTEND_ENV) cd crates/frontend && $(if $(strip $(API_URL)),PLAP_API_LOCAL="$(API_URL)" )TRUNK_TOOLS_WASM_OPT=$(WASM_OPT_VERSION) trunk build --release

# Upload dist/ to S3 and bust the CloudFront cache.
# Hashed JS/WASM get a 1-year immutable cache; index.html is never cached.
frontend-deploy: frontend-build
	@test -n "$(strip $(API_URL))" || { echo "no api_url output — the bundle would target localhost; 'cd terraform && terraform apply $(TF_VARS)' first"; exit 1; }
	@test -n "$(FRONTEND_BUCKET)" || { echo "no frontend_bucket output — run 'make tf-init && cd terraform && terraform apply $(TF_VARS)' first"; exit 1; }
	aws s3 sync crates/frontend/dist/ s3://$(FRONTEND_BUCKET)/ --delete \
		--exclude ".stage/*" --exclude "index.html" \
		--cache-control "public,max-age=31536000,immutable"
	aws s3 cp crates/frontend/dist/index.html s3://$(FRONTEND_BUCKET)/index.html \
		--cache-control "no-cache"
	aws cloudfront create-invalidation \
		--distribution-id $(FRONTEND_DISTRIBUTION_ID) --paths "/*"

# --- local run ---
# Starts a local Lambda API server on http://localhost:9000
# Then use make invoke-* or curl/wscat to test

# existing local DynamoDB container (host port 40000 -> 8000)
dynamo:
	docker start dynamodb-local && dynamodb-admin --dynamo-endpoint=http://localhost:40000

# create the tables from terraform/dynamodb.tf in the local container (run `make dynamo` first)
dynamo-tables:
	cd terraform/local && terraform init && terraform apply

api-run:
	ENV_PATH=$(ENV_DIR)/.env.api.localhost cargo run -p backend --bin api

# same as api-run, but rebuilds and restarts on source changes (requires: cargo install cargo-watch)
api-watch:
	ENV_PATH=$(ENV_DIR)/.env.api.localhost cargo watch -w crates -w Cargo.toml -x 'run -p backend --bin api'

trusted-watch:
	ENV_PATH=$(ENV_DIR)/.env.trusted cargo watch -w crates -w Cargo.toml -x 'run -p backend --features datatransfer --bin worker-trusted'

external-watch:
	ENV_PATH=$(ENV_DIR)/.env.external cargo watch -w crates -w Cargo.toml -x 'run -p backend --bin worker-external'

# dynamo + api-watch + trusted-watch + frontend-serve in the background (requires: npm i -g pm2).
# Safe to re-run: it restarts them. Follow output with `pm2 logs`.
# (deletes them first: pm2 would otherwise keep the commands `pm2build` started them with)
pm2:
	-pm2 delete ecosystem.config.cjs >/dev/null 2>&1
	pm2 start ecosystem.config.cjs

# Same processes, built once and not watched: editing the code restarts nothing.
# Run it again to pick up changes.
PM2_FRONTEND_DIST := $(CURDIR)/target/pm2-frontend/dist
# trunk serve always watches something: point it at a folder nothing writes to
PM2_FRONTEND_IDLE := $(CURDIR)/target/pm2-frontend/idle

pm2build: local-build
	-pm2 delete ecosystem.config.cjs >/dev/null 2>&1
	PM2_BUILT=1 pm2 start ecosystem.config.cjs

local-build:
	cargo build -p backend --bin api
	cargo build -p backend --features datatransfer --bin worker-trusted
	mkdir -p $(PM2_FRONTEND_IDLE)
	$(FRONTEND_ENV) cd crates/frontend && trunk build --dist $(PM2_FRONTEND_DIST)

# what `pm2build` has pm2 run: no building here (the frontend only re-checks its build)
api-start:
	ENV_PATH=$(ENV_DIR)/.env.api.localhost ./target/debug/api

trusted-start:
	ENV_PATH=$(ENV_DIR)/.env.trusted ./target/debug/worker-trusted

frontend-start:
	$(FRONTEND_ENV) cd crates/frontend && trunk serve --dist $(PM2_FRONTEND_DIST) --watch $(PM2_FRONTEND_IDLE) --no-autoreload true

# stops what `pm2` or `pm2build` started; leaves the dynamodb-local container running
pm2-stop:
	pm2 delete ecosystem.config.cjs

# api-invoke:
# 	@cargo lambda invoke api --invoke-address 127.0.0.1 --data-file /tmp/api.json

# ws-invoke:
# 	@cargo lambda invoke ws --invoke-address 127.0.0.1 --data-file events/ws.json

cron-run:
	cargo lambda watch --invoke-address 127.0.0.1 --env-file $(ENV_DIR)/.env.cron

# cron-invoke:
# 	@cargo lambda invoke cron --invoke-address 127.0.0.1 --data-file events/cron.json

# --- terraform ---
# Run `make tf-init` once before first deploy. It needs terraform/backend.hcl (gitignored, the state
# bucket and its region: see terraform/backend.hcl.example) and terraform/terraform.tfvars
# (see terraform/terraform.tfvars.example).

tf-init:
	@test -f terraform/backend.hcl || { echo "terraform/backend.hcl is missing: copy terraform/backend.hcl.example"; exit 1; }
	cd terraform && terraform init -backend-config=backend.hcl

plan: package
	cd terraform && terraform plan $(TF_VARS)

deploy: package
	cd terraform && terraform apply -auto-approve $(TF_VARS)

# --- cleanup ---

clean:
	cargo clean
	rm -rf $(DIST_DIR)

