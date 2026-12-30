#!/usr/bin/env bash
# One line per upstream commit in a revision range, with a first-pass
# classification against this fork's sync scope (../references/scope-rules.md).
# Read-only. Run from the repository root after fetching the upstream tag.
#
# Usage: upstream-commits.sh <base>..<head>
#
# Columns: sha | class | files=N | touched areas | missing upstream paths | subject
#   SYNC?  every path is in scope; still needs the already-ported check
#   SKIP   out of scope, or a release version bump / toolchain / lint / new locale
#   ASK    mixed, refactor, Mihomo kernel bump, or touches in-scope paths absent
#          locally (upstream moved code into crates this fork does not have)
# Changelog.md is metadata: shown under areas, never counted toward the class.
set -euo pipefail

{ git ls-files; echo '## END-TRACKED'; git log --reverse --format='@@ %h %s' --name-only "$1"; } | awk '
  function cls_of(p) {
    if (p == "Changelog.md") return "meta"
    if (p ~ /^(\.github|docs|\.devcontainer|scripts-workflow|template)\//) return "out"
    if (p ~ /^src\/(components|pages|ui|styles|locales|providers)\//) return "out"
    if (p ~ /^src-tauri\/gen\// || p ~ /^src-tauri\/(icons|images)\//) return "out"
    if (p ~ /^src-tauri\/(capabilities\/android\.json|tauri\.android\.conf\.json)$/) return "out"
    if (p ~ /^crates\/(tauri-plugin-android-vpn|clash-verge-i18n\/locales)\//) return "out"
    if (p ~ /^(android-core\/|scripts\/build-android\.mjs$)/) return "out"
    if (p ~ /\.md$/ || p ~ /^(renovate\.json|\.tool-versions|rust-toolchain\.toml)$/) return "out"
    if (p ~ /^src-tauri\/(resources|sidecar|capabilities)\//) return "ask"
    if (p ~ /^(src-tauri|crates|scripts|\.cargo)\//) return "in"
    if (p ~ /^src\/(hooks|services|utils|store|types)\//) return "in"
    if (p ~ /^(package\.json|pnpm-lock\.yaml|pnpm-workspace\.yaml|Cargo\.toml|Cargo\.lock|deny\.toml|Makefile\.toml|biome\.json|eslint\.config\.ts|tsconfig\.json|vite\.config\.mts|vitest\.config\.mts|knip\.json)$/) return "in"
    return "ask"
  }
  function flush() {
    if (sha == "") return
    cls = "ASK"
    if (subj ~ /^(Pre-Release|Release): /) cls = "SKIP(release-bump)"
    else if (subj ~ /update dependency (pnpm|node\.js) to/) cls = "SKIP(toolchain)"
    else if (subj ~ /add [A-Za-z]+ locale/) cls = "SKIP(new-locale)"
    else if (subj ~ /^chore\(lint\)/) cls = "SKIP(lint)"
    else if (subj ~ /sync [Mm]ihomo|[Mm]ihomo (changelog|内核)/) cls = "ASK(mihomo)"
    else if (subj ~ /^refactor/ && n >= 30) cls = "ASK(structural)"
    else if (subj ~ /^refactor/) cls = "ASK(refactor)"
    else if (missing > 0) cls = "ASK(missing=" missing ")"
    else if (in_n > 0 && out_n == 0 && ask_n == 0) cls = "SYNC?"
    else if (in_n == 0 && ask_n == 0) cls = "SKIP"
    else if (in_n > 0 && out_n > 0) cls = "ASK(mixed)"
    printf "%s | %s | files=%d |%s%s| %s\n", sha, cls, n, dirs, (miss_list == "" ? "" : " | missing: " miss_list), subj
  }
  !tracked_done {
    if ($0 == "## END-TRACKED") { tracked_done = 1; next }
    tracked[$0] = 1; next
  }
  /^@@ /{
    flush()
    sha = $2
    subj = substr($0, length("@@ " sha) + 2)
    n = 0; in_n = 0; out_n = 0; ask_n = 0; missing = 0; miss_list = ""; dirs = ""; split("", seen)
    next
  }
  NF {
    n++
    k = cls_of($0)
    if (k == "in") in_n++; else if (k == "out") out_n++; else if (k == "ask") ask_n++
    split($0, p, "/")
    area = (p[1] == "src" || p[1] == "src-tauri" || p[1] == "crates" || p[1] == "scripts") ? p[1] "/" p[2] : p[1]
    if (!seen[area]++) dirs = dirs " " area
    if (k != "out" && k != "meta" && !($0 in tracked)) {
      missing++
      if (missing <= 3) miss_list = miss_list (missing > 1 ? ", " : "") $0
      else if (missing == 4) miss_list = miss_list ", ..."
    }
  }
  END { flush() }
'
