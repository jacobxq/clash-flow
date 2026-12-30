# Clash-Flow Linux 无头 Web 服务部署文档

本文档说明如何在 Linux（以 **Ubuntu 24.04 + `pm2` + Nginx 1.24** 裸机环境为例）上部署 **Clash-Flow 无头 Web 服务模式**。

---

## 一、架构与端口总览

本模式由纯 Rust 服务端 `clash-flow-web` 直接托管 `mihomo` 内核并提供 **100% 原版 Clash-Flow UI**：

- **零桌面图形依赖**：无需安装 `libwebkit2gtk`、`gtk3`、`xvfb`、`x11vnc`、`novnc`。
- **低常驻内存**：`clash-flow-web` + `verge-mihomo` 合计约 **40–70 MB**（本机实测 15.5 MB + 34.7 MB ≈ 50.2 MB）。
- **与桌面/Android 端隔离**：独立构建链路（`vite.web.config.mts` + `web-shims/` + `crates/clash-flow-web/`），不改变桌面和手机客户端行为。

| 用途 | 监听地址 / 端口 | 说明 |
| --- | --- | --- |
| **Web 管理入口（Nginx 唯一反代端口）** | `127.0.0.1:9098` | 包含原版 UI 静态页面、`/api/*` 命令接口、`/ws/events`、`/ws/mihomo/*` 实时流 |
| **代理流量端口** | `0.0.0.0:7897` 或 `127.0.0.1:7897` | `mixed-port`（HTTP/SOCKS5 混合），可在 Web UI 设置中修改 |
| **mihomo 内部控制口** | `127.0.0.1:<随机端口>` | 未显式开启 External Controller 时由 `clash-flow-web` 自动随机分配并附带随机 `secret`，不对外暴露 |

---

## 二、环境准备（Ubuntu 24.04）

不需要任何 GUI 或 WebView 依赖，只需准备基础构建与运行工具：

```bash
# 基础工具
sudo apt-get update
sudo apt-get install -y git curl unzip build-essential pkg-config ca-certificates

# Node.js（版本参考仓库根目录 .tool-versions）与 pnpm
# 若已通过 fnm/nvm 管理 Node，直接启用 corepack 即可
corepack enable

# Rust（rustup 会自动按 rust-toolchain.toml 安装对应版本）
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"

# 进程守护（pm2）与反向代理（nginx）
npm install -g pm2
sudo apt-get install -y nginx
```

> 若服务器上访问 GitHub 或 crates.io 较慢，可在构建前配置 `HTTPS_PROXY` 或使用对应的国内镜像源。

---

## 三、首次部署流程

### 1. 拉取仓库

```bash
git clone https://github.com/jacobxq/clash-flow.git /home/ubuntu/clash-flow
cd /home/ubuntu/clash-flow
```

### 2. 一键构建

```bash
chmod +x deploy/web/build-ubuntu.sh
./deploy/web/build-ubuntu.sh
```

脚本会依次执行 4 个步骤：
1. `pnpm install --frozen-lockfile`：安装前端依赖
2. `pnpm run prebuild`：下载当前架构的 `verge-mihomo` 内核与 Geo 数据
3. `pnpm run web:server-build`：通过 `vite.web.config.mts` + `web-shims/` 构建原版 UI 到 `dist-web/`
4. `cargo build --release -p clash-flow-web`：编译无头服务端二进制到 `target/release/clash-flow-web`

主要产物位置：
- 后端二进制：`target/release/clash-flow-web`
- 前端静态资源：`dist-web/`
- 内核二进制：`src-tauri/sidecar/verge-mihomo-*`
- Geo 数据：`src-tauri/resources/`（首次启动会自动复制到数据目录）

### 3. 启动 `pm2` 守护

```bash
pm2 start deploy/web/ecosystem.config.cjs
pm2 save
pm2 startup   # 按终端提示执行生成的命令以启用开机自启
```

### 4. 本机健康检查

```bash
# 健康检查应返回 {"status":"ok"}
curl -sS http://127.0.0.1:9098/api/health

# 查看运行日志
pm2 logs clash-flow-web --lines 50

# 查看服务端与 mihomo 内核的实际内存占用（RSS 单位为 KB）
ps -o pid,ppid,rss,comm -C clash-flow-web,verge-mihomo-x86_64-unknown-linux-gnu 2>/dev/null || pgrep -a clash-flow-web
```

---

## 四、Nginx 1.24 反向代理与域名接入

`clash-flow-web` **不内置登录页**，必须保持仅监听 `127.0.0.1:9098`，由你的 Nginx 统一做 HTTPS 与鉴权入口。

参考仓库内模板 [`deploy/web/nginx-clash-flow.conf.example`](../deploy/web/nginx-clash-flow.conf.example)，放入 `/home/ubuntu/nginx/` 并按需修改域名、合并证书与门户鉴权路径：

```nginx
server {
    listen 443 ssl http2;
    server_name clash.h2hh.space;

    # 复用现有的 9 SAN 合并证书
    ssl_certificate     /home/ubuntu/nginx/ssl/fullchain.pem;
    ssl_certificate_key /home/ubuntu/nginx/ssl/privkey.pem;

    # 允许上传本地备份 .zip（与服务端 32 MiB 上限对齐）
    client_max_body_size 32m;

    # 接入自建 Python 门户鉴权（按现有站点配置调整路径/变量）
    # auth_request /__portal_auth;
    # error_page 401 = @portal_login;

    location / {
        proxy_pass http://127.0.0.1:9098;
        proxy_http_version 1.1;

        # WebSocket 支持（/ws/events 与 /ws/mihomo/* 流量/内存/连接/日志流必需）
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";

        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;

        # 防止长连接 WebSocket 60 秒后被 Nginx 断开
        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
        proxy_buffering off;
    }
}
```

校验并重载 Nginx：

```bash
sudo nginx -t && sudo nginx -s reload
```

> **提示**：如果你使用了 `auth_request` 门户鉴权，请确保 WebSocket 升级请求（`Upgrade: websocket`）也能携带 Cookie 通过鉴权，否则前端事件总线和实时流量/日志流会断连。

---

## 五、首次在网页中配置代理

1. 浏览器访问你的子域名（如 `https://clash.h2hh.space`），通过门户登录后进入原版 Clash-Flow 界面。
2. **订阅（Profiles）**：粘贴订阅 URL 点击导入，或创建/上传本地 YAML 配置，并点击卡片将其设为当前启用。
3. **代理（Proxies）**：选择策略组与节点、执行延迟测试。
4. **设置（Settings）**：按需调整 `mixed-port`（默认 `7897`）、`allow-lan`、DNS 覆写、备份与 WebDAV。

---

## 六、日常更新与运维

### 1. 日常更新（`git pull` + 本地构建 + 平滑重启）

```bash
cd /home/ubuntu/clash-flow
git pull
./deploy/web/build-ubuntu.sh
pm2 restart clash-flow-web
```

`clash-flow-web` 收到 `SIGTERM` 时会主动停止子进程 `mihomo`，避免重启后残留占用 `7897` 端口。

### 2. CLI 参数与环境变量

| 参数 | 环境变量 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `--bind` | `CLASH_FLOW_WEB_BIND` | `127.0.0.1:9098` | HTTP/WS 监听地址 |
| `--data-dir` | `CLASH_FLOW_DATA_DIR` | `~/.local/share/com.clashflow.desktop` | 配置与数据目录 |
| `--web-dir` | `CLASH_FLOW_WEB_DIR` | `./dist-web` | 前端静态资源目录 |
| `--core-bin` | `CLASH_FLOW_CORE_BIN` | 自动发现 `src-tauri/sidecar` 或 `PATH` | 指定 `mihomo` 可执行文件 |
| `--resources-dir` | `CLASH_FLOW_RESOURCES_DIR` | 自动发现 `src-tauri/resources` | 指定 Geo 资源目录 |

### 3. 数据目录结构

默认位于 `~/.local/share/com.clashflow.desktop/`：

- `verge.yaml`：UI 与功能设置（端口、主题、语言、DNS 开关、WebDAV 等）
- `config.yaml`：Clash 基础设置（`mixed-port`、`allow-lan`、`mode`、`external-controller` 等）
- `profiles.yaml`：订阅与全局 Merge/Script 索引
- `profiles/`：各订阅 YAML、Merge、Script 文件
- `backups/`：本地 `.zip` 备份
- `icons/`：缓存的策略组图标

### 4. 可选：`systemd` 托管示例（不使用 `pm2` 时）

```ini
# /etc/systemd/system/clash-flow-web.service
[Unit]
Description=Clash-Flow Headless Web Server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=ubuntu
WorkingDirectory=/home/ubuntu/clash-flow
ExecStart=/home/ubuntu/clash-flow/target/release/clash-flow-web --bind 127.0.0.1:9098 --web-dir ./dist-web
Restart=on-failure
RestartSec=3
KillSignal=SIGTERM
TimeoutStopSec=10

[Install]
WantedBy=multi-user.target
```

启用命令：`sudo systemctl daemon-reload && sudo systemctl enable --now clash-flow-web`

---

## 七、安全注意事项

1. **Web 管理面**：`clash-flow-web` 不内置登录页，**不要**将 `--bind` 改为 `0.0.0.0:9098` 直接暴露公网；始终经由 Nginx + HTTPS + 外部鉴权访问。
2. **代理流量端口 `7897`**：
   - 若仅本机或内网/Tailscale/WireGuard 使用，保持防火墙关闭 `7897` 公网入站即可。
   - 若确需公网客户端直连，务必在配置中开启 `authentication`（用户名密码）并限制来源 IP，避免被扫描成开放代理。
3. **TUN 模式**：Linux 下开启 TUN 需要 `root` 或赋予内核二进制 `CAP_NET_ADMIN` 权限且存在 `/dev/net/tun`；普通代理模式（HTTP/SOCKS5）不需要额外权限。

---

## 八、常见问题排查

| 现象 | 排查方式 |
| --- | --- |
| 启动提示找不到 `verge-mihomo` | 执行 `pnpm run prebuild` 检查 `src-tauri/sidecar/`，或启动时传 `--core-bin /path/to/mihomo` |
| 端口 `7897` 或 `9098` 被占用 | `ss -lntp | grep -E '7897|9098'` 检查是否已有旧进程运行 |
| 页面能打开但流量/日志/连接流每 60s 断连 | 确认 Nginx 配齐了 `Upgrade`、`Connection "upgrade"`、`proxy_read_timeout 3600s` 和 `proxy_buffering off` |
| 订阅更新或 GeoIP 报错 | 确认 `~/.local/share/com.clashflow.desktop/` 下存在 `Country.mmdb`、`ASN.mmdb`、`geoip.dat`、`geosite.dat`（来自 `src-tauri/resources/`） |
| 备份上传 `.zip` 返回 `413` | 确认 Nginx `client_max_body_size` 至少为 `32m` |
