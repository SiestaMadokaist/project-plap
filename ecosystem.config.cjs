// Local dev processes for `make pm2`. Each one wraps an existing make target,
// so the Makefile stays the single place where the commands are defined.
const app = (name, target) => ({
  name,
  script: "make",
  args: target,
  interpreter: "none",
  cwd: __dirname,
  // cargo watch and trunk survive compile errors by themselves; if one actually
  // exits (port taken, docker down), show it as stopped instead of restart-looping.
  autorestart: false,
  env: { CARGO_TERM_COLOR: "always" },
});

module.exports = {
  apps: [
    app("dynamo", "dynamo"),
    app("api", "watch-api"),
    app("worker-trusted", "watch-trusted"),
    app("frontend", "frontend-serve"),
  ],
};
