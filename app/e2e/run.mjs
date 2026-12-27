// e2e: runs the test files (see lib/app.mjs). `npm test` runs five groups at the same time, each
// as its own Aux profile on its own hidden desktop: the updater's tests, which mostly wait for
// Aux's background update check (30 s after start); those that sign in through the browser, which
// share port 8989 and so stay together; the search's, which mostly wait for the typing to pause;
// the keyboard shortcuts'; and all the others. In a group the files run one at a time. The first
// four groups' output is printed at the end. With file names, runs just those files.
import { spawn } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { APP_DIR, CLIENT_ID } from './lib/app.mjs';
import { startFakeSpotify } from './lib/fake-spotify.mjs';

const HERE = fileURLToPath(new URL('.', import.meta.url));
const NODE_ARGS = ['--test', '--test-concurrency=1', '--test-timeout=240000'];
const GROUPS = [
  { name: 'updater', profile: 'e2eupdate', files: ['update.test.mjs'] },
  { name: 'browser sign-in', profile: 'e2ebrowser', files: ['add-song.test.mjs', 'liked-songs.test.mjs', 'sign-in.test.mjs'] },
  { name: 'search', profile: 'e2esearch', files: ['search.test.mjs'] },
  { name: 'keyboard shortcuts', profile: 'e2ekeys', files: ['shortcuts.test.mjs'] },
];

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
  // All groups use the fake's certificate; make it once, before they start.
  await (await startFakeSpotify({ certDir: join(APP_DIR, '..', '.tmp', 'e2e', 'cert'), clientId: CLIENT_ID })).close();
  const all = readdirSync(join(HERE, 'tests')).filter(f => f.endsWith('.test.mjs'));
  const paths = files => files.map(f => join('tests', f));
  const side = GROUPS.map(g => run(paths(g.files), { profile: g.profile, quiet: true }));
  const main = await run(paths(all.filter(f => !GROUPS.some(g => g.files.includes(f)))), { profile: 'e2e' });
  process.exitCode = main.code;
  for (const [i, other] of (await Promise.all(side)).entries()) {
    process.stdout.write(`\n--- ${GROUPS[i].name} tests (run at the same time, as the ${GROUPS[i].profile} profile) ---\n` + other.output);
    process.exitCode ||= other.code;
  }
}
