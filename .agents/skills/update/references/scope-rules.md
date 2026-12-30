# 同步范围判定细则

脚本的初筛只看路径和标题，这张表用来把 `SYNC?`/`ASK` 细化成最终归类。拿不准就放「需你判断」：宁可多问一句，也不要悄悄同步一个不该进来的改动。

## 1. 路径分类

| 类别 | 路径 | 说明 |
| --- | --- | --- |
| **范围内** | `src-tauri/**`（除下方排除项）、`crates/**`（除下方排除项） | Rust 后端 |
| | `src/hooks/`、`src/services/`、`src/utils/`、`src/store/`、`src/types/` | 前端数据层：数据获取、状态、工具函数 |
| | `scripts/`（除 `build-android.mjs`）、`.cargo/`、`Makefile.toml` | 构建与工具脚本 |
| | `package.json`、`pnpm-lock.yaml`、`pnpm-workspace.yaml`、`Cargo.toml`、`Cargo.lock`、`deny.toml`、lint/tsconfig/vite/vitest 配置 | 依赖与配置，处理方式见 §5 |
| **UI，跳过** | `src/components/`、`src/pages/`、`src/ui/`、`src/styles/`、`src/providers/` | 界面呈现；本地已重写 |
| | `src/locales/`、`crates/clash-verge-i18n/locales/` | 文案；本地 locale 集合与上游不同 |
| **本地特有，跳过** | `android-core/`、`crates/tauri-plugin-android-vpn/`、`src-tauri/gen/`、`src-tauri/capabilities/android.json`、`src-tauri/tauri.android.conf.json`、`scripts/build-android.mjs`、`src-tauri/src/core/{android_stubs,manager_android,runstate_android}.rs`、`src-tauri/src/utils/{resolve/window_android,server_android,window_manager_android}.rs` | 上游没有 Android |
| | `src-tauri/src/cmd/app_proxy.rs`、`src/utils/proxy-domain.ts` | 上游没有 app-proxy |
| **非产品代码，跳过** | `.github/`、`docs/`、`.devcontainer/`、`scripts-workflow/`、`template/`、`*.md`、`renovate.json`、`.tool-versions`、`rust-toolchain.toml` | CI、文档、工具链 |
| **元数据** | `Changelog.md` | 不影响分类；有用户可见修复时按规则在本地追加一行 |

fork 之后本地为 app-proxy/Android 改过的上游共享文件是冲突高发区：`src-tauri/src/{cmd/mod.rs,config/verge.rs,enhance/mod.rs,feat/effects.rs,ipc.rs}`、`src/services/{bindings,cmds}.ts`。上游改到这些文件时手工合并，不 `git apply`。完整清单现取：`git log --format= --name-only <forkPointSha>..HEAD -- src-tauri src/hooks src/services src/utils | sort -u`。

## 2. commit 类型

| 标题 | 处理 |
| --- | --- |
| `fix(...)`、`perf(...)`，范围内路径 | 同步。`fix(ui)`/`perf(ui)` 看路径：只碰 components/pages → 跳过；碰 hooks/store → 部分同步 |
| `chore(deps)`、`build(deps)`、`fix(deps)` | 见 §5 |
| `refactor(...)` 少于 30 文件 | 默认跳过：不带来行为变化，本地结构已分叉。唯一例外是它顺带修了实际问题——要在 diff 里指出修复点才能同步 |
| `refactor(...)` 30 文件以上 | 结构重构（上游 v2.6.0 的 crate 拆分），放「需你判断」，推荐跳过 |
| `Pre-Release:`、`Release:` | 跳过：只是版本号 bump，本地版本号独立管理 |
| `chore(lint)`、`chore(deps): update pnpm/node.js`、`feat(i18n): add … locale`、`docs`、`fix(renovate)`、`chore(devcontainers)` | 跳过 |
| `chore: sync Mihomo …` | 见 §7 |
| 上游新增的测试文件（`tests/`、`*.test.ts`） | 不随修复一起移植：[AGENTS.md](../../../../AGENTS.md) 规定测试按需而非默认。用户要求时再带 |

## 3. 混合 commit

一个 commit 同时改了范围内和 UI 文件时：

- 范围内 hunk 能独立成立（不引用 UI 侧新加的类型或函数）→ 「建议同步（部分）」，报告里写明跳过的 UI 文件。
- 需要 UI 侧配合才成立 → 「需你判断」，写明缺的那一半是什么。

## 4. 上游文件在本地不存在（`ASK(missing)`）

上游 v2.6.0 做了两次拆分（`447ce3cc`、`06329c33`），把大块 `src-tauri/src` 搬进 workspace crate。之后的修复会落在新路径上，本地代码还在旧路径。映射：

| 上游路径（v2.6.0 起） | 本地路径 |
| --- | --- |
| `crates/clash-verge-task/src/retry.rs` | `src-tauri/src/utils/retry.rs` |
| `crates/clash-verge-config-render/src/{field,merge,seq,tun}.rs` | `src-tauri/src/enhance/{field,merge,seq,tun}.rs` |
| `crates/clash-verge-config-render/src/script.rs` 与 `crates/clash-verge-profile-script/src/lib.rs` | 都来自 `src-tauri/src/enhance/script.rs`，上游一分为二 |
| `crates/clash-verge-proxy-view/src/lib.rs` | `src-tauri/src/core/proxy_view.rs` |
| `crates/clash-verge-runtime-bundle/src/lib.rs` | `src-tauri/src/core/runtime_bundle.rs` |
| `src-tauri/src/config/mihomo_yaml.rs` | `src-tauri/src/utils/yaml_emitter.rs` |
| `crates/clash-verge-profile/`、`crates/clash-verge-subscription/`、`crates/clash-verge-backup-archive/`、`src-tauri/src/feat/{subscription,proxy_view}.rs` | 新抽出的模块，本地没有单一对应：取 diff 里的函数名或错误字符串，在 `src-tauri/src` 里 grep |

映射以实时输出为准：`git show --summary --format= <重构 sha> | grep rename`。找到本地落点后，用 `git log <forkPointSha>..HEAD -- <本地路径>` 看本地是否为 app-proxy/Android 改过这份文件；改过的，手工移植而不是 `git apply`。

## 5. 依赖更新

本地 lockfile 与上游已分叉（Android 侧 crate、UI 依赖都不同），**不能套用上游 `pnpm-lock.yaml`/`Cargo.lock` 的 diff**。按包处理：

- **安全更新**（标题带 `[security]`，或 dompurify/terser 这类）：同步。npm 用 `pnpm update <pkg>@<版本>`，Rust 用 `cargo update -p <crate> --precise <版本>`。
- **Rust crate 常规更新**（`update cargo dependencies`、单个 `update rust crate …`）：只同步本地 `Cargo.toml` 里实际存在的 crate；上游新 crate 的依赖项跳过。
- **Tauri 框架更新**（`chore(deps): update tauri`）：同步 Rust 侧 `tauri`/`tauri-plugin-*` 和 npm 侧 `@tauri-apps/*`，两侧配套。
- **npm 常规更新**：只同步范围内代码（hooks/services/utils/store/types）实际 import 的包和安全更新。UI 专用依赖（MUI、dnd-kit、monaco 等）本地自行管理，跳过。
- **工具链**（pnpm、node 版本）：跳过，本地由 `.tool-versions` 固定。
- **`[patch]` 段 / workspace 成员**：先看本地 `Cargo.toml` 有没有对应条目，没有就不适用。

依赖改动后跑 `pnpm install`（不加 `--frozen-lockfile`，lockfile 需要更新）和 `cargo clippy-all`。涉及 Android 交叉编译用到的 crate（`tauri-plugin-mihomo` 及 android 相关）时，在结果里标注「未验证 Android 构建」，除非用户要求跑 `pnpm build:android`。

## 6. 已移植检测

按顺序查，命中即止：

1. `git log --grep='Upstream-Commit: <sha>' --oneline` — 本 skill 建立后的同步 commit 都带这个 trailer。
2. `git log --format='%h %s' <base>..HEAD | grep -F '<上游标题去掉 (#NNNN)>'` — 标题相同的本地 commit（如本地 `9642d23d` 对应上游 `16ef6fbc`）。
3. 取上游 diff 里最独特的一行（新函数名、新常量、错误字符串）在本地找：`git grep -n '<片段>' -- <范围内路径>`。
4. 都没有 → 未移植。

命中 2 或 3 只说明「可能有」：再用 `git show <sha> -- <范围内路径>` 对照本地文件，确认主要 hunk 都在。结论写进报告（`already-ported` / `partially-ported`）。

## 7. Mihomo 内核联动

上游升内核（`chore: sync Mihomo changelog to vX.Y.Z`）只改它自己的 `Changelog.md`：桌面端内核由 `scripts/prebuild.mjs` 在构建时拉取 MetaCubeX 最新 release，仓库里不写死版本。本地多一处硬编码：

- `android-core/go.mod` 的 `require github.com/metacubex/mihomo vX.Y.Z`（Android 内嵌内核）
- `src-tauri/Cargo.toml` 的 `tauri-plugin-mihomo` `rev`（与上游保持一致，上游改了才改）

所以上游 `sync Mihomo` 一律放「需你判断」：是否同步升 `android-core/go.mod` 到同一版本，让桌面端与 Android 端内核一致。用户同意后改 `go.mod`，在 `android-core/` 跑 `go mod tidy`，再用 `pnpm build:android` 验证。
