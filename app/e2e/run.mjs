// e2e: runs the test files (see lib/app.mjs). `npm test` runs two groups at the same time, each
// as its own Aux profile on its own hidden desktop: the updater's tests, which mostly wait for
// Aux's background update check (30 s after start), and all the others, one file at a time. The
// updater's output is printed when the other group ends. With file names, runs just those files.
import { spawn } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { APP_DIR, CLIENT_ID } from './lib/app.mjs';
import { startFakeSpotify } from './lib/fake-spotify.mjs';

const HERE = fileURLToPath(new URL('.', import.meta.url));
const NODE_ARGS = ['--test', '--test-concurrency=1', '--test-timeout=240000'];
const PARALLEL = ['update.test.mjs'];

/// Runs `node --test` on `files`; resolves to its exit code and, when `quiet`, its output.
function run(files, { profile, quiet = false }) {
  const child = spawn(process.execPath, [...NODE_ARGS, ...files], {
    cwd: HERE,
    env: { ...process.env, AUX_E2E_PROFILE: profile },
    stdio: quiet ? ['ignore', 'pipe', 'pipe'] : 'inherit',
  });
  let output = '';
  if (quiet) for (const s of [child.stdout, child.stderr]) s.on('data', d => { output += d; });
  return new Promise(r => child.on('close', code => r({ code: code ?? 1, output })));
}

const named = process.argv.slice(2);
if (named.length) {
  process.exitCode = (await run(named, { profile: 'e2e' })).code;
} else {
  // Both groups use the fake's certificate; make it once, before they start.
  await (await startFakeSpotify({ certDir: join(APP_DIR, '..', '.tmp', 'e2e', 'cert'), clientId: CLIENT_ID })).close();
  const all = readdirSync(join(HERE, 'tests')).filter(f => f.endsWith('.test.mjs'));
  const side = run(all.filter(f => PARALLEL.includes(f)).map(f => join('tests', f)), { profile: 'e2eupdate', quiet: true });
  const main = await run(all.filter(f => !PARALLEL.includes(f)).map(f => join('tests', f)), { profile: 'e2e' });
  const other = await side;
  process.stdout.write('\n--- updater tests (run at the same time, as the e2eupdate profile) ---\n' + other.output);
  process.exitCode = main.code || other.code;
}
