// The Firstout database must have only one writer runtime during Python ↔ Rust handoff.
import { execFileSync } from 'node:child_process';

const BASELINE = '00000000000000';
const ALEMBIC_HEAD = '153_home_page';
const PYTHON_START = 'uv run --no-sync uvicorn app.main:app --host 0.0.0.0 --port 8000';
const WEB_START = 'node apps/firstout/frontend/server.js';
const PYTHON_MIGRATION = 'uv run --no-sync python -m app.commands.release_migrate';
const RUST_MIGRATION = '/app/release';
// Make the transition independent of whether Railway clears an old override on null.
const RUST_START = '/usr/bin/env PORT=8000 /app/firstout-backend';
const SHA = /^[a-f0-9]{40}$/;
const DIGEST = /^sha256:[a-f0-9]{64}$/;
const POLL = 5;
const STOP = 120;
const ATTEMPTS = 3;
const MAX_BACKOFF = 30;
const FAILED = ['FAILED', 'CRASHED', 'REMOVED', 'SKIPPED'];

function command(program, args, cwd) {
  return execFileSync(program, args, { cwd, encoding: 'utf8', timeout: 15_000, stdio: ['ignore', 'pipe', 'pipe'] }).trim();
}

export function mainRevisions(root, env) {
  const git = (...args) => command('git', args, root);
  if (!SHA.test(env.GITHUB_SHA ?? '') || git('rev-parse', 'HEAD') !== env.GITHUB_SHA)
    throw new Error('Firstout release needs the trusted main workflow checkout');
  const main = new Set(git('rev-list', '--first-parent', 'HEAD').split('\n'));
  return (commit) => {
    if (!SHA.test(commit) || !main.has(commit)) throw new Error('Firstout image commit is outside the trusted main history');
    // Read reviewed configuration as data. The workflow never checks out or runs that revision.
    const path = 'apps/firstout/backend';
    const api = JSON.parse(git('show', `${commit}:${path}/project.json`)).metadata.deploy.services.find((s) => s.name === 'firstout-api');
    if (api.preDeployCommand === RUST_MIGRATION && !api.startCommand) {
      const policy = JSON.parse(git('show', `${commit}:${path}/db/release_policy.json`));
      return { runtime: 'rust', schema: policy.target_revision };
    }
    if (api.preDeployCommand === PYTHON_MIGRATION && api.startCommand === PYTHON_START) {
      const frontPath = 'apps/firstout/frontend/project.json';
      const frontend = JSON.parse(git('show', `${commit}:${frontPath}`)).metadata.deploy.services.find((s) => s.name === 'firstout-frontend');
      if (api.healthcheckPath !== '/api/v1/ready' || frontend.startCommand !== WEB_START || frontend.healthcheckPath !== '/healthz')
        throw new Error('Python-era API or frontend commands do not match the reviewed recovery configuration');
      const last = git('ls-tree', '--name-only', `${commit}:${path}/migrations/versions`).split('\n').at(-1);
      return { runtime: 'python', schema: last === `${ALEMBIC_HEAD}.py` ? BASELINE : undefined };
    }
    throw new Error('Firstout image runtime cannot be determined from reviewed configuration');
  };
}

function registryDigests(reference, root) {
  return manifestDigests(JSON.parse(command('docker', ['buildx', 'imagetools', 'inspect', '--format', '{{json .Manifest}}', reference], root)));
}

export function manifestDigests(body) {
  if (!body.manifests) return [body.digest];
  const amd64 = body.manifests.filter(({ platform }) => platform?.os === 'linux' && platform.architecture === 'amd64');
  if (amd64.length !== 1) throw new Error('expected one linux/amd64 image manifest');
  return [amd64[0].digest, body.digest];
}

function deploymentConfig(deployment) {
  const deploy = deployment?.meta?.serviceManifest?.deploy;
  if (!deploy || typeof deploy.healthcheckPath !== 'string' ||
      (deploy.startCommand != null && typeof deploy.startCommand !== 'string') ||
      (deploy.preDeployCommand != null && !Array.isArray(deploy.preDeployCommand)))
    throw new Error('missing deployment command/health snapshot');
  return {
    healthcheckPath: deploy.healthcheckPath,
    startCommand: deploy.startCommand ?? null,
    preDeployCommand: deploy.preDeployCommand?.length ? deploy.preDeployCommand : [],
  };
}

function active(state) {
  if (!Array.isArray(state.active)) throw new Error('Railway did not report active deployments');
  // A stopped flag on a deployment is not proof its containers have exited.
  return state.active.filter((item) => item.status !== 'REMOVED');
}

function healthy(state, deployment) {
  const live = active(state);
  return deployment?.status === 'SUCCESS' && deployment.deploymentStopped === false &&
    live.length === 1 && live[0].id === deployment.id && live[0].status === 'SUCCESS' &&
    live[0].deploymentStopped === false;
}

function sourceCommit(service, image) {
  const prefix = `${service.repository}:`;
  const source = image?.startsWith(prefix) && image.slice(prefix.length);
  const [commit, digest] = source ? source.split('@') : [];
  if (!SHA.test(commit ?? '') || (source.includes('@') && (!DIGEST.test(digest ?? '') || source !== `${commit}@${digest}`)))
    throw new Error(`${service.name} is not configured with an attributable commit image`);
  return commit;
}

export async function firstoutTransition({
  commit, recoverFrom, root, env, host, ids, services, fetch, sleep, log, timeout,
  inspectImage = (image) => registryDigests(image, root), revision,
}) {
  if (env.GITHUB_REF !== 'refs/heads/main') throw new Error('Firstout runtime selection requires main');
  revision ??= mainRevisions(root, env);
  const api = services.find((s) => s.name === 'firstout-api' && s.runtimeTransition === true);
  const frontend = services.find((s) => s.name === 'firstout-frontend');
  if (!api || !frontend || frontend.startCommand !== WEB_START || services.length !== 2) throw new Error('Unexpected Firstout deploy block');
  const destination = revision(commit);
  if (destination.runtime !== (recoverFrom ? 'python' : 'rust'))
    throw new Error('Python images require explicit Firstout recovery mode');
  if (recoverFrom && (commit !== env.FIRSTOUT_PYTHON_RECOVERY_COMMIT || destination.schema !== BASELINE))
    throw new Error('Recovery commit is not the approved baseline-compatible Python release');

  const images = async (reference) => {
    try {
      const digests = await inspectImage(reference);
      if (digests.length && digests.every((digest) => DIGEST.test(digest))) return digests;
    } catch { /* use a bounded, public diagnostic */ }
    throw new Error(`Cannot resolve image manifest for ${reference}; nothing was fenced`);
  };
  const snapshot = async (service) => {
    const id = ids.get(service.name);
    const state = await host.inspect(id);
    const deployment = state.deployment;
    const observed = deployment?.meta?.imageDigest;
    if (!healthy(state, deployment) || !DIGEST.test(observed ?? ''))
      throw new Error(`${service.name}: cannot prove a single healthy running deployment`);
    const current = sourceCommit(service, state.image);
    const pinned = state.image.includes('@') ? state.image : `${state.image}@${observed}`;
    const digests = await images(`${service.repository}:${current}`);
    if (!digests.includes(observed) || (state.image.includes('@') && !state.image.endsWith(`@${observed}`)))
      throw new Error(`${service.name}: active deployment digest does not match the configured image`);
    const config = deploymentConfig(deployment);
    return { id, service, current, state, deployment, observed, pinned, config };
  };

  const backend = await snapshot(api);
  const origin = revision(backend.current);
  const expectedStarts = origin.runtime === 'python' ? [PYTHON_START] : [null, RUST_START];
  if (!expectedStarts.includes(backend.config.startCommand) || backend.config.healthcheckPath !== api.healthcheckPath)
    throw new Error('Firstout active API commands do not match the reviewed runtime');
  if (origin.runtime === 'rust' && destination.runtime === 'rust') return backend;

  if (env.FIRSTOUT_TRANSITION_APPROVED !== 'true' || origin.runtime === destination.runtime ||
      origin.schema !== BASELINE || destination.schema !== BASELINE ||
      (recoverFrom ? backend.current !== recoverFrom : backend.current !== env.FIRSTOUT_PYTHON_RECOVERY_COMMIT))
    throw new Error('Firstout transition is outside the approved cutover/recovery window');
  if (backend.state.replicas !== 1) throw new Error('Firstout transition requires one API replica');
  const web = await snapshot(frontend);
  const approvedDigests = [env.FIRSTOUT_PYTHON_API_DIGEST, env.FIRSTOUT_PYTHON_FRONTEND_DIGEST];
  if (!approvedDigests.every((digest) => DIGEST.test(digest ?? '')))
    throw new Error('Both approved Python artifact digests are required');
  if (web.current !== backend.current || web.config.startCommand !== frontend.startCommand ||
      web.config.healthcheckPath !== frontend.healthcheckPath)
    throw new Error('Firstout frontend does not match the expected release and commands');

  for (const [index, record] of [backend, web].entries()) {
    const target = record.service.image;
    const targetDigests = await images(target);
    const approvedDigest = approvedDigests[index];
    const digest = recoverFrom ? approvedDigest : targetDigests[0];
    if (recoverFrom ? !targetDigests.includes(digest) : record.observed !== approvedDigest)
      throw new Error(`${record.service.name}: Python artifact differs from the approved digest`);
    record.target = `${target}@${digest}`;
    record.targetDigest = digest;
    // Confirm both immutable pull references before taking the API offline.
    for (const [image, expected] of [[record.target, digest], [record.pinned, record.observed]]) {
      if (!(await images(image)).includes(expected)) throw new Error(`Image digest mismatch for ${image}`);
    }
  }

  if (recoverFrom) {
    const res = await fetch('https://api.firstout.co.za/api/v1/ready', { redirect: 'error', headers: { 'cache-control': 'no-cache' }, signal: AbortSignal.timeout(10_000) });
    const status = res.ok ? await res.json() : {};
    if (status.source_commit !== recoverFrom || status.status !== 'ok' || status.migration_receipt !== true ||
        [status.schema_revision, status.image_schema_revision, status.receipt_schema_revision].some((value) => value !== BASELINE))
      throw new Error('Running Rust API did not confirm the baseline and its release receipt');
  }

  const touched = [];
  const poll = async (seconds, observe) => {
    const deadline = Date.now() + seconds * 1000;
    for (let tick = 0; tick <= seconds && Date.now() < deadline; tick += POLL) {
      const value = await observe();
      if (value) return value;
      if (tick + POLL <= seconds) await sleep(POLL);
    }
  };

  async function backOff(error, attempt) {
    const delay = Math.max(POLL * 2 ** (attempt - 1), error.retryAfter ?? 0);
    if (attempt === ATTEMPTS || delay > MAX_BACKOFF) return false;
    await sleep(delay);
    return true;
  }

  async function read(record) {
    for (let attempt = 1; attempt <= ATTEMPTS; attempt += 1) {
      try { return await host.inspect(record.id); }
      catch (error) {
        if ((error.rejected && !error.retryable) || !(await backOff(error, attempt))) throw error;
      }
    }
  }

  async function fence(record, deployment) {
    for (let attempt = 1; attempt <= ATTEMPTS; attempt += 1) {
      const before = await read(record);
      if (before.replicas !== 1 || before.deployment?.id !== deployment.id || active(before).some((item) => item.id !== deployment.id))
        throw new Error(`${record.service.name}: deployment identity changed before fencing ${deployment.id}`);
      if (before.deployment.status !== 'REMOVED') {
        record.fenceUncertain = true;
        try {
          await host.remove(deployment.id);
        } catch (error) {
          if (error.rejected) {
            record.fenceUncertain = false;
            if (error.retryable && await backOff(error, attempt)) continue;
            throw new Error(`${record.service.name}: Railway refused removal of ${deployment.id}; no replacement may start (${error.message})`);
          }
        }
      }
      const removed = await poll(STOP, async () => {
        const state = await host.inspect(record.id).catch(() => undefined);
        if (!state || active(state).length || (state.deployment && state.deployment.id !== deployment.id)) return;
        const old = await host.deployment(deployment.id).catch(() => undefined);
        return old?.id === deployment.id && old.status === 'REMOVED';
      });
      if (!removed) throw new Error(`${record.service.name}: cannot confirm teardown of ${deployment.id}; no replacement may start`);
      record.fenceUncertain = false;
      return;
    }
  }

  async function activate(record, { image, digest, config, restore = false, beforeId, beforeImage }) {
    const apiWriter = record === backend;
    let requested;
    for (let attempt = 1; attempt <= ATTEMPTS; attempt += 1) {
      // Re-read before each possible mutation, including after a definite rate-limit rejection.
      const now = await read(record);
      const live = active(now);
      const unexpected = apiWriter
        ? now.replicas !== 1 || live.length > 0
        : live.some(({ id }) => id !== beforeId && id !== record.deployment.id);
      if (now.image !== beforeImage || (now.deployment?.id ?? beforeId) !== beforeId || unexpected)
        throw new Error(`${record.service.name}: deployment changed or writer fence is no longer clear`);
      const previousPreDeploy = record.deployment.meta.serviceManifest.deploy.preDeployCommand;
      const samePinned = restore && now.image === image && beforeId === record.deployment.id &&
        record.config.startCommand === (config.startCommand ?? null) &&
        (previousPreDeploy === null || (Array.isArray(previousPreDeploy) && previousPreDeploy.length === 0));
      record.startUncertain = true;
      let observedId;
      try {
        requested = samePinned
          ? await host.redeploy(beforeId)
          : await host.patchImage(record.id, { ...record.service, ...config }, image, restore || Boolean(recoverFrom));
      } catch (error) {
        if (error.rejected) {
          record.startUncertain = false;
          if (error.retryable && await backOff(error, attempt)) continue;
          throw new Error(`${record.service.name}: Railway rejected the ${restore ? 'recovery' : 'release'} request (${error.message})`);
        }
      }

      const seen = await poll(timeout, async () => {
        const state = await host.inspect(record.id).catch(() => undefined);
        const deployment = state?.deployment;
        if (!deployment || deployment.id === beforeId || state.image !== image || (samePinned && requested && requested !== deployment.id)) return;
        if (observedId && observedId !== deployment.id) {
          record.startUncertain = true;
          return { failed: true };
        }
        observedId = deployment.id;
        record.startUncertain = false;
        record.candidate = deployment;
        if (FAILED.includes(deployment.status)) return { failed: true };
        if (!healthy(state, deployment)) return;
        const deployed = deploymentConfig(deployment);
        if (deployment.meta?.imageDigest !== digest || deployed.startCommand !== (config.startCommand ?? null) ||
            deployed.healthcheckPath !== config.healthcheckPath ||
            JSON.stringify(deployed.preDeployCommand) !== JSON.stringify(!restore && !recoverFrom && record.service.preDeployCommand ? [record.service.preDeployCommand] : []))
          return { failed: true };
        return { deployment };
      });
      if (!seen?.deployment)
        throw new Error(`${record.service.name}: ${seen?.failed ? 'deployment failed health or image/config verification' : 'could not reconcile the deployment before the deadline'}; inspect Railway deployment ${record.candidate?.id ?? beforeId}`);
      log(`${record.service.name}: healthy (${seen.deployment.id}) on ${image}`);
      return;
    }
  }

  async function restore(record) {
    if (record.fenceUncertain || record.startUncertain)
      throw new Error('mutation outcome is unresolved; verify provider state before attempting another start');
    const state = await read(record);
    const latest = state.deployment;
    if (latest?.id === record.deployment.id && state.image === record.state.image &&
        latest.meta?.imageDigest === record.observed && healthy(state, latest)) {
      log(`${record.service.name}: previous deployment ${latest.id} is still active`);
      return;
    }
    const beforeId = record.candidate?.id ?? record.deployment.id;
    const expectedImage = record.candidate ? record.target : record.state.image;
    if ((latest && latest.id !== beforeId) || state.image !== expectedImage ||
        active(state).some(({ id }) => id !== beforeId && (record === backend || id !== record.deployment.id)))
      throw new Error('unexpected deployment or configured image; previous image was not restarted');
    // Only the API has writers that require a fence. Frontend releases still roll.
    if (record === backend && record.candidate) await fence(record, record.candidate);
    const config = record === backend && origin.runtime === 'rust'
      ? { ...record.config, startCommand: RUST_START }
      : record.config;
    await activate(record, { image: record.pinned, digest: record.observed, config, restore: true, beforeId, beforeImage: expectedImage });
  }

  try {
    for (const record of [backend, web]) {
      const live = await read(record);
      if (live.image !== record.state.image || live.deployment?.id !== record.deployment.id ||
          live.deployment.meta?.imageDigest !== record.observed || !healthy(live, live.deployment))
        throw new Error(`${record.service.name}: deployment changed after preflight`);
      touched.push(record);
      if (record === backend) {
        log(`firstout-api: fencing ${record.deployment.id} for the ${origin.runtime}-to-${destination.runtime} transition`);
        await fence(record, record.deployment);
      }
      const config = record === backend
        ? { ...api, startCommand: recoverFrom ? PYTHON_START : RUST_START }
        : frontend;
      await activate(record, { image: record.target, digest: record.targetDigest, config, beforeId: record.deployment.id, beforeImage: record.state.image });
    }
  } catch (error) {
    log(`Firstout transition failed: ${error.message}`);
    let incomplete = false;
    for (const record of touched.reverse()) {
      try { await restore(record); }
      catch (recovery) {
        incomplete = true;
        log(`${record.service.name}: recovery incomplete: ${recovery.message}`);
      }
    }
    throw new Error(`Firstout transition failed${incomplete ? '; recovery incomplete, inspect Railway before restarting a writer' : '; previous deployments verified'}`);
  }
  log(`Released firstout at ${commit}`);
  return null;
}
