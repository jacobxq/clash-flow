# Clash-Flow 无头 Web 服务（Ubuntu 24.04 + pm2 + Nginx 1.24）

完整部署、运维、安全与排查手册见 [`docs/LINUX_DEPLOY.md`](../../docs/LINUX_DEPLOY.md)。

本模式**不修改桌面/Android 客户端代码**，通过 `vite.web.config.mts` + `web-shims/` 复用 100% 原版 Clash-Flow UI，并由纯 Rust 二进制 `clash-flow-web`（无 GTK / 无 WebKitGTK / 无 Xvfb）直接管理 `mihomo` 内核，常驻内存极低。

## 端口说明

- **Web 管理入口（唯一需给 Nginx 反代的端口）**：`127.0.0.1:9098`（包含原版 UI、`/api/*` 命令接口、`/ws/events`、`/ws/mihomo/*`）
- **代理流量端口**：`7897`（`mixed-port`，可在 Web UI 设置里调整）
- **mihomo 内部控制口**：仅在 `127.0.0.1` 随机端口 + 随机 secret 自动启动（若你在 UI 中开启 External Controller，则使用配置端口）

## 首次部署步骤

1. **无需安装桌面图形库**（不需要 `libwebkit2gtk`、`xvfb`、`novnc`），确保已安装 `curl`、`git`、Rust（版本见仓库根目录 `rust-toolchain.toml`）、Node.js 与 `pnpm`。
2. **拉取代码并构建**：
   ```bash
   chmod +x deploy/web/build-ubuntu.sh
   ./deploy/web/build-ubuntu.sh
   ```
   构建产物：
   - 后端二进制：`target/release/clash-flow-web`
   - 前端静态资源：`dist-web/`
   - mihomo 内核：`src-tauri/sidecar/verge-mihomo-*`
   - Geo 数据：`src-tauri/resources/`（首次启动会自动复制到数据目录 `~/.local/share/com.clashflow.desktop/`）
3. **启动 `pm2` 守护**：
   ```bash
   pm2 start deploy/web/ecosystem.config.cjs
   pm2 save
   ```
   验证本机监听：
   ```bash
   curl http://127.0.0.1:9098/api/health
   ```
4. **配置 Nginx 1.24**：
   参考 `deploy/web/nginx-clash-flow.conf.example` 放入 `/home/ubuntu/nginx/`，挂上你现有的 9 SAN 证书和 Python 门户鉴权（`auth_request`），然后：
   ```bash
   sudo nginx -t && sudo nginx -s reload
   ```

## 日常更新流程

```bash
git pull
./deploy/web/build-ubuntu.sh
pm2 restart clash-flow-web
```

`clash-flow-web` 收到 `SIGTERM` 会优雅关闭子进程 `mihomo`，不会残留占用 `7897` 端口。

## CLI / 环境变量

| 参数 | 环境变量 | 默认值 |
| --- | --- | --- |
| `--bind` | `CLASH_FLOW_WEB_BIND` | `127.0.0.1:9098` |
| `--data-dir` | `CLASH_FLOW_DATA_DIR` | `~/.local/share/com.clashflow.desktop` |
| `--web-dir` | `CLASH_FLOW_WEB_DIR` | `./dist-web` |
| `--core-bin` | `CLASH_FLOW_CORE_BIN` | 自动发现 `src-tauri/sidecar` 或 `PATH` |
| `--resources-dir` | `CLASH_FLOW_RESOURCES_DIR` | 自动发现 `src-tauri/resources` |

## 安全提示

- `clash-flow-web` **不内置登录页**，必须保持 `--bind 127.0.0.1:9098`，仅由 Nginx + 你的 Python 门户对外鉴权暴露。
- 若要把 `7897` 代理端口提供给公网客户端使用，务必在配置文件中设置 `authentication`（账密）并配合安全组/防火墙限制来源，或仅走内网 / Tailscale / WireGuard。
