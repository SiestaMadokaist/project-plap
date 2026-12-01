STAGE     ?= production
FUNCTIONS := api ws cron
DIST_DIR  := dist
# every dotenv lives here (gitignored)
ENV_DIR   := $(CURDIR)/envs

TF_VARS := -var="stage=$(STAGE)"

# Pulled from terraform outputs (empty until the stack is applied).
FRONTEND_BUCKET          = $(shell cd terraform && terraform output -raw frontend_bucket 2>/dev/null)
FRONTEND_DISTRIBUTION_ID = $(shell cd terraform && terraform output -raw frontend_distribution_id 2>/dev/null)
API_URL                  = $(shell cd terraform && terraform output -raw api_url 2>/dev/null)

.PHONY: all verify check lint fmt test typos build package plan deploy run run-api watch-api \
        invoke-api invoke-ws invoke-cron tf-init clean \
        build-external build-api package-api deploy-api watch-trusted frontend-serve frontend-build frontend-deploy \
        coverage coverage-summary coverage-lcov dynamo dynamo-tables pm2 pm2-stop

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

# Each function ships its own dotenv at the zip root, loaded via ENV_PATH (see lambda.tf).
# api needs the auth/storage vars in envs/.env.api; ws/cron run on envs/.env.production.
package: build
	mkdir -p $(DIST_DIR)
	@for fn in $(FUNCTIONS); do \
		case $$fn in api) env=$(ENV_DIR)/.env.api ;; *) env=$(ENV_DIR)/.env.production ;; esac; \
		echo "unzipped size $$fn: $$(du -h target/lambda/$$fn/bootstrap | cut -f1) ($$env)"; \
		rm -f $(DIST_DIR)/$$fn.zip; \
		zip -j $(DIST_DIR)/$$fn.zip target/lambda/$$fn/bootstrap $$env; \
	done

# --- deploy just the api function (skips ws/cron, still WIP) ---

build-api:
	cargo lambda build -p backend --release --arm64 $(FEATURES) --bin api

package-api: build-api
	mkdir -p $(DIST_DIR)
	@echo "unzipped size api: $$(du -h target/lambda/api/bootstrap | cut -f1)"
	rm -f $(DIST_DIR)/api.zip
	zip -j $(DIST_DIR)/api.zip target/lambda/api/bootstrap $(ENV_DIR)/.env.api

# for now deprecated because the migration from direct aws lambda logic to axum-server
deploy-api: package-api
	cd terraform && terraform apply -target=aws_lambda_function.api -auto-approve $(TF_VARS)

# --- external worker: a plain binary for the GPU machine, uploaded to S3 by hand ---
# Built for this machine's OS/arch (use `make build-external EXTERNAL_TARGET=<triple>` to
# cross-build, the target must be installed: `rustup target add <triple>`).

EXTERNAL_TARGET ?=

build-external:
	cargo build -p worker-external --release $(if $(EXTERNAL_TARGET),--target $(EXTERNAL_TARGET))
	mkdir -p $(DIST_DIR)
	cp target/$(if $(EXTERNAL_TARGET),$(EXTERNAL_TARGET)/)release/worker-external $(DIST_DIR)/worker-external
	@echo "built: $(DIST_DIR)/worker-external ($$(du -h $(DIST_DIR)/worker-external | cut -f1))"

# --- frontend (Leptos CSR, requires: cargo install trunk) ---

# Build-time config (API base, bucket names) is baked into the wasm by
# crates/frontend/build.rs. envs/.env.frontend is exported into the process env,
# which wins over what build.rs reads itself (.env.frontend.example when absent).
FRONTEND_ENV = set -a; [ ! -f $(ENV_DIR)/.env.frontend ] || . $(ENV_DIR)/.env.frontend; set +a;

frontend-serve:
	$(FRONTEND_ENV) cd crates/frontend && trunk serve

# PLAP_API_BASE is set from terraform's api_url output when the stack is applied,
# so a shipped bundle targets the deployed API.
frontend-build:
	$(FRONTEND_ENV) cd crates/frontend && $(if $(strip $(API_URL)),PLAP_API_BASE="$(API_URL)" )trunk build --release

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

run-api:
	ENV_PATH=$(ENV_DIR)/.env.api.localhost cargo run -p backend --bin api

# same as run-api, but rebuilds and restarts on source changes (requires: cargo install cargo-watch)
watch-api:
	ENV_PATH=$(ENV_DIR)/.env.api.localhost cargo watch -w crates -w Cargo.toml -x 'run -p backend --bin api'

watch-trusted:
	ENV_PATH=$(ENV_DIR)/.env.trusted cargo watch -w crates -w Cargo.toml -x 'run -p backend --features datatransfer --bin worker-trusted'

watch-external:
	ENV_PATH=$(ENV_DIR)/.env.external cargo watch -w crates -w Cargo.toml -x 'run -p worker-external'

# dynamo + watch-api + watch-trusted + frontend-serve in the background (requires: npm i -g pm2).
# Safe to re-run: it restarts them. Follow output with `pm2 logs`.
pm2:
	pm2 start ecosystem.config.cjs

# leaves the dynamodb-local container running
pm2-stop:
	pm2 delete ecosystem.config.cjs

# invoke-api:
# 	@cargo lambda invoke api --invoke-address 127.0.0.1 --data-file /tmp/api.json

# invoke-ws:
# 	@cargo lambda invoke ws --invoke-address 127.0.0.1 --data-file events/ws.json

run-cron:
	cargo lambda watch --invoke-address 127.0.0.1 --env-file $(ENV_DIR)/.env.cron

# invoke-cron:
# 	@cargo lambda invoke cron --invoke-address 127.0.0.1 --data-file events/cron.json

# --- terraform ---
# Run `make tf-init` once before first deploy

tf-init:
	cd terraform && terraform init

plan: package
	cd terraform && terraform plan $(TF_VARS)

deploy: package
	cd terraform && terraform apply -auto-approve $(TF_VARS)

# --- cleanup ---

clean:
	cargo clean
	rm -rf $(DIST_DIR)
