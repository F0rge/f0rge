# Architecture decision records

This index is the repo copy of the 7 November 2026 register, plus `P-065` accepted by Leo on 28 November 2026: 64 accepted decisions (`P-001`–`P-065`, one number in that range unused) and 2 conditional selections (`C-001`, `C-002`). The IDs are the temporary register IDs. They are not older ADR numbers.

These files become the canonical decisions after review, approval, and merge. Until then they are the proposal in this pull request. The planning Page remains a planning aid and is not a second policy copy.

## Provenance

The decisions were reconstructed from the 7 November 2026 architecture conversation and durable-memory recall. A transcript search in that research pass did not return the original conversation. Governance, some auth and accessibility items, and some operational details rely on the parent-provided history where memory had no matching fact. This is not a claim that every earlier acceptance was re-read as a verbatim quote. Later explicit approvals override older memory. Do not treat this file as independently verified original minutes.

## How to read a record

- **Accepted** is agreed policy. It is not a statement that the repo already works that way.
- **Conditional** is not accepted policy. Do not make it mandatory.
- **Proposed enforcement** names a check that is not installed. Do not describe it as CI.
- **Static evidence** is what a read-only look at `f155a2ba` found. It is not a live Railway, Coolify, Pi, or database grant check.
- **Approved exception.** [P-046](delivery.md#p-046) permits digest pinning for Firstout API and frontend images. Legacy apps remain migration inventory.

## New work versus what is already here

New apps use the accepted stack: Rust and Actix Web for HTTP, Diesel for PostgreSQL, PostgreSQL as the database, a standalone React frontend with strict TypeScript, Vite, actual Primer, TanStack Query, TanStack Router, and TanStack Form. Shared UI bricks are Primer components, not a lookalike. Follow [P-005](governance.md#p-005) for Leo's review and automatic squash merging; a reviewed merge releases the affected Apps ([P-006](governance.md#p-006)). Every PR includes the ADR Check for its touched domains required by P-003, written with the [`pr` skill](../../.agents/skills/pr/SKILL.md). The table below is the decision index, not a compliance assessment. ADR compliance is judged in review, not by CI ([P-004](governance.md#p-004)).

The Firstout backend is Rust since December 2026 ([its record](../../apps/firstout/docs/adr/0011-rust-backend.md)). The other apps already in the tree — Marrow, the Firstout frontend, environment-monitor, DasKasas storefront, Airflow, and the Swift iOS client — keep their current commands and safety rules. Their Python, Next.js, Medusa, Carbon, shadcn, Mantine, and SQLite files are legacy inventory. They are not approved exceptions and they are not migrated by these records.

New native macOS or iOS apps follow [P-065](frontend.md#p-065) instead: SwiftUI, optionally local SQLite, and Primer's design tokens.

`C-001` (generated Zod from a Rust contract into TanStack Form) and `C-002` (Vitest, Storybook browser tests, Playwright journeys) stay conditional.

## Open choices

These are not decisions. Do not invent a selection.

- Airflow executor and capacity. Hosting is decided (20 November 2026): Airflow lives on the Pi and Railway Apps reach it over a secure connection. That decision gets its own record in a separate change; bringing Airflow under Coolify and into the pipeline is a follow-up. Namespaces, pools, and experimental multi-team mode are not hard tenant isolation; that limit is recorded on `P-060`, not as a new decision.
- The mechanism of the secure connection between Railway Apps and Airflow on the Pi. Do not share app databases to solve that.
- Airflow bundle packaging and whether a git bundle pin also pins helpers, the Rust API, or retained inputs. It does not.
- Durable queue and the lighter scheduler. Apalis was a candidate, not a standard. Diesel transaction participation is unproven because Diesel is not in the tree.
- Repo-wide permission library. RBAC plus ABAC and the two auth modes are accepted. Personal apps may choose Cloudflare Access email-code login; multi-user apps may choose Clerk (15 November update to P-035). Neither is mandatory for every app.
- Contract and client generator. Rust definitions stay authoritative. Zod stays conditional.
- Package-manager choice, tool versions, and Dependabot versus Renovate. Nx remains the current monorepo tool. The register does not select a new build orchestrator.
- Numeric runtime, freshness, memory, retry, retention, backup, and recovery targets. Numbers already in scripts are not approvals.

## Release and checklist

Review and merging follow [P-005](governance.md#p-005). A reviewed merge to `main` with CI passing releases every affected App to its Host, migrations included, with no per-release approval ([P-006](governance.md#p-006), [P-020](data.md#p-020)). How: [the deploy page](../../.github/deploy/README.md). Provider operations outside the pipeline require explicit task authorization.

Every pull request into `main` includes an ADR Check for the domains it touches (P-003): the [`pr` skill](../../.agents/skills/pr/SKILL.md) lists the IDs that `node scripts/agents/agents.mjs adrs <changed files>` prints, each with a compliance status and reason. It is information for the reviewer. CI does not enforce ADR compliance (P-004); the reviewer decides.

## Index

| ID | Short title | Status | Decision | Record |
| --- | --- | --- | --- | --- |
| P-001 | Canonical ADRs | Accepted | Repo-wide ADRs are authoritative. AGENTS.md points to them; no drifting policy copies. | [P-001](governance.md#p-001) |
| P-002 | Default stack and migrations | Accepted | One default stack, exceptions approved by Leo. Apply new standards to new apps first; migrate existing apps gradually. | [P-002](governance.md#p-002) |
| P-003 | ADR assessment on every PR | Accepted | Every PR to main includes an ADR Check for the domains it touches, with statuses and justified exceptions. | [P-003](governance.md#p-003) |
| P-004 | Reviewer judges ADR compliance | Accepted | ADR compliance is not enforced by CI/CD; the reviewer decides. Cheap guards that catch real breakage stay. | [P-004](governance.md#p-004) |
| P-005 | Human review and automatic squash merge | Accepted | Independent review and CI; Leo alone supplies required code-owner review, then native GitHub squash auto-merge follows protected-main requirements unless the task withholds merging. | [P-005](governance.md#p-005) |
| P-006 | Every App released on merge | Accepted | Every App is released automatically after a reviewed merge to `main` with CI passing; no per-release approval. | [P-006](governance.md#p-006) |
| P-007 | Repository agent profiles | Accepted | Codex and Claude Code are the supported repository coding harnesses, with one canonical source generating identical role profiles and skill links. | [P-007](governance.md#p-007) |
| P-008 | Brief and mockup before substantial work | Accepted | Before an app or substantial feature: agree a short brief, testable outcomes and clickable mockup with Leo. | [P-008](product.md#p-008) |
| P-009 | Design all user states | Accepted | Design and test loading, empty, error, denied, success and edit-conflict states. | [P-009](product.md#p-009) |
| P-011 | Rust backends | Accepted | Rust for new backends; transition existing Python/FastAPI backends gradually. | [P-011](backend.md#p-011) |
| P-012 | Actix Web HTTP framework | Accepted | Actix Web is the default Rust HTTP framework, not Axum. | [P-012](backend.md#p-012) |
| P-013 | Diesel PostgreSQL ORM | Accepted | Diesel is the PostgreSQL ORM; asynchronous integration is the planned direction. | [P-013](backend.md#p-013) |
| P-014 | Layered app architecture | Accepted | Layer each app into handlers, business services and database access; add domain modules where useful. No microservices by default; API and app jobs reuse business services. | [P-014](backend.md#p-014) |
| P-015 | Shared Rust plumbing | Accepted | Small shared Rust plumbing libraries; app-specific business rules, database models and migrations stay app-local. | [P-015](backend.md#p-015) |
| P-016 | PostgreSQL by default | Accepted | PostgreSQL is the default database for new apps. | [P-016](data.md#p-016) |
| P-017 | App-owned data and APIs | Accepted | Each app owns its data. Other apps and Airflow use approved APIs, never direct cross-app database reads/writes. | [P-017](data.md#p-017) |
| P-018 | Separate app databases on Pi | Accepted | On Pi, one PostgreSQL cluster with separate app databases and restricted app logins. | [P-018](data.md#p-018) |
| P-019 | Separate Railway projects | Accepted | On Railway, each app keeps its own project and PostgreSQL service; no giant shared F0rge app project. | [P-019](data.md#p-019) |
| P-020 | Migrations as the pre-release step | Accepted | Migrations run unattended as the Host's pre-release step for every App; no approval and no backup check. | [P-020](data.md#p-020) |
| P-021 | Rust contracts and generated clients | Accepted | Rust endpoint/request/response definitions are authoritative; generate the API contract and typed React clients, with compatibility checked in CI. | [P-021](api.md#p-021) |
| P-022 | Shared API errors | Accepted | Shared API error format and shared frontend handling for field errors, permission failures and edit conflicts; no internal debug-detail leaks. | [P-022](api.md#p-022) |
| P-023 | Standalone React frontend | Accepted | Standalone React frontend; Rust owns the backend. | [P-023](frontend.md#p-023) |
| P-024 | Strict TypeScript | Accepted | Strict TypeScript for React apps and shared frontend packages. | [P-024](frontend.md#p-024) |
| P-025 | Vite tooling | Accepted | Vite is the default frontend development/build tool. | [P-025](frontend.md#p-025) |
| P-026 | Primer design system | Accepted | Use actual Primer as the single shared design system, not merely a similar appearance. | [P-026](frontend.md#p-026) |
| P-027 | Primer tokens and accessible themes | Accepted | Default Primer tokens unless Leo specifies a custom theme; custom themes retain accessibility. | [P-027](frontend.md#p-027) |
| P-028 | Shared UI bricks | Accepted | Share reusable UI bricks repo-wide, not app-specific screens/business rules. | [P-028](frontend.md#p-028) |
| P-029 | Storybook catalogue | Accepted | Storybook is the place to inspect and test shared UI bricks. | [P-029](frontend.md#p-029) |
| P-030 | TanStack Query and generated clients | Accepted | TanStack Query around generated API clients is the standard server-data approach. | [P-030](frontend.md#p-030) |
| P-031 | TanStack Router | Accepted | TanStack Router is the default router. | [P-031](frontend.md#p-031) |
| P-032 | TanStack Form and Primer adapters | Accepted | TanStack Form with shared, tested Primer adapters. | [P-032](frontend.md#p-032) |
| P-033 | Authoritative backend validation | Accepted | Frontend validation helps the user; Rust validates authoritatively. Keep both coherent without assuming business/permission rules can all be generated. | [P-033](api.md#p-033) |
| P-034 | Accessibility: WCAG 2.2 AA | Accepted | WCAG 2.2 AA target, with automated checks plus keyboard and screen-reader checks on core journeys. | [P-034](frontend.md#p-034) |
| P-035 | Private and customer auth modes | Accepted | Personal apps may use Cloudflare Access email-code login; multi-user apps may use Clerk. | [P-035](security.md#p-035) |
| P-036 | Verified identity adapters | Accepted | Use shared verified identity adapters; backend identity must be trustworthy. | [P-036](security.md#p-036) |
| P-037 | RBAC and ABAC permissions | Accepted | Combine RBAC and ABAC as needed through shared permission mechanisms; backend checks are authoritative and tenant-scoped. | [P-037](security.md#p-037) |
| P-038 | Tenant isolation | Accepted | Keep personal apps simple; enforce organization data isolation when agreed scope includes multiple customer organizations. | [P-038](security.md#p-038) |
| P-039 | Task-scoped real-data access | Accepted | Development agents may read real personal/customer data only when needed for the assigned task, read-only and with sensitive fields masked. | [P-039](security.md#p-039) |
| P-040 | One-command local startup | Accepted | One standard command starts the full app locally with database and safe seed data. | [P-040](development.md#p-040) |
| P-041 | Full local app and CI testing | Accepted | Agents build/test the entire app locally; CI runs automated tests. No hosted preview/staging environment is required. | [P-041](development.md#p-041) |
| P-042 | Safe external-service testing | Accepted | Local/CI external services use fakes or sandboxes: no real emails, charges, paid-service side effects or production writes. | [P-042](development.md#p-042) |
| P-043 | Tests use the actual database engine | Accepted | Test against the actual chosen database engine, not a convenient substitute. | [P-043](development.md#p-043) |
| P-044 | Reviewed dependency upgrades | Accepted | Shared dependency upgrades are reviewed and tested against affected apps; no silent production upgrades. | [P-044](development.md#p-044) |
| P-045 | Host recorded per Project | Accepted | No release tags. The Host is recorded once per deployable Project in its `project.json` deploy block; release history is the App's GitHub environment. | [P-045](delivery.md#p-045) |
| P-046 | Artifacts built once in CI | Accepted | CI builds each Artifact once. Releases use commit tags. Firstout also pins API and frontend digests. Artifacts are public unless a build needs a secret. | [P-046](delivery.md#p-046) |
| P-047 | Approved host migration | Accepted | Moving an app between Pi and Railway needs explicit migration, cutover and recovery approval. | [P-047](delivery.md#p-047) |
| P-048 | Coolify pulls on the Pi | Accepted | Coolify is the Pi's managed puller; no custom release agent and no routine agent SSH for Releases. | [P-048](delivery.md#p-048) |
| P-049 | Protected gateway and origins | Accepted | One protected gateway with app subdomains; block origin bypass. | [P-049](delivery.md#p-049) |
| P-050 | Standard app domains | Accepted | Default domain is <app-folder>.leo-figueiredo.com under a standard naming rule; other domains need Leo approval. | [P-050](delivery.md#p-050) |
| P-051 | Health checks and visibility | Accepted | Health checks and operational visibility are mandatory on Pi and Railway. | [P-051](operations.md#p-051) |
| P-052 | Logs and resource limits | Accepted | Both hosts require useful logs and resource limits. | [P-052](operations.md#p-052) |
| P-053 | Managed secrets | Accepted | Use managed secrets; keep credentials and sensitive data out of source and exposed logs. | [P-053](operations.md#p-053) |
| P-054 | Backups, recovery and automatic rollback | Accepted | Backups, tested restoration and recovery procedures on both hosts; a failed Release puts each service back on the image it ran before. | [P-054](operations.md#p-054) |
| P-055 | Rust jobs and Python orchestration | Accepted | Rust owns APIs, business logic and durable app jobs; lighter schedulers for isolated timed work; Airflow for coordinated multi-step workflows. Python may provide thin orchestration. | [P-055](workflows.md#p-055) |
| P-056 | Transactional queue or outbox | Accepted | When state changes and pending work must happen together, use a proven transactional local queue or a cross-system outbox, with safe retries. | [P-056](workflows.md#p-056) |
| P-057 | Safe retries and ambiguous outcomes | Accepted | Repeat-safe operations, bounded transient retries, and status checks/manual review for ambiguous external outcomes. | [P-057](workflows.md#p-057) |
| P-058 | Approval for consequential reruns | Accepted | Historical reruns require separate approval for consequential external actions. | [P-058](workflows.md#p-058) |
| P-059 | App-local DAGs and shared orchestration | Accepted | App DAGs/tests stay app-local; small shared Python orchestration package; explicit platform cross-app workflows separate from deployment configuration. | [P-059](workflows.md#p-059) |
| P-060 | Airflow trust and isolation | Accepted | Share Airflow for mutually trusted apps; separate deployments for security/reliability exceptions. Railway app projects stay separate. Airflow metadata has separate DB/credentials; tasks use scoped app APIs. | [P-060](workflows.md#p-060) |
| P-061 | Workflow concurrency and timeouts | Accepted | Per-workflow concurrency, resource pools where needed, timeouts, explicit overlap rules and historical-rerun limits; stronger isolation where necessary. | [P-061](workflows.md#p-061) |
| P-062 | Workflow ownership and recovery | Accepted | Each workflow has an owner, runtime/freshness expectations and safe recovery procedure. Actionable failures go to owner; important unresolved issues escalate through Chief of Staff to Leo. | [P-062](workflows.md#p-062) |
| P-063 | Small workflow messages and retained data | Accepted | Exchange small IDs/statuses; durable data remains app-owned behind authorized interfaces. Retain inputs/outputs long enough for required retries/reruns. | [P-063](workflows.md#p-063) |
| P-064 | Versioned inputs and reproducible replay | Accepted | Record input references, data periods and workflow/processing versions. Distinguish original replay from new recalculation; report exact replay unavailable when necessary. | [P-064](workflows.md#p-064) |
| P-065 | Native Apple-platform apps | Accepted | New native macOS/iOS apps use SwiftUI; a single-user, on-device app may use local SQLite and has no Host, so P-006, P-016, P-020 and the Host records do not apply; it migrates on open. Primer through its design tokens; accessibility, local build and macOS CI apply. | [P-065](frontend.md#p-065) |
| C-001 | Generated Zod forms (conditional) | Conditional | Generated Zod runtime validation is the proposed frontend direction, only after proving Rust-contract → TanStack Form integration. | [C-001](frontend.md#c-001) |
| C-002 | Frontend test tools (conditional) | Conditional | Proposed test standard: Vitest for logic; Storybook real-browser shared UI tests; Playwright critical whole-app journeys against production builds. React Testing Library selectively, subject to repo compatibility. | [C-002](frontend.md#c-002) |

