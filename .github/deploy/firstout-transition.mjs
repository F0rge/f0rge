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
const SETTLED = ['FAILED', 'REMOVED', 'SKIPPED'];
const FAILED = ['FAILED', 'CRASHED', 'REMOVED', 'SKIPPED'];

function command(program, args, cwd) {
  return execFileSync(program, args, { cwd, encoding: 'utf8', timeout: 15_000, stdio: ['ignore', 'pipe', 'pipe'] }).trim();
}

export function mainRevisions(root, env) {
  const git = (...args) => command('git', args, root);
  if (!SHA.test(env.GITHUB_SHA ?? '') || git('rev-parse', 'HEAD') !== env.GITHUB_SHA)
    throw new Error('Firstout release needs the trusted main workflow checkout');
  const main = new Set(git('rev-list', '--first-parent', 'HEAD').split('\n'));
  const path = 'apps/firstout/backend';
  const apiAt = (commit) => JSON.parse(git('show', `${commit}:${path}/project.json`))
    .metadata.deploy.services.find((service) => service.name === 'firstout-api');
  const revision = (commit) => {
    if (!SHA.test(commit) || !main.has(commit)) throw new Error('Firstout image commit is outside the trusted main history');
    // Read reviewed configuration as data. The workflow never checks out or runs that revision.
    const api = apiAt(commit);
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
  revision.isCutover = (commit) => {
    if (!main.has(commit)) return false;
    const generation = apiAt(commit).runtimeTransition;
    if (!Number.isSafeInteger(generation) || generation < 1) return false;
    const previous = apiAt(git('rev-parse', `${commit}^1`)).runtimeTransition;
    return generation === (Number.isSafeInteger(previous) ? previous : 0) + 1;
  };
  return revision;
}

function registryImage(reference, root) {
  const repository = reference.split('@')[0].replace(/:[a-f0-9]{40}$/, '');
  const inspect = (name, field) => JSON.parse(command('docker', [
    'buildx', 'imagetools', 'inspect', '--format', `{{json .${field}}}`, name,
  ], root));
  const manifest = inspect(reference, 'Manifest');
  const [child] = manifest.manifests ? manifestDigests(manifest) : [manifest.digest];
  if (!DIGEST.test(child ?? '')) throw new Error('missing image manifest digest');
  const config = inspect(`${repository}@${child}`, 'Image');
  const digests = manifestDigests(manifest, config);
  const labels = config.config?.Labels;
  if (labels?.['org.opencontainers.image.source']?.toLowerCase() !== 'https://github.com/f0rge/f0rge')
    throw new Error('missing repository provenance on the image');
  return { digests, commit: labels['org.opencontainers.image.revision'] };
}

export function manifestDigests(body, config) {
  if (config && (config.os !== 'linux' || config.architecture !== 'amd64') || !config && !body.manifests)
    throw new Error('missing linux/amd64 image configuration');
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

function sameConfig(actual, expected) {
  return actual.startCommand === expected.startCommand && actual.healthcheckPath === expected.healthcheckPath &&
    JSON.stringify(actual.preDeployCommand) === JSON.stringify(expected.preDeployCommand);
}

function active(state) {
  if (!Array.isArray(state.active)) throw new Error('Railway did not report active deployments');
  // A stopped flag on a deployment is not proof its containers have exited.
  return state.active.filter((item) => item.status !== 'REMOVED');
}

function identified(deployment) {
  const { id, createdAt } = deployment ?? {};
  return typeof id === 'string' && id.trim().length > 0 && id === id.trim() &&
    typeof createdAt === 'string' && createdAt.length === 24 && Number.isFinite(Date.parse(createdAt)) &&
    new Date(createdAt).toISOString() === createdAt;
}

// Railway can expose an older failure at any point after removal. Pin it
// on first sight, then require the same stopped failure before each start.
function bindLatest(latest, id, fence) {
  if (!fence?.history && (latest === null || latest?.id === id)) return true;
  if (!fence || !identified(latest) || latest.status !== 'FAILED' || latest.deploymentStopped !== true ||
      latest.createdAt >= fence.deployment.createdAt) return false;
  fence.history ??= latest;
  return latest.id === fence.history.id && latest.createdAt === fence.history.createdAt;
}

function healthy(state, deployment) {
  const live = active(state);
  return deployment?.status === 'SUCCESS' && deployment.deploymentStopped === false &&
    live.length === 1 && live[0].id === deployment.id && live[0].status === 'SUCCESS' &&
    live[0].deploymentStopped === false;
}

function imageSource(service, image) {
  const prefix = `${service.repository}:`;
  const source = image?.startsWith(prefix) ? image.slice(prefix.length) : '';
  const [commit, digest] = source.split('@');
  if (!SHA.test(commit) || (source.includes('@') && (!DIGEST.test(digest ?? '') || source !== `${commit}@${digest}`)))
    throw new Error(`${service.name} is not configured with an attributable commit image`);
  return { commit, digest };
}

export async function firstoutTransition({
  commit, recoverFrom, root, env, host, ids, services, fetch, sleep, log, timeout,
  inspectImage = (image) => registryImage(image, root), revision,
}) {
  if (env.GITHUB_REF !== 'refs/heads/main') throw new Error('Firstout runtime selection requires main');
  revision ??= mainRevisions(root, env);
  const api = services.find((s) => s.name === 'firstout-api' && s.runtimeTransition);
  const frontend = services.find((s) => s.name === 'firstout-frontend');
  if (!api || !frontend || frontend.startCommand !== WEB_START || services.length !== 2)
    throw new Error('Unexpected Firstout deploy block');
  const destination = revision(commit);
  if (destination.runtime !== (recoverFrom ? 'python' : 'rust'))
    throw new Error('Python images require explicit Firstout recovery mode');
  if (recoverFrom && (env.GITHUB_RUN_ATTEMPT !== '1' || commit !== env.FIRSTOUT_PYTHON_RECOVERY_COMMIT || destination.schema !== BASELINE))
    throw new Error('Recovery requires a fresh dispatch of the approved baseline-compatible Python release');

  const artifacts = new Map();
  const inspect = async (reference) => {
    if (artifacts.has(reference)) return artifacts.get(reference);
    try {
      const result = await inspectImage(reference);
      if (SHA.test(result.commit ?? '') && result.digests?.length && result.digests.every((digest) => DIGEST.test(digest))) {
        artifacts.set(reference, result);
        return result;
      }
    } catch { /* use a bounded, public diagnostic */ }
    throw new Error(`Cannot establish Linux amd64 image provenance for ${reference}`);
  };
  const identify = async (service, pin, expected, observed = pin) => {
    if (!DIGEST.test(pin ?? '') || !DIGEST.test(observed ?? ''))
      throw new Error(`${service.name}: deployment has no attributable digest`);
    const artifact = await inspect(`${service.repository}@${pin}`);
    if (!artifact.digests.includes(pin) || !artifact.digests.includes(observed) || (expected && artifact.commit !== expected))
      throw new Error(`${service.name}: registry digest and source revision do not match`);
    return { ...artifact, image: `${service.repository}:${artifact.commit}@${pin}` };
  };
  const snapshot = async (service) => {
    const id = ids.get(service.name);
    const state = await host.inspect(id);
    const [deployment] = active(state);
    const latest = state.deployment;
    if (!healthy(state, deployment) || !latest ||
        (latest.id !== deployment.id && !SETTLED.includes(latest.status)))
      throw new Error(`${service.name}: cannot prove a single healthy running deployment and settled latest attempt`);
    const observed = deployment.meta?.imageDigest;
    const configured = imageSource(service, state.image);
    const desiredDigest = latest.meta?.imageDigest;
    if (!DIGEST.test(desiredDigest ?? ''))
      throw new Error(`${service.name}: latest deployment has no attributable digest`);
    // The configured index proves only itself and its selected amd64 manifest.
    // When latest is a different attempt, prove the older active artifact on its own.
    const desired = await identify(service, configured.digest ?? desiredDigest, configured.commit, desiredDigest);
    const original = latest.id === deployment.id
      ? desired
      : await identify(service, observed);
    if (!original.digests.includes(observed))
      throw new Error(`${service.name}: configured source does not identify the active deployment`);
    const current = original.commit;
    const origin = revision(current);
    if (latest.id !== deployment.id && (origin.runtime !== 'rust' || revision(desired.commit).runtime !== 'rust'))
      throw new Error(`${service.name}: cannot attribute an inactive latest deployment to the same runtime`);
    const config = deploymentConfig(deployment);
    return { id, service, current, state, deployment, observed, original, desired, config, origin };
  };

  const backend = await snapshot(api);
  const origin = backend.origin;
  const crossing = origin.runtime !== destination.runtime;
  if (crossing && !identified(backend.deployment))
    throw new Error('Firstout transition requires an API deployment ID and creation time');
  if (recoverFrom && !crossing) throw new Error('Python recovery requires a confirmed running Rust pair');
  if (crossing && !recoverFrom && (env.GITHUB_EVENT_NAME !== 'push' || env.GITHUB_RUN_ATTEMPT !== '1' ||
      env.GITHUB_SHA !== commit || !revision.isCutover?.(commit)))
    throw new Error('Crossing from Python requires the first automatic run of a reviewed cutover commit');
  if (crossing && (origin.schema !== BASELINE || destination.schema !== BASELINE ||
      backend.state.deployment.id !== backend.deployment.id ||
      (recoverFrom ? backend.current !== recoverFrom : backend.current !== env.FIRSTOUT_PYTHON_RECOVERY_COMMIT)))
    throw new Error('Firstout transition is outside the approved cutover/recovery window');
  if (crossing && !(await read(backend, { checkReplicas: true })).singleReplica)
    throw new Error('Firstout transition requires exactly one configured API replica');
  const expectedStarts = origin.runtime === 'python' ? [PYTHON_START] : [null, RUST_START];
  if (!expectedStarts.includes(backend.config.startCommand) || backend.config.healthcheckPath !== api.healthcheckPath)
    throw new Error('Firstout active API commands do not match the reviewed runtime');

  const web = await snapshot(frontend);
  if (web.origin.runtime !== origin.runtime || web.config.startCommand !== frontend.startCommand ||
      web.config.healthcheckPath !== frontend.healthcheckPath ||
      (crossing && (web.current !== backend.current || web.state.deployment.id !== web.deployment.id)))
    throw new Error('Firstout frontend does not match the expected release and commands');

  const approved = [env.FIRSTOUT_PYTHON_API_DIGEST, env.FIRSTOUT_PYTHON_FRONTEND_DIGEST];
  const destinationDigests = recoverFrom ? approved : [env.FIRSTOUT_API_DIGEST, env.FIRSTOUT_FRONTEND_DIGEST];
  for (const [index, record] of [backend, web].entries()) {
    if (crossing && !DIGEST.test(approved[index] ?? ''))
      throw new Error(`${record.service.name}: missing approved Python digest`);
    if (crossing && !recoverFrom)
      await identify(record.service, approved[index], record.current, record.observed);
    const digest = destinationDigests[index];
    if (!DIGEST.test(digest ?? '')) throw new Error(`${record.service.name}: missing approved release digest`);
    record.target = await identify(record.service, digest, commit);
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

  async function read(record, options) {
    for (let attempt = 1; attempt <= ATTEMPTS; attempt += 1) {
      try { return await host.inspect(record.id, options); }
      catch (error) {
        if ((error.rejected && !error.retryable) || !(await backOff(error, attempt))) throw error;
      }
    }
  }

  async function fence(record, target, image) {
    const { deployment } = target;
    for (let attempt = 1; attempt <= ATTEMPTS; attempt += 1) {
      const before = await read(record, { checkReplicas: true });
      const live = active(before);
      if (!before.singleReplica || before.image !== image || !bindLatest(before.deployment, deployment.id, record.candidate && target) ||
          (before.deployment?.id !== deployment.id && live.length > 0) ||
          live.some((item) => item.id !== deployment.id))
        throw new Error(`${record.service.name}: deployment identity changed before fencing ${deployment.id}`);
      // A retired candidate can disappear from latest before recovery. Never
      // issue a removal or start on the strength of the missing pointer alone.
      if (before.deployment?.id === deployment.id && before.deployment.status !== 'REMOVED') {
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
        if (!state || state.image !== image || active(state).length) return;
        if (!bindLatest(state.deployment, deployment.id, target)) return;
        const old = await host.deployment(deployment.id).catch(() => undefined);
        return old?.id === deployment.id && old.status === 'REMOVED';
      });
      if (!removed) throw new Error(`${record.service.name}: cannot confirm teardown of ${deployment.id}; no replacement may start`);
      record.fenceUncertain = false;
      record.fence = target;
      return;
    }
  }

  async function activate(record, { artifact, config, restore = false, beforeId, beforeImage }) {
    const { image, digests } = artifact;
    const fenced = crossing && record === backend;
    const suppressMigration = restore || Boolean(recoverFrom);
    const expected = {
      startCommand: config.startCommand ?? null,
      healthcheckPath: config.healthcheckPath,
      preDeployCommand: !suppressMigration && record.service.preDeployCommand ? [record.service.preDeployCommand] : [],
    };
    for (let attempt = 1; attempt <= ATTEMPTS; attempt += 1) {
      // Re-read before each possible mutation, including after a definite rate-limit rejection.
      const now = await read(record, { checkReplicas: fenced });
      const live = active(now);
      const unexpected = fenced
        ? !now.singleReplica || live.length > 0 || record.fence?.deployment.id !== beforeId
        : live.some(({ id }) => id !== beforeId && id !== record.deployment.id);
      if (now.image !== beforeImage || unexpected || !bindLatest(now.deployment, beforeId, record.fence))
        throw new Error(`${record.service.name}: deployment changed or writer fence is no longer clear`);
      // Recheck failed frontend attempts before either accepting the original
      // or starting a replacement. A crash can still appear in the active set.
      const failedFrontend = restore && record === web && record.candidate?.id === beforeId &&
        FAILED.includes(record.candidate.status);
      if (failedFrontend && now.deployment &&
          (!FAILED.includes(now.deployment.status) || live.some(({ id }) => id === beforeId)))
        throw new Error(`${record.service.name}: failed deployment ${beforeId} is still active or unsettled`);
      if (!now.deployment && !fenced) {
        // An empty latest pointer is meaningful only if we can prove the failed
        // frontend candidate is gone and the original healthy frontend survived.
        if (now.deployment !== null || !failedFrontend || !originalActive(record, now))
          throw new Error(`${record.service.name}: cannot reconcile the retired deployment ${beforeId}`);
        const removed = await host.deployment(beforeId);
        if (removed?.id !== beforeId || removed.status !== 'REMOVED')
          throw new Error(`${record.service.name}: cannot confirm removal of frontend deployment ${beforeId}`);
        const confirmed = await read(record);
        if (confirmed.deployment !== null || confirmed.image !== beforeImage || !originalActive(record, confirmed))
          throw new Error(`${record.service.name}: frontend changed after confirming removal of ${beforeId}`);
      }

      // A retry can fail while the original frontend is still serving the
      // requested image. An identical patch would never create a new ID.
      const latest = now.deployment ?? record.candidate;
      if (failedFrontend && record.current === commit &&
          record.target.digests.includes(record.observed) && record.target.digests.includes(latest.meta?.imageDigest) &&
          sameConfig(record.config, expected) && sameConfig(deploymentConfig(latest), expected) && originalActive(record, now)) {
        log(`${record.service.name}: verified original deployment ${record.deployment.id} after failed retry ${beforeId}`);
        return;
      }

      // Patching identical settings does not start a deployment. Retry only a
      // proven failed rolling target, or the exact original with migrations off.
      const retryFailed = !restore && !crossing && now.image === image && SETTLED.includes(now.deployment?.status);
      if (retryFailed && (!digests.includes(now.deployment.meta?.imageDigest) || !originalActive(record, now)))
        throw new Error(`${record.service.name}: cannot prove the failed target ${beforeId}`);
      const redeploy = now.image === image && (retryFailed
        ? sameConfig(deploymentConfig(now.deployment), expected)
        : restore && beforeId === record.deployment.id && sameConfig(record.config, expected));
      record.startUncertain = true;
      let observedId;
      let requested;
      try {
        requested = redeploy
          ? await host.redeploy(beforeId)
          : await host.patchImage(record.id, { ...record.service, ...config }, image, suppressMigration, true);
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
        if (!deployment || deployment.id === beforeId || state.image !== image || (redeploy && requested && requested !== deployment.id)) return;
        // The source can change before latest shows the new attempt.
        if (fenced && (!identified(deployment) || deployment.id === record.fence.history?.id ||
            deployment.createdAt <= record.fence.deployment.createdAt)) return;
        if (observedId && observedId !== deployment.id) {
          record.startUncertain = true;
          return { failed: true };
        }
        observedId = deployment.id;
        record.startUncertain = false;
        record.candidate = deployment;
        record.pending = !FAILED.includes(deployment.status);
        if (!record.pending) return { failed: true };
        if (!healthy(state, deployment)) return;
        record.pending = false;
        record.foreign = !digests.includes(deployment.meta?.imageDigest) || !digests.includes(active(state)[0].meta?.imageDigest);
        if (record.foreign || !sameConfig(deploymentConfig(deployment), expected))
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
    const fenced = crossing && record === backend;
    if (record.fenceUncertain || record.startUncertain || (!fenced && (record.pending || record.foreign)))
      throw new Error('mutation outcome is unresolved; verify provider state before attempting another start');
    const state = await read(record);
    if (!record.candidate && unchanged(record, state)) {
      log(`${record.service.name}: previous deployment ${record.deployment.id} is still active`);
      return;
    }
    const beforeId = record.candidate?.id ?? record.state.deployment.id;
    const expectedImage = record.candidate ? record.target.image : record.state.image;
    // A failed candidate can already be retired when recovery first reads it.
    const target = fenced && record.candidate ? { deployment: record.candidate } : record.fence;
    if (!bindLatest(state.deployment, beforeId, target) || state.image !== expectedImage ||
        active(state).some(({ id }) => id !== beforeId && (fenced || id !== record.deployment.id)))
      throw new Error('unexpected deployment or configured image; previous image was not restarted');
    // Only an API crossing runtimes needs to remove its candidate writer.
    if (fenced && record.candidate) await fence(record, target, expectedImage);
    const config = fenced && origin.runtime === 'rust' && record.candidate
      ? { ...record.config, startCommand: RUST_START }
      : record.config;
    await activate(record, { artifact: record.original, config, restore: true, beforeId, beforeImage: expectedImage });
  }

  function originalActive(record, state) {
    const [live] = active(state);
    return live?.id === record.deployment.id && record.original.digests.includes(live.meta?.imageDigest) &&
      healthy(state, live) && sameConfig(deploymentConfig(live), record.config);
  }

  function unchanged(record, state) {
    return state.image === record.state.image && state.deployment?.id === record.state.deployment.id &&
      state.deployment.status === record.state.deployment.status &&
      record.desired.digests.includes(state.deployment.meta?.imageDigest) && originalActive(record, state);
  }

  let frontendUncertain = false;
  try {
    for (const record of [backend, web]) {
      if (record === web) frontendUncertain = true;
      if (!unchanged(record, await read(record)))
        throw new Error(`${record.service.name}: deployment changed after preflight`);
      if (record === web) frontendUncertain = false;
      if (!crossing && record.current === commit && record.target.digests.includes(record.observed) &&
          record.state.deployment.id === record.deployment.id) {
        log(`${record.service.name}: verified ${record.target.image} against serving digest ${record.observed}, configured source ${record.state.image}`);
        continue;
      }
      touched.push(record);
      if (crossing && record === backend) {
        log(`firstout-api: fencing ${record.deployment.id} for the ${origin.runtime}-to-${destination.runtime} transition`);
        await fence(record, { deployment: record.deployment }, record.state.image);
      }
      const config = record === backend
        ? { ...api, startCommand: recoverFrom ? PYTHON_START : crossing ? RUST_START : record.config.startCommand }
        : frontend;
      await activate(record, { artifact: record.target, config, beforeId: record.state.deployment.id, beforeImage: record.state.image });
    }
  } catch (error) {
    log(`Firstout release failed: ${error.message}`);
    let incomplete = frontendUncertain;
    for (const record of touched.reverse()) {
      if (record === backend && frontendUncertain) {
        log('firstout-api: leaving the verified new API in place while the frontend outcome is unresolved');
        continue;
      }
      try { await restore(record); }
      catch (recovery) {
        incomplete = true;
        if (record === web) frontendUncertain = true;
        log(`${record.service.name}: recovery incomplete: ${recovery.message}`);
      }
    }
    throw new Error(`Release of firstout at ${commit} failed${incomplete ? '; recovery incomplete, inspect both Railway deployments before retrying' : '; previous deployments verified'}`);
  }
  log(`Released firstout at ${commit}`);
}
