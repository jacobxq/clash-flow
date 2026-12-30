module.exports = {
  apps: [
    {
      name: 'clash-flow-web',
      cwd: __dirname + '/../..',
      script: './target/release/clash-flow-web',
      args: '--bind 127.0.0.1:9098 --web-dir ./dist-web',
      interpreter: 'none',
      instances: 1,
      exec_mode: 'fork',
      autorestart: true,
      max_restarts: 10,
      restart_delay: 3000,
      kill_timeout: 5000,
      env: {
        RUST_LOG: 'info',
      },
    },
  ],
}
