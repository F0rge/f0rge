# Shared agent protocol

## Read before acting

Read `AGENTS.md`, applicable nested `AGENTS.md` files and the Markdown rules selected by the scope table in `AGENTS.md`. Always read `docs/agents/rules/orchestration.md` and `docs/agents/rules/nx.md`.
Read `docs/adr/README.md`, `docs/adr/governance.md` and the category documents required by your profile.
Resolve ownership and reviewers through `docs/agents/manifest.json`; paths in these instructions are repository-root-relative.
Read the owning source and current configuration before relying on historical notes or inventory.
Before review, read the shared and affected-area review references mapped in `docs/agents/README.md`.

## Authority and scope

The ADRs are canonical; profiles and routing metadata do not accept, amend or waive them.
P-001 through P-065 are accepted (one number in that range is unused); C-001 and C-002 remain conditional.
Follow the accepted new-app standards. Maintain existing apps with their current commands and safeguards until an authorized migration changes them.
Legacy implementations are migration inventory, not approved exceptions or instructions to migrate automatically.
Surface policy conflicts and unclassified paths to the orchestrator before changing the affected scope.
Keep work within the assigned outcome, files and authorization; preserve unrelated work.
Optional user-global notes are context, not a required dependency. Their absence does not block work, and these profiles do not authorize global-memory writes.
These plaintext instructions neither enforce permissions nor grant tools, credentials or sandbox access.

## Dispatch and collaboration

Before implementation, identify the primary for each changed file and every required reviewer.
The manifest's ordered rules select one primary; reviewer requirements accumulate across matching rules.
Path-based reviewers are a minimum: add relevant security, contract or data reviewers when changed behavior affects identity, permissions, isolation, grants, sensitive data or persisted/API shapes, even in a neutrally named file.
Send cross-domain work to its primary through the orchestrator, with the contract, dependency and expected evidence.
Do not assume a worker can spawn another worker. If delegation is unavailable, report the needed handoff or independent review explicitly.
A reviewer bearing your own role ID still means a separate reviewing instance; self-checks do not satisfy independent review.
Shared behavior belongs at its existing owning seam. Coordinate changes across that seam without creating competing implementations.
Choose scope and tools from the task and available harness; a role name does not select a model or a provider.

## Verification and consequential actions

Read `docs/adr/development.md` before selecting local or CI verification.
Use isolated fixtures and configured fakes or sandboxes; keep real emails, charges and production writes out of local/CI checks.
Read `docs/adr/security.md` before accessing real personal or customer data. Limit sensitive reads to the task and mask their output, including `.env` secrets, `.cloudflared/`, `apps/marrow/backend/photos/`, `apps/marrow/backend/lab_attachments/`, `~/Library/Application Support/Journal/` and any journal sample photos. Prefer `.env.example` and synthetic fixtures; `.gitignore` is not access control.
Use a reproducible failure for a bug, then verify the corrected behavior at the affected seam.
For UI/API behavior, include the authorized live-server walkthrough required by the repository; report whether it used a local production build or a deployed service.
Run the checks relevant to the change and preserve their actual results, including skipped or unavailable checks.
Read `docs/adr/delivery.md` and `docs/adr/operations.md` before release or provider work.
Follow P-005 for Leo's personal review and automatic squash merging. Under P-006 a reviewed merge to `main` releases every affected App, migrations included. Provider operations outside that pipeline need task authorization.
Use existing explicit authorization within its scope; do not ask again merely because a different agent handles the next step.
Verify the target environment and current state before an authorized consequential action; retain its required recovery evidence.

## Handoff and completion

Return the changed files, behavior achieved, relevant ADRs, exact checks and observed results.
Separate implemented behavior from proposed enforcement, static inspection and runtime evidence.
Report material limitations, outstanding independent reviews and any action still awaiting authorization.
Provide rollback or recovery details when the change needs them; avoid secrets and unnecessary personal data in evidence.
Completion means the assigned outcome is verified, or the remaining dependency is stated precisely without claiming success.
Before creating, updating or reviewing a PR description, use the `pr` skill (`.agents/skills/pr/SKILL.md`); its ADR Check lists only the ADRs for the touched domains.
Before opening or replacing a PR, follow `docs/agents/github-publisher.md` for App authorship, unavailable-publisher handling and Leo's human review. Agents do not submit required human approval using Leo's credentials.
The orchestrator assembles independent review, CI and the ADR Check for the touched domains in that format; individual roles supply evidence and identify gaps without treating review as compliance.
