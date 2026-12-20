import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const demo = fileURLToPath(new URL('../demo.mjs', import.meta.url));

test('the N01 demo localises only the host boundary, not the result or check identifiers', () => {
  const run = (...args) => JSON.parse(execFileSync(process.execPath, [demo, ...args], { encoding: 'utf8' }));
  const english = run();
  assert.equal(english.result, 'passed');
  assert.equal(english.boundary, 'Synthetic data only. No TLS, sockets, real NAS or native OS integration.');
  assert.deepEqual(run('--locale=nl'), {
    ...english,
    boundary: 'Geen TLS, sockets, echte NAS of native OS-integratie; uitsluitend synthetische data.',
  });
});
