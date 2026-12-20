import assert from 'node:assert/strict';
import test from 'node:test';
import { cacheFlags, pushedDigest, words } from './image.mjs';

test('a command splits into words without a shell', () => {
  assert.deepEqual(words('medusa db:migrate && medusa exec x.js'), ['medusa', 'db:migrate', '&&', 'medusa', 'exec', 'x.js']);
});

test('quotes group a word and are removed', () => {
  assert.deepEqual(words(`/bin/sh -c 'A="$B" uv run alembic upgrade head'`), ['/bin/sh', '-c', 'A="$B" uv run alembic upgrade head']);
});

test('an empty or missing command has no words', () => {
  assert.deepEqual(words(''), []);
  assert.deepEqual(words('  \n'), []);
  assert.deepEqual(words(undefined), []);
});

test('a pull request reads the layer cache and never writes it', () => {
  const { read, write } = cacheFlags('app', { containerd: true, push: false });
  assert.deepEqual(read, ['--cache-from', 'type=registry,ref=ghcr.io/f0rge/app:buildcache']);
  assert.deepEqual(write, []);
});

test('main writes the layer cache, and a failed write does not fail the build', () => {
  const { write } = cacheFlags('app', { containerd: true, push: true });
  assert.equal(write[0], '--cache-to');
  assert.match(write[1], /ref=ghcr\.io\/f0rge\/app:buildcache,mode=max,.*ignore-error=true/);
});

test('an engine that cannot export a cache builds without one', () => {
  assert.deepEqual(cacheFlags('app', { containerd: false, push: true }), { read: [], write: [] });
});

test('image receipt uses the manifest digest of the requested commit push', () => {
  const commit = 'a'.repeat(40);
  const digest = 'sha256:' + 'b'.repeat(64);
  const line = `${commit}: digest: ${digest} size: 2020`;
  assert.equal(pushedDigest(`layer: pushed\n${line}\n`, commit), digest);
  for (const output of ['layer: pushed', line.replace(commit, 'c'.repeat(40)), line + '\n' + line])
    assert.throws(() => pushedDigest(output, commit), /no unique manifest digest/);
});
