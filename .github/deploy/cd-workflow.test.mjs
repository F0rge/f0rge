import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

const workflow = readFileSync(new URL('../workflows/cd.yml', import.meta.url), 'utf8');
const ci = readFileSync(new URL('../workflows/ci.yml', import.meta.url), 'utf8');
const inputCheck = workflow.match(/name: Validate release inputs\n[^]*?\s+run: \|\n((?: {10}.+\n)+)/)[1];
const check = (env) => spawnSync('bash', ['--noprofile', '--norc', '-eo', 'pipefail', '-c', inputCheck], {
  env: {
    PATH: process.env.PATH,
    COMMIT: 'b'.repeat(40),
    RECOVER_FROM: 'a'.repeat(40),
    APP: 'firstout',
    GITHUB_EVENT_NAME: 'workflow_dispatch',
    GITHUB_REF: 'refs/heads/main',
    ...env,
  },
}).status;

test('CD validates Firstout recovery inputs before checkout, registry checks or provider access', () => {
  assert.equal(check({}), 0);
  assert.equal(check({ RECOVER_FROM: '', GITHUB_EVENT_NAME: 'push' }), 0);
  assert.equal(check({ RECOVER_FROM: '' }), 1);
  assert.equal(check({ RECOVER_FROM: '', INPUT_API_DIGEST: 'sha256:' + 'd'.repeat(64), INPUT_FRONTEND_DIGEST: 'sha256:' + 'e'.repeat(64) }), 0);
  assert.equal(check({ APP: 'marrow', RECOVER_FROM: '' }), 0);
  for (const env of [
    { GITHUB_REF: 'refs/tags/firstout-last-python' }, { GITHUB_REF: 'refs/heads/other' },
    { APP: 'marrow' }, { RECOVER_FROM: 'short' }, { COMMIT: 'short' }, { GITHUB_EVENT_NAME: 'push' },
  ]) assert.equal(check(env), 1, JSON.stringify(env));
  assert.ok(workflow.indexOf('name: Validate release inputs') < workflow.indexOf('uses: actions/checkout'));
  assert.ok(workflow.indexOf('name: Every image of the App exists') < workflow.indexOf('name: Release\n'));
  assert.match(workflow, /concurrency:\n\s+group: release-\$\{\{ matrix.app \}\}\n\s+cancel-in-progress: false/);
  assert.doesNotMatch(workflow, /^\s+ref:/m);
});

test('CD verifies recovery through immutable controller inputs and isolates Firstout credentials from old workflows', () => {
  const ordinaryImageCheck = workflow.match(/name: Every image of the App exists for this commit\n([^]*?)      - name: Release/)[1];
  assert.match(ordinaryImageCheck, /if: matrix\.app != 'firstout'/);
  assert.match(workflow, /matrix\.app == 'firstout' && secrets\.FIRSTOUT_RAILWAY_TOKEN/);
  assert.match(workflow, /matrix\.app != 'firstout' && secrets\.RAILWAY_TOKEN/);
  assert.doesNotMatch(workflow, /FIRSTOUT_TRANSITION_APPROVED/);
});

test('automatic Firstout CD selects image digests from the current CI attempt', () => {
  assert.match(ci, /name: firstout-images-\$\{\{ github.run_attempt \}\}/);
  assert.match(workflow, /name: firstout-images-\$\{\{ github.run_attempt \}\}/);
  assert.doesNotMatch(workflow, /run-id:/);
  assert.match(workflow, /cat release-images\/firstout-backend/);
  assert.match(workflow, /cat release-images\/firstout-frontend/);
});

test('Firstout CD exports only the recorded CI digest pair', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'firstout-cd-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const files = join(dir, 'release-images');
  mkdirSync(files);
  const api = 'sha256:' + 'd'.repeat(64);
  const frontend = 'sha256:' + 'e'.repeat(64);
  const script = workflow.match(/name: Select Firstout Rust image digests\n[^]*?\s+run: \|\n((?: {10}.+\n)+)/)[1];
  const output = join(dir, 'github-env');
  const run = () => spawnSync('bash', ['--noprofile', '--norc', '-eo', 'pipefail', '-c', script], {
    cwd: dir, env: { PATH: process.env.PATH, GITHUB_EVENT_NAME: 'push', GITHUB_ENV: output },
  }).status;
  // A partial rerun has no downloaded pair for the new attempt.
  assert.equal(run(), 1);
  assert.throws(() => readFileSync(output, 'utf8'), /ENOENT/);
  writeFileSync(join(files, 'firstout-backend'), api + '\n');
  assert.equal(run(), 1);
  assert.throws(() => readFileSync(output, 'utf8'), /ENOENT/);
  // A full rerun has both fresh receipts and exports precisely that pair.
  writeFileSync(join(files, 'firstout-frontend'), frontend + '\n');
  assert.equal(run(), 0);
  assert.equal(readFileSync(output, 'utf8'), `FIRSTOUT_API_DIGEST=${api}\nFIRSTOUT_FRONTEND_DIGEST=${frontend}\n`);
  writeFileSync(join(files, 'firstout-frontend'), frontend + '\nFIRSTOUT_API_DIGEST=arbitrary\n');
  assert.equal(run(), 1);
  assert.equal(readFileSync(output, 'utf8'), `FIRSTOUT_API_DIGEST=${api}\nFIRSTOUT_FRONTEND_DIGEST=${frontend}\n`);
});

test('CI and CD keep their existing concurrency groups without canceling an in-progress main release', () => {
  assert.match(ci, /concurrency:\n\s+group: ci-\$\{\{ github.ref \}\}\n\s+cancel-in-progress: \$\{\{ github.event_name == 'pull_request' \}\}/);
  assert.match(workflow, /concurrency:\n\s+group: release-\$\{\{ matrix.app \}\}\n\s+cancel-in-progress: false/);
  assert.doesNotMatch(ci + workflow, /^\s+queue:/m);
});
