import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { isDeepStrictEqual } from 'node:util';
import { deploy } from './deploy.mjs';
import { mainRevisions, manifestDigests } from './firstout-transition.mjs';

const PY = 'b'.repeat(40);
const RUST = 'a'.repeat(40);
const NEXT = 'c'.repeat(40);
const BASELINE = '00000000000000';
const project = { api: 'firstout-backend', web: 'firstout-frontend' };
const pythonStart = 'uv run --no-sync uvicorn app.main:app --host 0.0.0.0 --port 8000';
const webStart = 'node apps/firstout/frontend/server.js';
const image = (id, commit) => `ghcr.io/f0rge/${project[id]}:${commit}`;
const digest = (id, commit) => 'sha256:' + (id === 'api' ? '1' : '2') + commit + '0'.repeat(23);
const child = (id, commit) => digest(id, commit).slice(0, -1) + '1';
const ref = (id, commit) => `${image(id, commit)}@${digest(id, commit)}`;
const reply = (data, status = 200) => ({ ok: status < 400, status, json: async () => ({ data }) });

function rehearsal({
  from = PY, to = RUST, recoverFrom = '', refName = 'refs/heads/main', event = recoverFrom ? 'workflow_dispatch' : 'push',
  fault = () => undefined, outcome = () => 'SUCCESS', missing, ready = {}, activeMismatch,
  approved = PY, apiReplicas = 1, pinnedFrom = false, priorMigrations = [], legacyPolicy = BASELINE,
  apiRegions = () => ({ west: { numReplicas: 1 } }), clearLatestOnRemoval = false,
  digestMismatch, noTransitionApproval, forbidActive, attempt = '1', retiredCandidate = false,
  latestAttempt, latestService = 'api', wrongRegistryCommit, webFrom = from, noOpPatch = false, head = to,
  retirementProof = 'exact', reportDigest = digest, indexed = [], tagsUnavailable = false,
  frontendAfterFailure, inspectApi,
} = {}) {
  const traces = [];
  const logs = [];
  const exactReads = [];
  const lookups = [];
  const records = new Map();
  let next = 0;
  let maxWriters = 0;
  const services = Object.fromEntries(['api', 'web'].map((id) => {
    const commit = id === 'api' ? from : webFrom;
    const startCommand = id === 'api' ? from === PY ? pythonStart : null : webStart;
    const healthcheckPath = id === 'api' ? '/api/v1/ready' : '/healthz';
    const deploy = { startCommand, healthcheckPath, preDeployCommand: id === 'api' ? priorMigrations : [] };
    if (id === 'api' && priorMigrations === 'omit') delete deploy.preDeployCommand;
    const deployment = {
      id: `${id}-old`, createdAt: '2026-12-19T12:34:56.923Z', status: 'SUCCESS', deploymentStopped: false,
      meta: { imageDigest: reportDigest(id, commit), serviceManifest: { deploy } },
    };
    records.set(deployment.id, deployment);
    return [id, { numReplicas: id === 'api' ? apiReplicas : 1, source: { image: pinnedFrom ? ref(id, commit) : image(id, commit) }, deploy, latestDeployment: deployment, activeDeployments: [deployment] }];
  }));
  const present = (id) => services[id].activeDeployments.filter((d) => !d.deploymentStopped && d.status !== 'REMOVED');
  const launch = (id, config, kind) => {
    const service = services[id];
    const commit = config.source.image.match(/:([a-f0-9]{40})(?:@|$)/)[1];
    if (kind === 'patch' && noOpPatch && service.source.image === config.source.image &&
        isDeepStrictEqual(service.deploy, config.deploy)) return service.latestDeployment;
    const status = outcome(id, commit, kind);
    const deployment = {
      id: `${id}-${++next}`, createdAt: new Date(Date.UTC(2026, 11, 20, 1, 0, next)).toISOString(), status, deploymentStopped: false,
      meta: { imageDigest: reportDigest(id, commit), serviceManifest: { deploy: config.deploy } },
    };
    records.set(deployment.id, deployment);
    service.source = config.source;
    service.deploy = config.deploy;
    service.latestDeployment = deployment;
    // Model overlap during startup. Even an unhealthy candidate can have started writing.
    if (!['FAILED', 'SKIPPED'].includes(status)) {
      service.activeDeployments.push(deployment);
      maxWriters = Math.max(maxWriters, present('api').length);
    }
    if (status === 'SUCCESS') service.activeDeployments = [deployment];
    if ((retiredCandidate === id || (retiredCandidate === true && id === 'api')) && commit === to && status === 'FAILED') {
      retireOnRead = () => {
        deployment.status = 'REMOVED';
        service.latestDeployment = null;
        if (retirementProof === 'foreign-active') service.activeDeployments[0].id = 'foreign-web';
      };
      retiredId = deployment.id;
    }
    return deployment;
  };
  let retireOnRead;
  let retiredId;
  if (latestAttempt) {
    const service = services[latestService];
    const deploy = noOpPatch && latestService === 'api'
      ? { preDeployCommand: ['/app/release'], startCommand: null, healthcheckPath: '/api/v1/ready' }
      : service.deploy;
    const deployment = {
      id: `${latestService}-terminal`, status: latestAttempt, deploymentStopped: false,
      meta: { imageDigest: reportDigest(latestService, NEXT), serviceManifest: { deploy } },
    };
    service.deploy = deploy;
    service.source.image = ref(latestService, NEXT);
    service.latestDeployment = deployment;
    records.set(deployment.id, deployment);
  }
  if (activeMismatch) services.api.activeDeployments[0] = { ...services.api.latestDeployment, id: 'foreign-active' };
  if (digestMismatch) services.api.latestDeployment.meta.imageDigest = digest('api', NEXT);
  const simulate = async (url, init) => {
    if (url === 'https://api.firstout.co.za/api/v1/ready') {
      return { ok: true, json: async () => ({
        status: 'ok', source_commit: from, schema_revision: BASELINE, image_schema_revision: BASELINE,
        receipt_schema_revision: BASELINE, migration_receipt: true, ...ready,
      }) };
    }
    const { query, variables } = JSON.parse(init.body);
    if (query.includes('projectToken')) return reply({ projectToken: { projectId: 'proj', environmentId: 'env' } });
    if (query.includes('project(')) return reply({ project: { services: { edges: ['api', 'web'].map((id) => ({ node: { id, name: `firstout-${id === 'web' ? 'frontend' : id}` } })) } } });
    if (query.includes('serviceInstance')) {
      if (query.includes('activeDeployments') && forbidActive) return { ok: false, status: 403, json: async () => ({}) };
      const data = { serviceInstance: structuredClone(services[variables.service]) };
      if (variables.service === 'api' && inspectApi) {
        inspectApi(data.serviceInstance, traces, exactReads);
        if (!/activeDeployments\s*\{[^}]*createdAt/.test(query)) {
          for (const deployment of data.serviceInstance.activeDeployments) delete deployment.createdAt;
        }
        if (!/latestDeployment\s*\{[^}]*createdAt/.test(query)) delete data.serviceInstance.latestDeployment?.createdAt;
      }
      if (query.includes('environment(')) {
        assert.match(query, /environment\(id:\$env\)\s*\{\s*config\(decryptVariables:false\)/);
        assert.equal(variables.env, 'env');
        assert.equal(variables.service, 'api');
        data.environment = { config: { services: { api: { deploy: { multiRegionConfig: apiRegions(traces) } } } } };
      }
      const response = reply(data);
      const latest = services.web.latestDeployment;
      if (variables.service === 'web' && frontendAfterFailure && latest?.status === 'FAILED' && latest.id !== 'web-terminal')
        latest.status = frontendAfterFailure;
      if (retiredId?.startsWith(variables.service + '-') && retireOnRead) {
        retireOnRead();
        retireOnRead = undefined;
      }
      return response;
    }
    if (query.includes('deploymentEvents')) return reply({ deploymentEvents: { edges: [] } });
    if (query.includes('deployment(id:')) {
      exactReads.push(variables.id);
      if (variables.id === retiredId && retirementProof === 'missing') return reply({ deployment: null });
      if (variables.id === retiredId && retirementProof === 'different-id')
        return reply({ deployment: { id: 'different-id', status: 'REMOVED' } });
      return reply({ deployment: structuredClone(records.get(variables.id)) });
    }
    let mutation;
    let apply;
    if (/deployment(?:Stop|Remove)\(/.test(query)) {
      const field = query.includes('deploymentRemove') ? 'deploymentRemove' : 'deploymentStop';
      mutation = { kind: 'stop', id: variables.id };
      apply = (delay) => {
        const d = records.get(variables.id);
        const finish = () => {
          d.status = 'REMOVED';
          if (clearLatestOnRemoval) services.api.latestDeployment = null;
        };
        d.deploymentStopped = true;
        if (field === 'deploymentRemove') {
          if (delay === 'later') deferred.push(finish);
          else if (!delay) finish();
          if (delay) {
            const service = services[variables.id.split('-')[0]];
            service.activeDeployments = service.activeDeployments.filter(({ id }) => id !== variables.id);
          }
        }
        return reply({ [field]: true });
      };
    } else if (query.includes('deploymentRedeploy(')) {
      const id = variables.id.split('-')[0];
      mutation = { kind: 'redeploy', id: variables.id };
      apply = () => {
        const current = services[id];
        return reply({ deploymentRedeploy: launch(id, { source: current.source, deploy: records.get(variables.id).meta.serviceManifest.deploy }, 'redeploy') });
      };
    } else {
      assert.match(query, /environmentPatchCommit/);
      const [[id, config]] = Object.entries(variables.patch.services);
      mutation = { kind: 'patch', id, ...config };
      apply = () => { launch(id, config, 'patch'); return reply({ environmentPatchCommit: 'commit-id' }); };
    }
    traces.push(mutation);
    const error = fault(mutation, traces);
    if (['lost', 'lost-stop-delayed', 'lost-stop-unconfirmed'].includes(error)) {
      apply(error === 'lost-stop-delayed' ? 'later' : error === 'lost-stop-unconfirmed' ? 'never' : undefined);
      throw new Error('socket closed after acceptance');
    }
    if (error === 'unknown') throw new Error('socket closed, outcome unknown');
    if (error === 'refused' || error === 'retry') {
      const status = error === 'retry' ? 429 : 403;
      return { ok: false, status, json: async () => ({}) };
    }
    return apply();
  };
  const deferred = [];
  const result = deploy({
    app: 'firstout', commit: to, recoverFrom, root: new URL('../..', import.meta.url).pathname,
    env: {
      RAILWAY_TOKEN: 'synthetic', GITHUB_REF: refName, GITHUB_EVENT_NAME: event, GITHUB_SHA: head, GITHUB_RUN_ATTEMPT: attempt,
      FIRSTOUT_PYTHON_RECOVERY_COMMIT: approved, FIRSTOUT_PYTHON_API_DIGEST: digest('api', PY),
      FIRSTOUT_PYTHON_FRONTEND_DIGEST: digest('web', PY),
      FIRSTOUT_API_DIGEST: digest('api', to), FIRSTOUT_FRONTEND_DIGEST: digest('web', to),
      DEPLOY_TIMEOUT_SECONDS: '30',
    },
    revision: Object.assign((commit) => ({ runtime: commit === PY ? 'python' : 'rust', schema: legacyPolicy }),
      { isCutover: (commit) => commit === to && !noTransitionApproval }),
    inspectImage: (reference) => {
      lookups.push(reference);
      if (tagsUnavailable && !reference.includes('@')) throw new Error('tag unavailable');
      if (reference === missing || missing?.includes('@') && reference.endsWith('@' + missing.split('@')[1])) throw new Error('missing image');
      const id = reference.includes('backend') ? 'api' : 'web';
      const pin = reference.split('@')[1];
      const commit = pin?.slice(8, 48) ?? reference.match(/:([a-f0-9]{40})$/)[1];
      const rootDigest = digest(id, commit);
      const childDigest = child(id, commit);
      const digests = indexed.includes(commit) ? [childDigest, rootDigest] : [rootDigest];
      return { digests: pin === childDigest && indexed.includes(commit) ? [childDigest] : digests, commit: wrongRegistryCommit ?? commit };
    },
    fetch: simulate,
    sleep: async () => deferred.splice(0).forEach((fn) => fn()),
    log: (line) => logs.push(line),
  });
  return { result, traces, logs, exactReads, lookups, running: (id) => present(id).map((d) => d.meta.imageDigest), maxWriters: () => maxWriters };
}

const stop = (m) => m.kind === 'stop';
const patch = (id, commit) => (m) => m.kind === 'patch' && m.id === id && m.source.image.startsWith(image(id, commit));

const history = { id: 'api-history', createdAt: '2026-11-08T18:39:15.633Z', status: 'FAILED', deploymentStopped: true };
function showHistory(api) {
  if (!api.latestDeployment || api.latestDeployment.status === 'REMOVED') {
    api.activeDeployments = api.activeDeployments.filter(({ status }) => status !== 'REMOVED');
    api.latestDeployment = { ...history };
  }
}

test('transition: lost stop reply, old SUCCESS and no active writer; waits for teardown before proceeding', async () => {
  const sim = rehearsal({ fault: (m) => stop(m) && 'lost-stop-delayed' });
  await sim.result;
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
  assert.equal(sim.traces.filter(stop).length, 1);
  assert.equal(sim.maxWriters(), 1);
});

test('transition: empty active set and stale SUCCESS without REMOVED cannot launch anything', async () => {
  const sim = rehearsal({ fault: (m) => stop(m) && 'lost-stop-unconfirmed' });
  await assert.rejects(sim.result, /recovery incomplete/);
  assert.deepEqual(sim.traces, [{ kind: 'stop', id: 'api-old' }]);
  assert.deepEqual(sim.running('api'), []);
});

test('transition: unknown writer ID or creation time blocks removal before losing the only API', async () => {
  for (const invalid of [{ id: ' ' }, { id: ' api-old' }, { createdAt: undefined }, { createdAt: '2026-02-31T12:34:56.923Z' }]) {
    const sim = rehearsal({ inspectApi: (api) => { Object.assign(api.activeDeployments[0], invalid); } });
    await assert.rejects(sim.result, /API deployment ID and creation time/);
    assert.deepEqual(sim.traces, []);
  }
});

test('transition: history can first appear after exact removal or when restoring a rejected patch', async () => {
  for (const clearLatestOnRemoval of [false, true]) {
    for (const restore of [false, true]) {
      const sim = rehearsal({
        clearLatestOnRemoval,
        inspectApi: (api, traces, reads) => {
          if (reads.includes('api-old') && (!restore || traces.some(patch('api', RUST)))) showHistory(api);
        },
        fault: (m) => restore && patch('api', RUST)(m) && 'refused',
      });
      if (restore) await assert.rejects(sim.result, /previous deployments verified/);
      else await sim.result;
      assert.deepEqual(sim.running('api'), [digest('api', restore ? PY : RUST)]);
      assert.equal(sim.maxWriters(), 1);
    }
  }
});

test('transition: a historical failure never replaces exact removal proof or an empty active set', async () => {
  for (const active of [false, true]) {
    const sim = rehearsal({
      fault: (m) => !active && stop(m) && 'lost-stop-unconfirmed',
      inspectApi: (api, traces) => {
        if (!traces.some(stop)) return;
        api.latestDeployment = { ...history };
        api.activeDeployments = active ? [{ id: 'foreign-active', status: 'SUCCESS' }] : [];
      },
    });
    await assert.rejects(sim.result, /recovery incomplete/);
    if (!active) assert.ok(sim.exactReads.includes('api-old'));
    assert.deepEqual(sim.traces, [{ kind: 'stop', id: 'api-old' }]);
  }
});

test('transition: a different latest must be an older, explicitly stopped failure', async () => {
  for (const invalid of [{ status: 'SUCCESS' }, { status: 'PENDING' }, { status: 'CRASHED' }, { deploymentStopped: false },
    { deploymentStopped: undefined }, { id: '' }, { id: ' ' }, { id: ' foreign' }, { createdAt: null }, { createdAt: 'bad' },
    { createdAt: '2026-02-31T00:00:00.000Z' }, { createdAt: '2026-11-08' },
    { createdAt: '2026-12-19T12:34:56.923Z' }, { createdAt: '2026-12-21T00:00:00.000Z' }]) {
    const sim = rehearsal({ inspectApi: (api, traces) => {
      if (traces.some(stop)) api.latestDeployment = { ...history, ...invalid };
    } });
    await assert.rejects(sim.result, /recovery incomplete/);
    assert.deepEqual(sim.traces, [{ kind: 'stop', id: 'api-old' }]);
  }
});

test('transition: changed history, image or active set after a rejected patch prevents any second start', async () => {
  for (const change of [
    (api) => { api.latestDeployment.id = 'different-history'; },
    (api) => { api.latestDeployment.deploymentStopped = false; },
    (api) => { api.source.image = ref('api', NEXT); },
    (api) => { api.activeDeployments = [{ id: 'foreign-active', status: 'SUCCESS' }]; },
  ]) {
    const sim = rehearsal({
      fault: (m) => patch('api', RUST)(m) && 'retry',
      inspectApi: (api, traces) => {
        showHistory(api);
        if (traces.some(patch('api', RUST))) change(api);
      },
    });
    await assert.rejects(sim.result, /recovery incomplete/);
    assert.deepEqual(sim.traces.map((m) => m.kind), ['stop', 'patch']);
  }
});

test('transition: a delayed replacement is not confused with history after the configured image changes', async () => {
  let delayed = false;
  const sim = rehearsal({
    inspectApi: (api, traces) => {
      showHistory(api);
      if (!delayed && traces.some(patch('api', RUST))) {
        delayed = true;
        api.latestDeployment = { ...history };
        api.activeDeployments = [];
      }
    },
    fault: (m) => patch('api', RUST)(m) && 'lost',
  });
  await sim.result;
  assert.ok(delayed);
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
  assert.deepEqual(sim.traces.map((m) => m.kind), ['stop', 'patch', 'patch']);
});

test('transition: an unrelated earlier or unidentified deployment cannot become a replacement candidate', async () => {
  for (const invalid of [{ createdAt: history.createdAt }, { createdAt: null }, { id: ' ' }, { id: ' foreign' }]) {
    const sim = rehearsal({
      inspectApi: (api, traces) => {
        showHistory(api);
        if (traces.some(patch('api', RUST))) {
          api.latestDeployment = { ...api.latestDeployment, id: 'foreign', status: 'FAILED', ...invalid };
          api.activeDeployments = [];
        }
      },
    });
    await assert.rejects(sim.result, /recovery incomplete/);
    assert.deepEqual(sim.traces.map((m) => m.kind), ['stop', 'patch']);
  }
});

test('transition: a rejected patch can restore the exact stopped API despite a historical latest', async () => {
  const sim = rehearsal({
    inspectApi: showHistory, pinnedFrom: true,
    fault: (m) => patch('api', RUST)(m) && 'refused',
  });
  await assert.rejects(sim.result, /previous deployments verified/);
  assert.deepEqual(sim.traces.at(-1), { kind: 'redeploy', id: 'api-old' });
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
});

test('transition: already retired candidate with an older failed latest must be confirmed by its exact ID', async () => {
  for (const retirementProof of ['exact', 'missing', 'different-id']) {
    const sim = rehearsal({
      retiredCandidate: true, retirementProof, inspectApi: showHistory,
      outcome: (id, commit) => id === 'api' && commit === RUST ? 'FAILED' : 'SUCCESS',
    });
    const proven = retirementProof === 'exact';
    await assert.rejects(sim.result, proven ? /previous deployments verified/ : /recovery incomplete/);
    assert.ok(sim.exactReads.includes('api-1'));
    assert.deepEqual(sim.traces.filter(stop), [{ kind: 'stop', id: 'api-old' }]);
    assert.deepEqual(sim.running('api'), proven ? [digest('api', PY)] : []);
  }
});

test('transition: history can first appear while fencing a retired candidate or after its exact removal', async () => {
  for (const afterProof of [false, true]) {
    let retiredReads = 0;
    const sim = rehearsal({
      retiredCandidate: true,
      inspectApi: (api, traces, reads) => {
        if (api.latestDeployment === null && ++retiredReads > 1 && (!afterProof || reads.includes('api-1'))) showHistory(api);
      },
      outcome: (id, commit) => id === 'api' && commit === RUST ? 'FAILED' : 'SUCCESS',
    });
    await assert.rejects(sim.result, /previous deployments verified/);
    assert.ok(retiredReads > 1);
    assert.deepEqual(sim.exactReads, ['api-old', 'api-1']);
    assert.deepEqual(sim.traces.filter(stop), [{ kind: 'stop', id: 'api-old' }]);
    assert.deepEqual(sim.running('api'), [digest('api', PY)]);
  }
});

test('transition: refusal to remove Python leaves its original deployment active', async () => {
  const sim = rehearsal({ fault: (m) => stop(m) && 'refused' });
  await assert.rejects(sim.result, /previous deployments verified/);
  assert.deepEqual(sim.traces, [{ kind: 'stop', id: 'api-old' }]);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
});

test('transition: lost recovery patch reply is verified after fencing a crashed Rust deployment', async () => {
  const sim = rehearsal({
    outcome: (id, commit) => id === 'api' && commit === RUST ? 'CRASHED' : 'SUCCESS',
    fault: (m) => patch('api', PY)(m) && 'lost',
  });
  await assert.rejects(sim.result, /previous deployments verified/);
  assert.equal(sim.traces.filter(stop).length, 2);
  assert.equal(sim.traces.filter(patch('api', PY)).length, 1);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
  assert.equal(sim.maxWriters(), 1);
});

test('transition: a stopped writer with a rejected patch is recovered after a transient redeploy refusal', async () => {
  const sim = rehearsal({ pinnedFrom: true, fault: (m, calls) => {
    if (patch('api', RUST)(m)) return 'refused';
    if (m.kind === 'redeploy' && calls.filter((entry) => entry.kind === 'redeploy').length === 1) return 'retry';
  } });
  await assert.rejects(sim.result);
  assert.equal(sim.traces.filter((m) => m.kind === 'redeploy').length, 2);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
  assert.equal(sim.maxWriters(), 1);
});

test('transition: known-good recovery does not redeploy a snapshot with an old migration command', async () => {
  const sim = rehearsal({
    pinnedFrom: true, priorMigrations: ['uv run --no-sync python -m app.commands.release_migrate'],
    fault: (m) => patch('api', RUST)(m) && 'refused',
  });
  await assert.rejects(sim.result, /previous deployments verified/);
  assert.equal(sim.traces.filter((m) => m.kind === 'redeploy').length, 0);
  assert.deepEqual(sim.traces.findLast(patch('api', PY)).deploy.preDeployCommand, []);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
  assert.equal(sim.maxWriters(), 1);
});

test('transition: failed frontend after Rust starts restores both snapshots; recovery patch is retried', async () => {
  const sim = rehearsal({
    outcome: (id, commit) => id === 'web' && commit === RUST ? 'FAILED' : 'SUCCESS',
    fault: (m, calls) => patch('api', PY)(m) && calls.filter(patch('api', PY)).length === 1 && 'retry',
  });
  await assert.rejects(sim.result);
  assert.equal(sim.traces.filter(patch('api', PY)).length, 2);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
  assert.deepEqual(sim.running('web'), [digest('web', PY)]);
  assert.equal(sim.maxWriters(), 1);
  const rollback = sim.traces.findLast(patch('api', PY));
  assert.deepEqual(rollback.deploy, { startCommand: pythonStart, preDeployCommand: [], healthcheckPath: '/api/v1/ready' });
});

test('transition: refused rollback stop never starts Python beside Rust', async () => {
  const sim = rehearsal({
    outcome: (id, commit) => id === 'web' && commit === RUST ? 'FAILED' : 'SUCCESS',
    fault: (m) => stop(m) && m.id !== 'api-old' && 'refused',
  });
  await assert.rejects(sim.result, /recovery incomplete/);
  assert.equal(sim.traces.filter(patch('api', PY)).length, 0);
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
  assert.equal(sim.maxWriters(), 1);
});

test('transition: an accepted patch with a lost response is observed once', async () => {
  const sim = rehearsal({ fault: (m) => patch('api', RUST)(m) && 'lost' });
  await sim.result;
  assert.equal(sim.traces.filter(patch('api', RUST)).length, 1);
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
});

test('transition: unresolved patch ambiguity starts no second deployment', async () => {
  const sim = rehearsal({ fault: (m) => patch('api', RUST)(m) && 'unknown' });
  await assert.rejects(sim.result, /recovery incomplete/);
  assert.equal(sim.traces.filter(patch('api', RUST)).length, 1);
  assert.equal(sim.traces.filter((m) => m.kind === 'redeploy').length, 0);
  assert.deepEqual(sim.running('api'), []);
});

test('transition: a lost response to an accepted recovery redeploy is observed without repeating it', async () => {
  const sim = rehearsal({ pinnedFrom: true, fault: (m) => patch('api', RUST)(m) ? 'refused' : m.kind === 'redeploy' ? 'lost' : undefined });
  await assert.rejects(sim.result);
  assert.equal(sim.traces.filter((m) => m.kind === 'redeploy').length, 1);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
});

test('transition: manual recovery deploys both pinned Python-era images without pre-deploy', async () => {
  const sim = rehearsal({ from: RUST, to: PY, recoverFrom: RUST });
  await sim.result;
  assert.equal(sim.maxWriters(), 1);
  assert.deepEqual(sim.traces.filter((m) => m.kind === 'patch').map((m) => [m.source.image, m.deploy.startCommand, m.deploy.preDeployCommand]), [
    [ref('api', PY), pythonStart, []],
    [ref('web', PY), webStart, []],
  ]);
});

test('transition: a failed manual recovery restores Rust and its frontend on one writer', async () => {
  const sim = rehearsal({
    from: RUST, to: PY, recoverFrom: RUST,
    outcome: (id, commit) => id === 'web' && commit === PY ? 'FAILED' : 'SUCCESS',
  });
  await assert.rejects(sim.result);
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
  assert.deepEqual(sim.running('web'), [digest('web', RUST)]);
  assert.equal(sim.maxWriters(), 1);
  assert.deepEqual(sim.traces.findLast(patch('api', RUST)).deploy.preDeployCommand, []);
  assert.deepEqual(sim.traces.findLast(patch('web', RUST)).deploy, {
    startCommand: webStart, preDeployCommand: [], healthcheckPath: '/healthz',
  });
});

test('transition: identifiable Rust to Rust remains a rolling release without stop calls', async () => {
  const sim = rehearsal({ from: RUST, to: NEXT, apiReplicas: null, apiRegions: () => assert.fail('unexpected environment read') });
  await sim.result;
  assert.equal(sim.traces.filter(stop).length, 0);
  assert.deepEqual(sim.running('api'), [digest('api', NEXT)]);
});

test('transition: unknown, invalid or multiple regional replicas block removal even with a legacy count of one', async () => {
  for (const regions of [undefined, null, {}, [{ numReplicas: 1 }], { '': { numReplicas: 1 } },
    { west: {} }, { west: { numReplicas: '1' } }, { west: { numReplicas: 0 } },
    { west: { numReplicas: 2 } }, { west: { numReplicas: 1 }, east: { numReplicas: 1 } }]) {
    const sim = rehearsal({ apiRegions: () => regions });
    await assert.rejects(sim.result, /exactly one configured API replica/);
    assert.deepEqual(sim.traces, []);
  }
});

test('transition: a rejected removal is not retried after the replica count changes', async () => {
  const sim = rehearsal({
    apiRegions: (traces) => ({ west: { numReplicas: traces.some(stop) ? 2 : 1 } }),
    fault: (m) => stop(m) && 'retry',
  });
  await assert.rejects(sim.result);
  assert.deepEqual(sim.traces, [{ kind: 'stop', id: 'api-old' }]);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
});

test('transition: changed regional placement after API removal blocks both activation and restoration', async () => {
  const sim = rehearsal({
    apiReplicas: null, clearLatestOnRemoval: true,
    apiRegions: (traces) => ({ west: { numReplicas: traces.some(stop) ? 2 : 1 } }),
  });
  await assert.rejects(sim.result, /recovery incomplete/);
  assert.deepEqual(sim.traces, [{ kind: 'stop', id: 'api-old' }]);
});

for (const [label, args] of Object.entries({
  'tag dispatch': { refName: 'refs/tags/firstout-last-python' },
  'non-dispatch recovery': { event: 'push' },
  'ordinary dispatch of a Python commit': { recoverFrom: '' },
  'wrong expected Rust commit': { recoverFrom: NEXT },
  'unapproved Python commit': { approved: NEXT },
  'missing Python frontend digest': { missing: ref('web', PY) },
  'schema ahead of baseline': { ready: { schema_revision: '00000000000001' } },
  'policy ahead of baseline': { legacyPolicy: '00000000000001' },
  'multiple API replicas': { apiReplicas: 2 },
  'different active deployment': { activeMismatch: true },
  'different running image digest': { digestMismatch: true },
  'wrong OCI source commit': { wrongRegistryCommit: NEXT },
  'recovery rerun': { attempt: '2' },
})) {
  test(`transition: ${label} is rejected before any mutation`, async () => {
    const sim = rehearsal({ from: RUST, to: PY, recoverFrom: RUST, ...args });
    await assert.rejects(sim.result);
    assert.deepEqual(sim.traces, []);
  });
}

test('transition: exact retired candidate permits recovery with no latest deployment', async () => {
  const sim = rehearsal({ retiredCandidate: true, outcome: (id, commit) => id === 'api' && commit === RUST ? 'FAILED' : 'SUCCESS' });
  await assert.rejects(sim.result, /previous deployments verified/);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
  assert.equal(sim.traces.filter(stop).length, 1);
});

for (const from of [PY, RUST]) {
  const to = from === PY ? RUST : PY;
  const direction = from === PY ? 'Python to Rust' : 'Rust to Python';
  const base = { from, to, recoverFrom: from === RUST ? RUST : '', pinnedFrom: true };

  test(`transition: ${direction} proves exact removal when latest falls back to a stopped, older failure`, async () => {
    const sim = rehearsal({ ...base, apiReplicas: null, inspectApi: showHistory, fault: (m) => stop(m) && 'lost' });
    await sim.result;
    assert.deepEqual(sim.exactReads, ['api-old']);
    assert.deepEqual(sim.traces.filter(stop), [{ kind: 'stop', id: 'api-old' }]);
    assert.deepEqual(sim.running('api'), [digest('api', to)]);
    assert.deepEqual(sim.running('web'), [digest('web', to)]);
    assert.equal(sim.maxWriters(), 1);
  });

  test(`transition: ${direction} verifies regional replicas with null legacy count and no latest after removal`, async () => {
    const sim = rehearsal({ ...base, apiReplicas: null, clearLatestOnRemoval: true });
    await sim.result;
    assert.deepEqual(sim.running('api'), [digest('api', to)]);
    assert.equal(sim.maxWriters(), 1);
  });

  test(`transition: ${direction} restores the pair after exact frontend retirement`, async () => {
    const sim = rehearsal({
      ...base, retiredCandidate: 'web', indexed: [from], tagsUnavailable: true,
      reportDigest: (id, commit) => commit === from ? child(id, commit) : digest(id, commit),
      outcome: (id, commit) => id === 'web' && commit === to ? 'FAILED' : 'SUCCESS',
    });
    await assert.rejects(sim.result, /previous deployments verified/);
    assert.ok(sim.exactReads.includes('web-2'));
    assert.deepEqual(sim.running('api'), [child('api', from)]);
    assert.deepEqual(sim.running('web'), [child('web', from)]);
    assert.deepEqual(sim.traces.filter((m) => patch('api', from)(m) || patch('web', from)(m)).map((m) => [m.source.image, m.deploy.preDeployCommand]), [
      [ref('web', from), []], [ref('api', from), []],
    ]);
    assert.equal(sim.maxWriters(), 1);
  });

  test(`transition: ${direction} holds the API if frontend retirement is unproved`, async () => {
    for (const retirementProof of ['missing', 'different-id', 'foreign-active']) {
      const sim = rehearsal({
        ...base, retirementProof, retiredCandidate: 'web',
        outcome: (id, commit) => id === 'web' && commit === to ? 'FAILED' : 'SUCCESS',
      });
      await assert.rejects(sim.result, /recovery incomplete/);
      assert.equal(sim.traces.filter(patch('api', from)).length, 0);
      assert.equal(sim.traces.filter(patch('web', from)).length, 0);
      assert.deepEqual(sim.running('api'), [digest('api', to)]);
      assert.equal(sim.maxWriters(), 1);
    }
  });

  test(`transition: ${direction} can start an approved index when Railway reports the selected child`, async () => {
    const sim = rehearsal({ ...base, indexed: [to], tagsUnavailable: true,
      reportDigest: (id, commit) => commit === to ? child(id, commit) : digest(id, commit),
    });
    await sim.result;
    assert.deepEqual(sim.running('api'), [child('api', to)]);
    assert.deepEqual(sim.running('web'), [child('web', to)]);
    assert.deepEqual(sim.traces.filter(({ kind }) => kind === 'patch').map(({ source }) => source.image), [ref('api', to), ref('web', to)]);
    assert.ok(sim.lookups.every((lookup) => lookup.includes('@')));
    assert.equal(sim.maxWriters(), 1);
  });
}

test('rolling: retry a terminal failed exact target once and bind the new deployment after a lost reply', async () => {
  const sim = rehearsal({
    from: RUST, to: NEXT, latestAttempt: 'FAILED', noOpPatch: true, indexed: [NEXT],
    reportDigest: (id, commit) => commit === NEXT ? child(id, commit) : digest(id, commit),
    fault: (m) => m.kind === 'redeploy' && 'lost',
  });
  await sim.result;
  assert.deepEqual(sim.traces, [{ kind: 'redeploy', id: 'api-terminal' }, sim.traces.find(patch('web', NEXT))]);
  assert.deepEqual(sim.running('api'), [child('api', NEXT)]);
  assert.deepEqual(sim.running('web'), [child('web', NEXT)]);
});

test('rolling: a failed frontend after deliberate retry restores both snapshots with migrations suppressed', async () => {
  const sim = rehearsal({
    from: RUST, to: NEXT, latestAttempt: 'FAILED', noOpPatch: true, priorMigrations: ['/app/release'],
    outcome: (id, commit) => id === 'web' && commit === NEXT ? 'FAILED' : 'SUCCESS',
  });
  await assert.rejects(sim.result, /previous deployments verified/);
  assert.equal(sim.traces.filter((m) => m.kind === 'redeploy').length, 1);
  assert.deepEqual(sim.traces.findLast(patch('api', RUST)).deploy.preDeployCommand, []);
  assert.deepEqual(sim.traces.findLast(patch('web', RUST)).deploy.preDeployCommand, []);
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
  assert.deepEqual(sim.running('web'), [digest('web', RUST)]);
});

test('rolling: a failed frontend retry restores the API even if the original already serves the target', async () => {
  for (const webFrom of [NEXT, RUST]) {
    const sim = rehearsal({
      from: RUST, webFrom, to: NEXT, latestAttempt: 'FAILED', latestService: 'web',
      pinnedFrom: true, noOpPatch: true, priorMigrations: ['/app/release'],
      outcome: (id, _, kind) => id === 'web' && kind === 'redeploy' ? 'FAILED' : 'SUCCESS',
    });
    await assert.rejects(sim.result, /previous deployments verified/);
    assert.deepEqual(sim.traces[1], { kind: 'redeploy', id: 'web-terminal' });
    assert.equal(sim.traces.filter((m) => m.kind === 'patch' && m.id === 'web').length, webFrom === NEXT ? 0 : 1);
    assert.deepEqual(sim.traces.findLast(patch('api', RUST)).deploy.preDeployCommand, []);
    assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
    assert.deepEqual(sim.running('web'), [digest('web', webFrom)]);
  }
});

for (const reportDigest of [digest, child]) {
  for (const status of ['DEPLOYING', 'CRASHED', 'FAILED']) {
    test(`rolling: unresolved frontend retry (${reportDigest.name}, ${status}) permits no further mutations`, async () => {
      const sim = rehearsal({
        from: RUST, webFrom: NEXT, to: NEXT, latestAttempt: 'FAILED', latestService: 'web',
        pinnedFrom: true, noOpPatch: true, indexed: [RUST, NEXT], reportDigest,
        outcome: (id, _, kind) => id === 'web' && kind === 'redeploy' ? status : 'SUCCESS',
        frontendAfterFailure: 'DEPLOYING',
      });
      await assert.rejects(sim.result, /recovery incomplete/);
      assert.deepEqual(sim.traces.map(({ kind, id }) => [kind, id]), [['patch', 'api'], ['redeploy', 'web-terminal']]);
      assert.deepEqual(sim.running('api'), [reportDigest('api', NEXT)]);
    });
  }
}

test('rolling: a verified serving child does not imply the configured tag is pinned', async () => {
  const sim = rehearsal({ from: RUST, to: RUST, indexed: [RUST], reportDigest: child });
  await sim.result;
  assert.deepEqual(sim.traces, []);
  for (const id of ['api', 'web']) {
    assert.ok(sim.logs.some((line) => line.includes(child(id, RUST)) && line.endsWith(`source ${image(id, RUST)}`)));
  }
});

test('rolling: unbound retry does not repeat the redeploy or claim the old pair was restored', async () => {
  const sim = rehearsal({ from: RUST, to: NEXT, latestAttempt: 'FAILED', noOpPatch: true,
    fault: (m) => m.kind === 'redeploy' && 'unknown' });
  await assert.rejects(sim.result, /recovery incomplete/);
  assert.deepEqual(sim.traces, [{ kind: 'redeploy', id: 'api-terminal' }]);
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
});

test('transition: a foreign observed digest cannot be attributed to an active index by a matching SHA alone', async () => {
  const sim = rehearsal({ from: RUST, to: PY, recoverFrom: RUST, pinnedFrom: true, indexed: [RUST],
    reportDigest: (id, commit) => commit === RUST ? digest(id, commit).slice(0, -1) + '2' : digest(id, commit) });
  await assert.rejects(sim.result, /registry digest and source revision do not match/);
  assert.deepEqual(sim.traces, []);
});

test('rolling: an immutable direct target with an unrelated reported digest cannot be called healthy', async () => {
  const sim = rehearsal({ from: RUST, to: NEXT, reportDigest: (id, commit) => commit === NEXT ? child(id, commit) : digest(id, commit) });
  await assert.rejects(sim.result, /recovery incomplete/);
  assert.equal(sim.traces.filter(patch('web', NEXT)).length, 0);
});

test('transition: omitted migration setting on an already pinned snapshot uses the known-good redeploy', async () => {
  const sim = rehearsal({ pinnedFrom: true, priorMigrations: 'omit', fault: (m) => patch('api', RUST)(m) && 'refused' });
  await assert.rejects(sim.result, /previous deployments verified/);
  assert.equal(sim.traces.filter((m) => m.kind === 'redeploy').length, 1);
  assert.deepEqual(sim.running('api'), [digest('api', PY)]);
});

test('rolling: terminal failed latest does not displace the healthy Rust origin', async () => {
  const sim = rehearsal({ from: RUST, to: 'd'.repeat(40), latestAttempt: 'FAILED' });
  await sim.result;
  assert.equal(sim.traces.filter(stop).length, 0);
  assert.deepEqual(sim.running('api'), [digest('api', 'd'.repeat(40))]);
});

test('rolling: independently attributed Rust frontend from an older commit can converge with the API', async () => {
  const sim = rehearsal({ from: RUST, webFrom: 'd'.repeat(40), to: NEXT });
  await sim.result;
  assert.equal(sim.traces.filter(stop).length, 0);
  assert.deepEqual(sim.running('api'), [digest('api', NEXT)]);
  assert.deepEqual(sim.running('web'), [digest('web', NEXT)]);
});

test('rolling: pending latest and a mixed-runtime origin pair are refused', async () => {
  for (const options of [{ latestAttempt: 'DEPLOYING' }, { webFrom: PY }]) {
    const sim = rehearsal({ from: RUST, to: NEXT, ...options });
    await assert.rejects(sim.result);
    assert.deepEqual(sim.traces, []);
  }
});

test('transition: later pushes and reruns cannot recross after restoration; a new reviewed push can', async () => {
  for (const options of [{ noTransitionApproval: true }, { attempt: '2' }, { event: 'workflow_dispatch' }]) {
    const sim = rehearsal({ pinnedFrom: true, ...options });
    await assert.rejects(sim.result, /reviewed cutover/);
    assert.deepEqual(sim.traces, []);
  }
  await rehearsal({ pinnedFrom: true }).result;
});

test('transition: a pending cutover replaced in CI or CD cannot pass on the next push', async () => {
  for (const stage of ['CI', 'CD']) {
    // At either stage a newer push takes the pending slot and keeps the
    // already-reviewed generation. A fresh generation is its own push.
    const queued = rehearsal({ to: NEXT, noTransitionApproval: true });
    await assert.rejects(queued.result, /reviewed cutover/, stage);
    assert.deepEqual(queued.traces, []);
    const wrongHead = rehearsal({ to: RUST, head: NEXT });
    await assert.rejects(wrongHead.result, /reviewed cutover/, stage);
    assert.deepEqual(wrongHead.traces, []);
    const reauthorized = rehearsal({ to: 'd'.repeat(40) });
    await reauthorized.result;
    assert.equal(reauthorized.maxWriters(), 1);
  }
});

test('rolling: a full ordinary rerun with a fresh artifact pair can release on attempt two', async () => {
  const sim = rehearsal({ from: RUST, to: NEXT, attempt: '2', noTransitionApproval: true });
  await sim.result;
  assert.equal(sim.traces.filter(stop).length, 0);
  assert.deepEqual(sim.running('api'), [digest('api', NEXT)]);
  assert.deepEqual(sim.running('web'), [digest('web', NEXT)]);
});

test('transition: approved Python digests survive Python tag loss', async () => {
  const sim = rehearsal({ from: RUST, to: PY, recoverFrom: RUST, missing: image('web', PY) });
  await sim.result;
  assert.deepEqual(sim.running('web'), [digest('web', PY)]);
});

test('transition: unresolved frontend start keeps the new API pending pair reconciliation', async () => {
  const sim = rehearsal({ fault: (m) => patch('web', RUST)(m) && 'unknown' });
  await assert.rejects(sim.result, /recovery incomplete/);
  assert.deepEqual(sim.running('api'), [digest('api', RUST)]);
  assert.deepEqual(sim.running('web'), [digest('web', PY)]);
  assert.equal(sim.traces.filter(stop).length, 1);
});

test('transition: missing Firstout token names the GitHub environment secret before any request', async () => {
  let requests = 0;
  await assert.rejects(deploy({
    app: 'firstout', commit: RUST, root: new URL('../..', import.meta.url).pathname,
    env: { RAILWAY_TOKEN: '' },
    fetch: async () => { requests++; throw new Error('unexpected provider call'); },
  }), /firstout GitHub environment requires the FIRSTOUT_RAILWAY_TOKEN secret/);
  assert.equal(requests, 0);
});

test('transition: Firstout cannot fall back to rolling deployment with a missing or invalid generation', async (t) => {
  const root = mkdtempSync(join(tmpdir(), 'firstout-release-config-'));
  t.after(() => rmSync(root, { force: true, recursive: true }));
  const project = (part) => JSON.parse(readFileSync(new URL(`../../apps/firstout/${part}/project.json`, import.meta.url), 'utf8'));
  const api = project('backend');
  const web = project('frontend');
  for (const part of [api, web]) mkdirSync(join(root, part.name));
  for (const [generation, misplaced] of [[undefined], [0], [-1], [1.5], ['1'], [true], [undefined, 1], [1, 1]]) {
    api.metadata.deploy.services[0].runtimeTransition = generation;
    web.metadata.deploy.services[0].runtimeTransition = misplaced;
    for (const part of [api, web]) writeFileSync(join(root, part.name, 'project.json'), JSON.stringify(part));
    let requests = 0;
    await assert.rejects(deploy({
      app: 'firstout', commit: RUST, root,
      env: { RAILWAY_TOKEN: 'synthetic', GITHUB_REF: 'refs/heads/main', GITHUB_RUN_ATTEMPT: '2' },
      fetch: async () => { requests++; throw new Error('unexpected provider call'); },
    }), /runtimeTransition/);
    assert.equal(requests, 0);
  }
});

test('transition: classify only reviewed first-parent commits without a historical checkout', (t) => {
  const root = mkdtempSync(join(tmpdir(), 'firstout-release-history-'));
  t.after(() => rmSync(root, { force: true, recursive: true }));
  const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim();
  const backend = join(root, 'apps/firstout/backend');
  const config = (startCommand, preDeployCommand, runtimeTransition) => JSON.stringify({
    metadata: { deploy: { services: [{ name: 'firstout-api', startCommand, preDeployCommand, runtimeTransition, healthcheckPath: '/api/v1/ready' }] } },
  });
  git('init', '-q', '-b', 'main');
  git('config', 'user.email', 'synthetic@example.test');
  git('config', 'user.name', 'Synthetic');
  mkdirSync(join(backend, 'migrations/versions'), { recursive: true });
  const frontend = join(root, 'apps/firstout/frontend');
  mkdirSync(frontend);
  writeFileSync(join(frontend, 'project.json'), JSON.stringify({
    metadata: { deploy: { services: [{ name: 'firstout-frontend', startCommand: webStart, healthcheckPath: '/healthz' }] } },
  }));
  writeFileSync(join(backend, 'migrations/versions/153_home_page.py'), 'raise AssertionError("never executed")');
  writeFileSync(join(backend, 'project.json'), config(pythonStart, 'uv run --no-sync python -m app.commands.release_migrate'));
  git('add', '.');
  git('commit', '-qm', 'Python');
  const python = git('rev-parse', 'HEAD');
  const side = git('commit-tree', git('rev-parse', 'HEAD^{tree}'), '-p', python, '-m', 'Side commit');
  mkdirSync(join(backend, 'db'));
  writeFileSync(join(backend, 'project.json'), config(undefined, '/app/release', 1));
  writeFileSync(join(backend, 'db/release_policy.json'), JSON.stringify({ target_revision: BASELINE }));
  git('add', '.');
  const merged = git('commit-tree', git('write-tree'), '-p', python, '-p', side, '-m', 'Rust');
  git('update-ref', 'HEAD', merged, python);
  assert.throws(() => mainRevisions(root, { GITHUB_SHA: python }), /trusted main workflow checkout/);
  const revision = mainRevisions(root, { GITHUB_SHA: merged });
  assert.throws(() => revision(side), /outside the trusted main history/);
  assert.deepEqual(revision(python), { runtime: 'python', schema: BASELINE });
  assert.deepEqual(revision(merged), { runtime: 'rust', schema: BASELINE });
  assert.equal(git('rev-parse', 'HEAD'), merged);
  assert.equal(revision.isCutover(merged), true, 'the SHA is generated by the squash, after the configuration is reviewed');
  const later = git('commit-tree', git('write-tree'), '-p', merged, '-m', 'Ordinary Rust change');
  git('update-ref', 'HEAD', later, merged);
  assert.equal(mainRevisions(root, { GITHUB_SHA: later }).isCutover(later), false);
  writeFileSync(join(backend, 'project.json'), config(undefined, '/app/release', 2));
  git('add', '.');
  const reauthorized = git('commit-tree', git('write-tree'), '-p', later, '-m', 'Reviewed reauthorization');
  git('update-ref', 'HEAD', reauthorized, later);
  assert.equal(mainRevisions(root, { GITHUB_SHA: reauthorized }).isCutover(reauthorized), true);
});

test('transition: manifest proof prefers the amd64 child and tolerates build attestations', () => {
  const index = digest('api', NEXT);
  const amd64 = digest('api', RUST);
  const entries = [
    { digest: amd64, platform: { os: 'linux', architecture: 'amd64' } },
    { digest: digest('web', RUST), platform: { os: 'unknown', architecture: 'unknown' } },
  ];
  assert.deepEqual(manifestDigests({ digest: index, manifests: entries }), [amd64, index]);
  assert.deepEqual(manifestDigests({ digest: amd64 }, { os: 'linux', architecture: 'amd64' }), [amd64]);
  assert.throws(() => manifestDigests({ digest: index, manifests: entries.slice(1) }), /linux\/amd64/);
});

test('transition: a single manifest requires Linux amd64 image configuration', () => {
  const manifest = { digest: digest('api', RUST) };
  assert.deepEqual(manifestDigests(manifest, { os: 'linux', architecture: 'amd64' }), [manifest.digest]);
  assert.throws(() => manifestDigests(manifest), /linux\/amd64/);
  assert.throws(() => manifestDigests(manifest, { os: 'linux', architecture: 'arm64' }), /linux\/amd64/);
});
