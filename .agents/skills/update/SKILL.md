---
name: update
description: 检查上游 clash-verge-rev/clash-verge-rev 最新正式 Release 相对本 fork 更新了什么，筛出非 UI 的修复/性能/依赖/内核改动并移植进来。用户输入 /update，或说「同步上游」「看上游更新了什么」「上游有新版本吗」「检查上游修复」时触发。先出三张清单（建议同步 / 已跳过 / 需你判断）等确认，再逐项移植、编译验证、更新基线。
---

# 同步上游非 UI 改动

本仓库（`jacobxq/clash-verge-rev`，品牌 ClashFlow）是 `clash-verge-rev/clash-verge-rev` 的深度 fork：UI 已重写，另有 Android 客户端、app-proxy 等上游没有的模块。上游不能 merge，只能按 commit 手工移植；用户只要**非 UI** 的那一部分（修复、性能、依赖安全、内核），界面呈现一律不要。

## 硬约束

- 不切分支、不建分支：全程留在用户当前所在分支，需要别的分支时停下来问。
- 不加 remote、不建 tag：上游对象只 fetch 到 `FETCH_HEAD`。
- 报告之后停下等确认，确认之前不改任何文件。
- 移植时发现上游改动依赖本地不存在的代码，不要写占位或兜底实现，把它移到「需你判断」并写明缺什么。
- `gh` 只做只读查询（`release list`、`api` GET）。
- 不 commit、不 push，除非用户在确认时明确要求。

## 文件

- `sync-state.json` — 同步基线。`lastSyncedTag`/`lastSyncedSha` 是已经处理到的上游位置；`ported[]` 记录已移植项（`sha`、`subject`、`localCommit`、`at`）；`skipped{}` 以 sha 为键记录用户决定跳过的项（`subject`、`reason`、`decidedAt`），以后不再重复询问。
- `scripts/upstream-commits.sh` — 把范围内每个上游 commit 压成一行并给出初筛类别。
- `references/scope-rules.md` — 分类细则：路径表、commit 类型、上游文件在本地不存在时怎么找、依赖与内核联动、已移植检测。**分类前必读。**

## 流程

### 1. 确定目标版本

```bash
gh release list -R clash-verge-rev/clash-verge-rev -L 20 --exclude-pre-releases \
  --json tagName,publishedAt,isLatest
```

取 `isLatest: true` 的 tag 作为 `target`。只看正式版；预发布版（`-rc`、Alpha）不在范围内，用户另行要求时再单独处理。

`target` 等于 `sync-state.json` 的 `lastSyncedTag` → 报告「已同步到 <tag>，无新正式版本」，顺带列出最近的预发布版供参考，结束。

### 2. 拉取上游对象

```bash
git fetch --no-tags https://github.com/clash-verge-rev/clash-verge-rev.git refs/tags/<target>
git rev-parse 'FETCH_HEAD^{commit}'      # 记为 head
```

`base` 取 `sync-state.json` 的 `lastSyncedSha`。

### 3. 生成清单并分类

```bash
bash .agents/skills/update/scripts/upstream-commits.sh <base>..<head>
```

每个 commit 一行，初筛为 `SYNC?` / `SKIP` / `ASK(...)`。初筛只看路径和标题，接下来按 `references/scope-rules.md` 逐条细化：

1. `SYNC?` 项做已移植检测（scope-rules §6）。已移植的移到「已跳过」并标 `already-ported`。
2. `ASK(missing)` 项按 scope-rules §4 的映射表找本地落点；找到且改动可独立移植 → 「建议同步」，否则留在「需你判断」。
3. `ASK(mixed)` 项拆开看：范围内那部分能独立成立 → 「建议同步（部分）」并写明跳过的 UI 文件；不能独立 → 「需你判断」。
4. 看具体 diff 用 `git show <sha> -- <范围内路径>`，只取范围内的路径，不要把几百行 UI diff 读进上下文。

多项的已移植检测合成一条 shell 批量跑，不要一项一停。

### 4. 输出报告，停下

格式见下文。报告末尾只问一件事：同步哪些、需判断项怎么定。

### 5. 确认后移植

逐项、按上游顺序处理：

```bash
git show <sha> -- <范围内路径> | git apply -3
```

- `git apply -3` 失败 → 读 patch 和本地文件，手工改。不要 `git cherry-pick`：它会把 UI hunk 和本地已重写的代码一起拖进冲突。
- 每项记下结果：`applied` / `manual` / `failed(<原因>)`。
- 依赖与内核按 scope-rules §5、§7 处理，不套用上游 lockfile。

### 6. 验证

按 [CONTRIBUTING.md](../../../CONTRIBUTING.md) 的「Choosing Validation」表，只跑覆盖到改动路径的检查：

| 改了什么 | 跑什么 |
| --- | --- |
| Rust | `cargo fmt --check`、`cargo clippy-all` |
| `src/hooks`、`src/services`、`src/utils`、`src/store`、`src/types` | `pnpm lint`、`pnpm typecheck`、`pnpm test <path>` |
| IPC / 事件 | `pnpm gen:contract --check` |
| 依赖 | 上面对应的项全部重跑 |

检查失败就贴原始输出，修到通过为止；修不了则撤销该项移植并在结果里如实写明。不要把失败归咎于基线，除非在 `base` 上跑过同一检查做过对比。

### 7. 提交并更新基线

用户要求提交时才提交，一次同步一个 commit：

```
chore(sync): port upstream fixes and deps from <baseTag>..<target>

Upstream-Range: <baseSha>..<headSha>
Upstream-Commit: <sha> <subject>
Upstream-Commit: ...

Skipped-Upstream: <sha> <subject> (<reason>)
```

trailer 是以后已移植检测的依据，每项都要写。同时更新 `sync-state.json`：`lastSyncedTag`/`lastSyncedSha` 推进到 `target`/`head`，`ported[]` 追加本次移植项，`skipped{}` 追加本次决定跳过的项。用户可见的修复按 [template/Changelog.md](../../../template/Changelog.md) 的规则在 `Changelog.md` 加一行。

## 报告格式

```markdown
## 上游同步报告：<lastSyncedTag> → <target>（<N> commits）

本地：分支 <branch>，基线 <baseSha>，工作区 <干净 / 有未提交改动：…>

### 建议同步（<n>）
| # | 上游 commit | 本地落点 | 说明 |
| 1 | a914a173 fix(singleton): bypass system proxy when notifying existing instance | src-tauri/src/utils/server.rs | 独立修复，无前置依赖 |
| 2 | d42e3d12 fix(sysproxy): skip redundant macOS proxy guard writes | src-tauri/src/core/proxy_control.rs | 独立修复；本地 e968809d 改过此文件，需手工合并 |

### 已跳过（<n>）
| 上游 commit | 原因 |
| 16ef6fbc fix(i18n): resolve startup locales consistently | already-ported：本地 9642d23d |
| 0651ca2b fix(ui): map app locales to their Day.js bundles | 仅 src/pages |

### 需你判断（<n>）
| 上游 commit | 问题 | 选项 |
| 447ce3cc + 06329c33 refactor(backend): extract … | 上游把 src-tauri 拆成 7 个 workspace crate；本地 app-proxy/Android 依附旧结构 | A 跳过，后续修复按映射表手工移植（推荐） / B 跟进重构 |
| c7d4a480 chore: sync Mihomo changelog to v1.19.35 | 本地 android-core/go.mod 仍为 v1.19.34 | 升到 v1.19.35 保持桌面与 Android 内核一致 / 暂不升 |

### 联动提醒
- Mihomo：…
- 依赖：…

下一步：回复要同步的编号（如「1,2」或「全部建议项」）以及需判断项的选择。
```

清单超过 15 条时，依赖更新按「安全更新 / Rust crate / npm」合并成行，只列包名和版本。
