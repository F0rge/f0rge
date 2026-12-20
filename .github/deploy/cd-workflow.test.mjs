import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const workflow = readFileSync(new URL('../workflows/cd.yml', import.meta.url), 'utf8');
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
  const ci = readFileSync(new URL('../workflows/ci.yml', import.meta.url), 'utf8');
  assert.match(ci, /name: firstout-images-\$\{\{ github.run_attempt \}\}/);
  assert.match(workflow, /name: firstout-images-\$\{\{ github.run_attempt \}\}/);
  assert.doesNotMatch(workflow, /run-id:/);
  assert.match(workflow, /cat release-images\/firstout-backend/);
  assert.match(workflow, /cat release-images\/firstout-frontend/);
});
