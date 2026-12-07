// Local dev processes for `make pm2` and `make pm2build`. Each one wraps an existing make
// target, so the Makefile stays the single place where the commands are defined.
// `pm2build` sets PM2_BUILT: same names (so `make pm2-stop` stops either), but the targets
// run what was already built and watch nothing.
const built = process.env.PM2_BUILT === "1";
const app = (name, target, options = {}) => ({
  name,
  script: "make",
  args: target,
  interpreter: "none",
  cwd: __dirname,
  // cargo watch and trunk survive compile errors by themselves; if one actually
  // exits (port taken, docker down), show it as stopped instead of restart-looping.
  autorestart: false,
  env: { CARGO_TERM_COLOR: "always" },
  ...options,
});

module.exports = {
  apps: [
    app("dynamo", "dynamo"),
    app("api", built ? "start-api" : "watch-api"),
    app("worker-trusted", built ? "start-trusted" : "watch-trusted"),
    // trunk's file watcher sometimes panics right after a build (notify-debouncer-full),
    // so this one comes back by itself, a few seconds later and a few times at most.
    app("frontend", built ? "start-frontend" : "frontend-serve", {
      autorestart: true,
      restart_delay: 3000,
      max_restarts: 10,
    }),
  ],
};
