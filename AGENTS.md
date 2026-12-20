# F0rge — Agent Instructions

This is the repository entry point for Codex and Claude Code. Before planning or implementation, read the [agent guide](docs/agents/README.md) and [shared protocol](docs/agents/protocol.md). The [routing manifest](docs/agents/manifest.json) is the single source for repository role assignments; it is a repo convention, not a native agent loader.

Personal Nx monorepo for Marrow, Firstout, DasKasas storefront, Environment Monitor, and Airflow.

## Canonical decisions

Accepted and conditional decisions in [`docs/adr/README.md`](docs/adr/README.md) are canonical. The planning Page is not a second policy copy.

New apps use the accepted stack in that index: Rust, Actix Web, Diesel, PostgreSQL, standalone React, strict TypeScript, Vite, actual Primer, and TanStack Query, Router, and Form. `C-001` and `C-002` stay conditional. Apps already in this repo are legacy migration inventory, not approved exceptions, and these records do not migrate them.

Review and automatic squash merging follow [P-005](docs/adr/governance.md#p-005). A reviewed merge to `main` with CI passing releases every affected App ([P-006](docs/adr/governance.md#p-006)). CI/CD does not enforce ADR compliance; the reviewer decides ([P-004](docs/adr/governance.md#p-004)). Provider operations outside the pipeline require their own task authorization.

## Stack

New apps follow [`docs/adr/README.md`](docs/adr/README.md). The list below is the legacy Marrow app as it exists today, not the new-app standard and not an approved exception.

- Legacy backend: FastAPI + async SQLAlchemy + Postgres (asyncpg) — Python 3.11
- Legacy frontend: Next.js 16 + React 19 + Tailwind 4 + the current `@f0rge/ui` kit (shadcn-style, not Primer)
- Auth today: JWT in `ht_session` httpOnly cookie (email + password). This is one app's private-person mode, not a repo-wide vendor choice.
- Host: Railway, with API, worker, MCP and frontend services plus Postgres, Redis and a photo bucket.

## Environments

Marrow uses Railway project **Marrow** (`a633a271-…`; older records call it `zoological-fulfillment`). The database service is **Postgres** (`d76d2b40-…`). These identifiers are inventory; verify current provider state before operations. Do not use a `develop` branch workflow. A remote `develop` ref may still exist and is not an approved branch (see [Git flow](#git-flow-trunk-based-main-only)).

### Production (`main`)

| Component | Railway service | URL |
|---|---|---|
| API + worker | `marrow-api` / `marrow-worker` | https://api.marrow-health.com |
| MCP | `marrow-mcp` | https://mcp.marrow-health.com |
| Frontend | `marrow-frontend` | https://marrow-health.com |
| Postgres | `Postgres` (`d76d2b40-…`) | via `DATABASE_URL` |
| Redis | `Redis` | via `REDIS_URL` |
| Photos | bucket `photos` | via `AWS_*` / `BUCKET_NAME` |

Service names, health paths, the migration command and start commands live in the deploy blocks of `apps/marrow/backend/project.json` and `apps/marrow/frontend/project.json`. See [CI/CD](#cicd), [`docs/agents/rules/infra.md`](docs/agents/rules/infra.md), [`apps/marrow/backend/docs/railway_env.md`](apps/marrow/backend/docs/railway_env.md).

## apps/environment-monitor

Room sensor dashboard on the Pi (Coolify). Backend port 5001, frontend port 5000. SQLite stays `/app/data/readings.db` on volume `environment-monitor_sensor_data`. See [apps/environment-monitor/AGENTS.md](apps/environment-monitor/AGENTS.md). Public repo: never commit the sensor DB, CSV exports, or `.env`.

## apps/nib

Nib is a personal macOS SwiftUI app that transcribes a handwritten bullet journal, governed by ADR [P-065](docs/adr/frontend.md#p-065) (Apple-platform apps: SwiftUI, local SQLite, no Host). Nx project `nib` (`platform:swift`, `scope:nib`); CI builds and tests it on a macOS runner and it has no CD, so it is not in the App table below. Plain SwiftPM: run `swift build|test|run` from `apps/nib` with `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`. To use it, run `npx nx run nib:install` once (and after pulling changes), then open Nib from Raycast, Spotlight or Launchpad. See [apps/nib/AGENTS.md](apps/nib/AGENTS.md). Never commit journal photos, transcripts or the database; fixtures are synthetic.

## apps/firstout

For Firstout changes, branch from the current `origin/main` and open the pull request against `main`.

Furniture retailer back office. Nested [`apps/firstout/AGENTS.md`](apps/firstout/AGENTS.md). **Own Railway project** — do **not** add Firstout services, Postgres, or buckets to the Marrow project (`a633a271-…`). Live hosts (tracking `main`): https://firstout.co.za and https://api.firstout.co.za (`/docs` for Swagger). Local ports `:8003` / `:3003` / Postgres `:5433`. Its backend is Rust (Actix Web, Diesel). Its existing UI uses IBM Carbon rather than `@f0rge/ui`; this is legacy inventory, not an approved exception to the Primer ADR.

## apps/storefront

DasKasas public storefront and Medusa commerce service. Nx projects: `daskasas-web` and `daskasas-commerce`; source remains under `apps/storefront/`. Railway project `DasKasas`, environment `production`, services `storefront` and `storefront-commerce`; its App name in the pipeline is `daskasas`. Keep its data and infrastructure separate from Firstout and Marrow. See [`apps/storefront/README.md`](apps/storefront/README.md).

## Git flow (trunk-based, main only)

Do not open a `develop` branch workflow. A remote `develop` ref may still exist; it is not an approved long-lived branch. Pull requests go to `main`. Follow P-005 for review/merge. A merge is a Release of every App it affects (P-006).

- **Trunk-based development.** Everyone integrates into `main` continuously.
- **Short-lived feature branches off `main`.** Name them `<type>/<short-kebab-description>`, where type is `feat`, `fix`, `chore`, `docs`, `refactor`, `test`, or `hotfix` (for example `feat/peach-policy-pages`, `fix/tour-last-step`). Agent-created branches (Codex or Claude Code) use `codex/<short-kebab-description>`, the only namespace the PR publisher accepts. Branch from up-to-date `origin/main`; keep a branch to a few days and one concern.
- **PRs into `main` only.** Never open a PR against `develop` or any other branch. The `merge-gate` check must be green before merge.
- **Automatic squash merge** follows P-005 after Leo's review and all GitHub requirements pass, unless the task withholds merge authorization. Use a clean conventional-commit title (`feat(scope): …`). Delete the branch after merge.
- **A merge to `main` goes to production.** CI on `main` releases every affected App to its Host. Do not merge what should not be live.
- **No long-lived branches.** No `develop`, `staging`, `release/*`, or per-environment branches. Rebase or merge `origin/main` into your branch to stay current; never merge another feature branch into yours.
- **Hotfixes are just PRs into `main`** (`hotfix/<desc>` or `fix/<desc>`), same CI and squash merge.
- Never force-push `main`. Force-pushing your own feature branch is fine when needed.

- Hostnames or Railway environments still *named* `develop`, `app-dev`, or `api-dev` in committed files are historical names. They do not authorize a `develop` branch workflow.

## CI/CD

Two workflows, read top to bottom. Terms (Project, App, Host, Artifact, Release) are defined in [the Delivery glossary](.github/CONTEXT.md).

- **CI** ([`ci.yml`](.github/workflows/ci.yml)): a plan job asks Nx what is affected. Language jobs (Python, TypeScript, Rust, Swift) run only when their language is affected. The Swift job runs `apps/nib/scripts/swift.sh` build, test and bundle directly on a macOS runner, without `nx affected`. Alongside them, one image job per affected App builds each deployable Project's Artifact, starts it and calls its health endpoint. `merge-gate` is the single required check; when it passes it marks the tested tree, and `main` skips the language jobs when every new commit's tree is already marked. No browser e2e in CI.
- **CD** ([`cd.yml`](.github/workflows/cd.yml)): the last job of CI on `main`. One job per affected App releases that commit's Artifacts to its Host, migrations first. On failure, CD attempts to restore the previous images and fails the run. If Firstout’s frontend deployment is unresolved, recovery can leave the promoted API running. See [P-054](docs/adr/operations.md#p-054).
- **Per Project**: a deploy block in `project.json` (`metadata.deploy`) names the Host and its services. `node .github/deploy/deployables.mjs` lists every App.
- **By hand**: `gh workflow run cd.yml -f app=<app> -f commit=<sha>`. Details and accepted ceilings: [`.github/deploy/README.md`](.github/deploy/README.md).

| App | Host | Deployable Projects |
|---|---|---|
| `firstout` | Railway | `firstout-backend`, `firstout-frontend` |
| `marrow` | Railway | `marrow-backend`, `marrow-frontend` |
| `daskasas` | Railway | `daskasas-commerce`, `daskasas-web` |
| `envmon` | Pi (Coolify) | `environment-monitor-backend`, `environment-monitor-frontend` |

Airflow runs on the Pi outside this pipeline.

## Running locally

Postgres (pgvector) via Docker; backend and frontend in separate terminals:

```bash
docker start ht-postgres 2>/dev/null || docker run -d --name ht-postgres \
  -e POSTGRES_USER=health -e POSTGRES_PASSWORD=health -e POSTGRES_DB=health \
  -p 5432:5432 pgvector/pgvector:pg16

cd apps/marrow/backend && uv run uvicorn app.main:app --port 8000 --reload   # :8000
cd apps/marrow/frontend && npm run dev                                      # :3000, proxies /api/* → :8000
```

For clean-checkout secrets, migrations and safe test fixtures, read [Marrow local setup](docs/agents/marrow-local-setup.md).

## Key Paths

- Backend API: http://localhost:8000/api/v1
- Frontend: http://localhost:3000
- Shared libs: `libs/backend/{core,db,storage,testing}/`, `libs/ui/`
- Database: Railway PostgreSQL with pgvector in deployed envs; local tests use disposable Postgres via `testcontainers` (see `apps/marrow/backend/tests/conftest.py`). `DATABASE_URL` must use asyncpg driver, e.g. `postgresql+asyncpg://...`.
- Photo storage: Railway Buckets in deployed envs; `apps/marrow/backend/photos/` locally

## Shared libraries

Canonical reference for what lives in `libs/` and the non-duplication mandate. See also [`docs/agents/rules/shared-libs.md`](docs/agents/rules/shared-libs.md).

| Lib | Import | Contents | Mandate |
|-----|--------|----------|---------|
| `libs/backend/core` | `f0rge_core` | Domain exceptions, `register_exception_handlers` | Import only — never re-implement |
| `libs/backend/db` | `f0rge_db` | Engine/session/get_db factories, auth context, RLS mechanism, `unit_of_work`, `BaseCRUD`, mixins | Import only — never re-implement |
| `libs/backend/storage` | `f0rge_storage` | Object storage client, `resize_image` | Import only — app wires settings |
| `libs/backend/testing` | `f0rge_testing` | pgvector testcontainer, savepoint session fixtures | Dev dep only |
| `libs/ui` | `@f0rge/ui`, `@f0rge/ui/api`, `@f0rge/ui/forms` (when present) | 12 shadcn primitives, `cn`, hooks, API client, `FetchError`; Storybook catalogue | All UI primitives from lib; shadcn adds land in `libs/ui` |

Resolve each changed library path through the [routing manifest](docs/agents/manifest.json); this inventory does not assign ownership.

**Stays in marrow (deliberately):** shared `Base` instance, `USER_OWNED_TABLES`, LLM/prompts, domain schemas, `CatalogItemCRUD`, `use-autosave-entry`, brand tokens (`--marrow-*`).

**Never create a root `uv.lock`** — `@nxlv/python` silently flips to workspace mode. Always `uv --project <dir>`.

## Conventions

- Python: ruff for linting/formatting, target Python 3.11
- Use `from __future__ import annotations` in all Python files
- Existing Marrow frontend conventions: TypeScript strict, Tailwind for styling; primitives from `@f0rge/ui`; forms from `@f0rge/ui/forms`; token skins in app CSS; Storybook is the catalogue — see `docs/agents/rules/ui-kit.md`. New apps follow the Primer ADR; preserve each legacy app until an approved migration.
- API prefix: /api/v1
- Marrow auth cookie name: ht_session

## Nx conventions

Always-on agent policy: [`docs/agents/rules/nx.md`](docs/agents/rules/nx.md). Agent review checklist: [`docs/agents/review-checklist.md`](docs/agents/review-checklist.md). New apps/libs need `project.json` + `platform:` tags; CI's plan job turns `nx affected` into language booleans and the affected-Apps matrix; OpenAPI via `marrow-frontend:codegen:check`; Playwright locally via `nx run …:e2e`.

Before adding a Rust crate, follow [Rust/Nx registration](.github/rust/README.md): Cargo projects need `platform:rust`, checked targets and dependency mappings. Build/test plumbing alone does not prove app or release compliance.

## Project rules

Read the applicable Markdown rules explicitly before planning or changing files. These are repository instructions reached through this entry point; the [shared protocol](docs/agents/protocol.md) defines the bootstrap.

| Rule | Scope |
|------|-------|
| [orchestration](docs/agents/rules/orchestration.md) | Always — coordinator delegation and independent review |
| [nx](docs/agents/rules/nx.md) | Always — Nx registration, cache, affected CI, boundaries |
| [shared-libs](docs/agents/rules/shared-libs.md) | `libs/**` — shared library conventions |
| [backend](docs/agents/rules/backend.md) | `apps/marrow/backend/**/*.py`, migrations |
| [frontend](docs/agents/rules/frontend.md) | `apps/marrow/frontend/**/*.tsx`, `apps/marrow/frontend/**/*.ts` |
| [ui-kit](docs/agents/rules/ui-kit.md) | `libs/ui/**`, `apps/**/frontend/**` — design-system imports, tokens, primitives |
| [infra](docs/agents/rules/infra.md) | `.github/**`, deploy blocks in `**/project.json`, `**/Dockerfile`, `**/docker-entrypoint.sh`, `**/docker-compose*.yml` |
| [qa-gate](docs/agents/rules/qa-gate.md) | Before preparing any PR or verifying a feature; tests, `libs/**`, workflows |
| [data-pipelines](docs/agents/rules/data-pipelines.md) | `apps/marrow/backend/scripts/**`, `apps/marrow/backend/data/**` |

Read the nested `AGENTS.md` files that apply to the changed paths (for example `apps/firstout/AGENTS.md` and `libs/ui/AGENTS.md`). A generated Codex or Claude Code profile does not load scoped rules automatically; read the files selected by the table above.

## Sub-agents

The coordinator assigns a named `f0rge-` primary and independent reviewers to each work chunk before implementation. Resolve repository-relative paths with `node scripts/agents/agents.mjs route <path...>` and follow the [shared protocol](docs/agents/protocol.md). Unknown paths need explicit classification. Specialists complete their assigned slice and request cross-domain work or review through the coordinator; an ordinary specialist plan does not require recursive delegation. See [orchestration](docs/agents/rules/orchestration.md).

## Creating issues

Write specs and issues with Matt Pocock's `to-spec` and `to-tickets` skills (`.agents/skills/`); tracker conventions are in the [issue tracker guide](docs/agents/issue-tracker.md).

## Shipping features

Use a short-lived branch and a pull request into `main`. Follow P-005 for review/automatic squash merging. The merge releases every App the change affects (P-006).

Before creating, updating or reviewing a PR description, use the [`pr` skill](.agents/skills/pr/SKILL.md): Matt Pocock's template plus an ADR Check of only the touched domains (`node scripts/agents/agents.mjs adrs <changed files>`).

Before opening or replacing a PR, follow [the GitHub publisher guide](docs/agents/github-publisher.md): use the configured App for authorship and leave required human approval to Leo. An unavailable publisher is not permission to fall back to a personal account.

## PR review context

Review playbooks live in `docs/agents/review-context/`. Read `_shared/*.md` plus the existing area playbooks selected by the [agent guide's review-reference mapping](docs/agents/README.md). Their historical filenames remain stable; they are review references, not another ownership map or proof of automatic loading.

Read the [agent PR review checklist](docs/agents/review-checklist.md) explicitly. It holds Nx gates and legacy UI kit import bans; area playbooks point to it instead of depending on an external review bot.

## Task learnings

Return verified reusable findings in the handoff. Repository roles do not require user-global profiles or memory files. Changing global instructions or persistent memory requires a separate explicit user instruction.

## Agent skills

### Issue tracker

GitHub Issues on `F0rge/f0rge` via `gh`. See `docs/agents/issue-tracker.md`.

### Triage labels

Canonical five: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Multi-context: root [`CONTEXT-MAP.md`](CONTEXT-MAP.md) lists the contexts. Today that is Delivery ([`.github/CONTEXT.md`](.github/CONTEXT.md)); app contexts are added when their terms are settled. See `docs/agents/domain.md`.
