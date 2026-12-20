import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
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
const ref = (id, commit) => `${image(id, commit)}@${digest(id, commit)}`;
const reply = (data, status = 200) => ({ ok: status < 400, status, json: async () => ({ data }) });

function rehearsal({
  from = PY, to = RUST, recoverFrom = '', refName = 'refs/heads/main', event = 'workflow_dispatch',
  fault = () => undefined, outcome = () => 'SUCCESS', missing, ready = {}, activeMismatch,
  approved = PY, apiReplicas = 1, pinnedFrom = false, priorMigrations = [], legacyPolicy = BASELINE, digestMismatch, noTransitionApproval, forbidActive,
} = {}) {
  const traces = [];
  const logs = [];
  const records = new Map();
  let next = 0;
  let maxWriters = 0;
  const services = Object.fromEntries(['api', 'web'].map((id) => {
    const startCommand = id === 'api' ? from === PY ? pythonStart : null : webStart;
    const healthcheckPath = id === 'api' ? '/api/v1/ready' : '/healthz';
    const deploy = { startCommand, healthcheckPath, preDeployCommand: id === 'api' ? priorMigrations : [] };
    const deployment = { id: `${id}-old`, status: 'SUCCESS', deploymentStopped: false, meta: { imageDigest: digest(id, from), serviceManifest: { deploy } } };
    records.set(deployment.id, deployment);
    return [id, { numReplicas: id === 'api' ? apiReplicas : 1, source: { image: pinnedFrom ? ref(id, from) : image(id, from) }, deploy, latestDeployment: deployment, activeDeployments: [deployment] }];
  }));
  const present = (id) => services[id].activeDeployments.filter((d) => !d.deploymentStopped && d.status !== 'REMOVED');
  const launch = (id, config, kind) => {
    const service = services[id];
    const commit = config.source.image.match(/:([a-f0-9]{40})(?:@|$)/)[1];
    const status = outcome(id, commit, kind);
    const deployment = {
      id: `${id}-${++next}`, status, deploymentStopped: false,
      meta: { imageDigest: digest(id, commit), serviceManifest: { deploy: config.deploy } },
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
    return deployment;
  };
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
      return reply({ serviceInstance: structuredClone(services[variables.service]) });
    }
    if (query.includes('deploymentEvents')) return reply({ deploymentEvents: { edges: [] } });
    if (query.includes('deployment(id:')) return reply({ deployment: structuredClone(records.get(variables.id)) });
    let mutation;
    let apply;
    if (/deployment(?:Stop|Remove)\(/.test(query)) {
      const field = query.includes('deploymentRemove') ? 'deploymentRemove' : 'deploymentStop';
      mutation = { kind: 'stop', id: variables.id };
      apply = (delay) => {
        const d = records.get(variables.id);
        const finish = () => { d.status = 'REMOVED'; };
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
        return reply({ deploymentRedeploy: launch(id, current, 'redeploy') });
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
      RAILWAY_TOKEN: 'synthetic', GITHUB_REF: refName, GITHUB_EVENT_NAME: event, GITHUB_SHA: NEXT,
      FIRSTOUT_PYTHON_RECOVERY_COMMIT: approved, FIRSTOUT_PYTHON_API_DIGEST: digest('api', PY),
      FIRSTOUT_PYTHON_FRONTEND_DIGEST: digest('web', PY), FIRSTOUT_TRANSITION_APPROVED: noTransitionApproval ? '' : 'true',
      DEPLOY_TIMEOUT_SECONDS: '30',
    },
    revision: (commit) => ({ runtime: commit === PY ? 'python' : 'rust', schema: legacyPolicy }),
    inspectImage: (reference) => {
      if (reference === missing) throw new Error('missing image');
      const commit = reference.match(/:([a-f0-9]{40})(?:@|$)/)[1];
      return [digest(reference.includes('backend') ? 'api' : 'web', commit)];
    },
    fetch: simulate,
    sleep: async () => deferred.splice(0).forEach((fn) => fn()),
    log: (line) => logs.push(line),
  });
  return { result, traces, logs, running: (id) => present(id).map((d) => d.meta.imageDigest), maxWriters: () => maxWriters };
}

const stop = (m) => m.kind === 'stop';
const patch = (id, commit) => (m) => m.kind === 'patch' && m.id === id && m.source.image.startsWith(image(id, commit));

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
  const sim = rehearsal({ from: RUST, to: NEXT });
  await sim.result;
  assert.equal(sim.traces.filter(stop).length, 0);
  assert.deepEqual(sim.running('api'), [digest('api', NEXT)]);
});

for (const [label, args] of Object.entries({
  'tag dispatch': { refName: 'refs/tags/firstout-last-python' },
  'non-dispatch recovery': { event: 'push' },
  'ordinary dispatch of a Python commit': { recoverFrom: '' },
  'wrong expected Rust commit': { recoverFrom: NEXT },
  'unapproved Python commit': { approved: NEXT },
  'missing Python frontend image': { missing: image('web', PY) },
  'schema ahead of baseline': { ready: { schema_revision: '00000000000001' } },
  'policy ahead of baseline': { legacyPolicy: '00000000000001' },
  'multiple API replicas': { apiReplicas: 2 },
  'different active deployment': { activeMismatch: true },
  'different running image digest': { digestMismatch: true },
  'transition capability unapproved': { noTransitionApproval: true },
})) {
  test(`transition: ${label} is rejected before any mutation`, async () => {
    const sim = rehearsal({ from: RUST, to: PY, recoverFrom: RUST, ...args });
    await assert.rejects(sim.result);
    assert.deepEqual(sim.traces, []);
  });
}

test('transition: classify only reviewed first-parent commits without a historical checkout', (t) => {
  const root = mkdtempSync(join(tmpdir(), 'firstout-release-history-'));
  t.after(() => rmSync(root, { force: true, recursive: true }));
  const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim();
  const backend = join(root, 'apps/firstout/backend');
  const config = (startCommand, preDeployCommand) => JSON.stringify({
    metadata: { deploy: { services: [{ name: 'firstout-api', startCommand, preDeployCommand, healthcheckPath: '/api/v1/ready' }] } },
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
  writeFileSync(join(backend, 'project.json'), config(undefined, '/app/release'));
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
});

test('transition: manifest proof prefers the amd64 child and tolerates build attestations', () => {
  const index = digest('api', NEXT);
  const amd64 = digest('api', RUST);
  const entries = [
    { digest: amd64, platform: { os: 'linux', architecture: 'amd64' } },
    { digest: digest('web', RUST), platform: { os: 'unknown', architecture: 'unknown' } },
  ];
  assert.deepEqual(manifestDigests({ digest: index, manifests: entries }), [amd64, index]);
  assert.deepEqual(manifestDigests({ digest: amd64 }), [amd64]);
  assert.throws(() => manifestDigests({ digest: index, manifests: entries.slice(1) }), /linux\/amd64/);
});
