# Releasing

A reviewed merge to `main` with CI passing releases every App the change affects ([P-006](../../docs/adr/governance.md#p-006)). Terms (Project, App, Host, Artifact, Release): [glossary](../CONTEXT.md).

[`ci.yml`](../workflows/ci.yml) builds and health-checks one Artifact per deployable Project and, on `main`, pushes it as `ghcr.io/f0rge/<nx project>:<commit sha>`. On `main` the language tests are skipped when every new commit's tree already passed `merge-gate`, usually in its pull request. Images build alongside the tests and reuse layers written by `main` to `ghcr.io/f0rge/<nx project>:buildcache` when the Docker engine supports it. The last job calls [`cd.yml`](../workflows/cd.yml), which runs one job per affected App in the GitHub environment named after the App. That job runs `deploy.mjs`.

## The two programs

- **`deployables.mjs`** lists what can be released. It finds every `project.json` with a deploy block and groups the Projects by their `scope:<app>` tag. `node .github/deploy/deployables.mjs` prints the list. It fails when an App mixes Hosts or a deployable Project has no scope tag.
- **`deploy.mjs --app <app> --commit <sha>`** releases every service of the App at that commit, services with a `preDeployCommand` first, and waits for each to become healthy.
  - Railway: sets the service's image, health path, pre-deploy and start command, and triggers a deployment. Railway's own health check decides success. Railway keeps the old deployment running until then, so two versions run side by side for a moment. Firstout's Python↔Rust transition uses [a separate writer fence](../../apps/firstout/backend/db/README.md#going-back-to-python) within this Release path. The workflow uses the App's project token. Firstout uses `FIRSTOUT_RAILWAY_TOKEN`; other Railway Apps use `RAILWAY_TOKEN`.
  - Pi: sets the image tag on the Coolify "Docker image" application with the service's name and triggers a deployment. Needs `COOLIFY_URL` and `COOLIFY_TOKEN`. `preDeployCommand` and `startCommand` are refused on a Pi service. Coolify's own Healthcheck stays off: each Pi image carries a Docker `HEALTHCHECK`, and a service counts as healthy only when Coolify reports `running:healthy` (or `running:unknown`) for the whole settle window.
  - The generic path records the image configured on the Host. Firstout records the verified serving image by digest, since a failed later attempt can leave a different image configured. On a confirmed failure it attempts to restore touched services in reverse order with pre-deploy commands disabled. If the Firstout frontend outcome is uncertain, CD reports incomplete recovery and leaves the newly promoted API serving. Inspect both Railway deployments before retrying. A service that had no previous image (a first Release, or a service still built from the repository) is left as it is.
  - For ordinary releases it then prints, for each service that did not become healthy, the Host's deployment id and status, the failing stage (Railway only; Coolify's API has none) and where to read the logs. It never prints log lines or a deployment's error text, because this repository's Actions logs are public. A failed lookup is only noted.
  - It fails closed, before changing anything, when a token is missing or a service is not found by name on the Host.

| Variable | Default | Meaning |
|---|---|---|
| `DEPLOY_TIMEOUT_SECONDS` | `900` | How long one service may take to become healthy. |
| `DEPLOY_SETTLE_SECONDS` | `90` | Pi only: how long a container must stay up and not unhealthy before it counts as healthy. |

Both are plain Node with no dependencies. Tests: `npx nx run f0rge-deploy:test`.

## Deploy block

A Project is deployable when its `project.json` has this block. Its App is its `scope:<app>` tag. All deployable Projects of one App share one `host`.

```json
"metadata": {
  "deploy": {
    "host": "railway",
    "services": [
      { "name": "example-api", "healthcheckPath": "/health", "preDeployCommand": "…", "startCommand": "…" },
      { "name": "example-worker", "startCommand": "…" }
    ]
  }
}
```

`host` is `railway` or `pi`. Only `name` is required per service; it is the service's name on Railway or the application's name in Coolify. One Project can back several services, all running the same Artifact. Firstout's API uses the reviewed `runtimeTransition` generation. A newly incremented generation can only cross on the initial automatic run of the main commit that introduced it. It checks the active API deployment and image to choose the release path. Proven Rust-to-Rust releases roll normally. The cross-runtime release snapshots both Firstout deployments, verifies pinned Artifacts and waits for teardown of the old API before starting the new one. Other Apps use their existing provider reads. For ordinary releases, prefer the image CMD. The generic rollback path reuses the service start command. Firstout restores the captured serving configuration with migrations suppressed and selects the matching API command for the runtime. An unresolved frontend transition can prevent API rollback.

Railway runs `preDeployCommand` and `startCommand` without a shell, so `&&`, `|` and `$VAR` are not interpreted: DasKasas commerce's `migrate && bootstrap` ran only the migrate, and the Release still succeeded. Put several steps in the image (DasKasas commerce: `docker-entrypoint.sh release`) or write `/bin/sh -c '…'`. The CI image check splits these commands into words without a shell too, and `check.migrateOutput` fails it when a line the pre-deploy step must print is missing.

The block also carries what CI needs to build and check the Artifact: `check.port` (required), and optionally `check.path`, `check.migrate`, `check.migrateOutput`, `check.postgres`, `check.redis`, `check.env`, `build.context` and `build.args`. [`image.mjs`](../scripts/image.mjs) documents them; `npx nx run <project>:image` runs the same build and check locally. Build arguments are public.

## Release or roll back by hand

```bash
gh workflow run cd.yml --ref main -f app=<app> -f commit=<sha>
```

Use it for Marrow, DasKasas or Environment Monitor. `<sha>` is a full commit that CI built on `main`; the run fails if any of the App's Artifacts is missing at that commit. Check that the commit's `merge-gate` passed: the run does not. The App's GitHub environment holds its tokens and shows its deploy history.

Firstout manual Rust releases also require `api_digest` and `frontend_digest` for the reviewed image pair. Automatic Firstout releases use the digests recorded by both image pushes in the same CI attempt. A failed-jobs-only rerun can lack those receipts and stop before provider access. An ordinary Rust full rerun rebuilds both images and records its own pair. Firstout resolves active deployments and target Artifacts by immutable registry digest. The [Firstout-only exception to P-046](../../docs/adr/delivery.md#p-046) keeps the commit tag and pins each new deployment and rollback by digest. A rolling release skips a service only when its healthy serving deployment is still the latest, its state has not changed since preflight and its commit and digest match the target. In that case, the configured source can keep its tag. For cutover and Python recovery, follow [the database runbook](../../apps/firstout/backend/db/README.md#firstout-cutover).

An ordinary manual release of an older image runs the older image's migrations against the newer schema. If a migration fails, CD fails the Release and attempts to restore the prior images. If recovery is incomplete, reconcile the deployment state before another attempt.

A manual run reads each `project.json` deploy block from the workflow's ref (normally `main`), not from `<sha>`. So the commands sent are the current ones, whatever commit is released. Releasing a DasKasas commerce commit from before its entrypoint gained `release` mode therefore fails its pre-deploy step and is rolled back.

## Switching an App at its Host

Each App is switched once by Leo. The Host is pointed at images and the token goes into the App's GitHub environment. Use the appropriate wizard for the other Apps and the Firstout runbook for its already switched service pair and historical credential boundary.

The first `main` run after this pipeline merges tries to release every App. Each App that is not yet switched fails closed, and later runs on `main` retry it until every App is green.

Switch Environment Monitor first, followed by the DasKasas storefront, Marrow and Firstout. Storefront and Marrow must be switched before 1 December 2026, when Railway stops reading config files from the repo.

## Accepted ceilings

- Nothing checks a whole App before production.
- No backup check before migrations.
- A migration that is not backward compatible can make the automatic rollback fail.
- Only `main` CI pushes images. A rebuild can replace a commit image tag. Save the published OCI digest from the push and the resolved base image and package versions for cutover evidence. Firstout locks Cargo dependencies and fixes the Rust toolchain version. Its Debian base tags and APT packages can move.
- `main` pushes an Artifact without waiting for the tests, so one can exist for a commit whose tests failed. The automatic Release never uses it (it needs `merge-gate`); a Release by hand could.
- On the Pi a bad Release causes downtime until the rollback completes.
- A tree that passed `merge-gate` in its pull request is not tested again on `main`, so a flaky or environment-only failure, or a Python advisory published in between, is not caught there.
- `npm audit` runs on pull requests only, so a high npm advisory published after the last pull request run stays unnoticed until the next pull request's CI.
- Dependabot opens no npm version updates; those bumps are made by hand. It opens npm security updates only while "Dependabot security updates" is on in the repository settings.
- A cached layer is reused until one of its inputs changes. For example, `apk` and `apt` commands can reuse the previous packages when the base image and command are unchanged. Deleting the `buildcache` tag starts the next CI build cold.
- The registry cache publishes intermediate layers as well as final layers. Build inputs must be safe to publish.
- Docker engines using the classic image store skip registry caching.
- Rust CI caches downloaded Cargo registry contents within GitHub's cache scope. It builds the Cargo target tree on each run. A pull request's cache usually stays scoped to that pull request.
- A marker can be uploaded by any run of this repository; it only skips tests, not review, the image check or the Release health check.
