import assert from 'node:assert/strict';
import test from 'node:test';
import { cacheFlags, words } from './image.mjs';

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
