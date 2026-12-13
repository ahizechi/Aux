// Starts the real Aux (the debug build, through its normal entry point) as a separate user
// profile beside any installed copy, drives it through driver.ps1, and cleans up what the test
// profile wrote. Spotify is the fake from fake-spotify.mjs, reached through Chromium's host rules.

import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline';
import { join, resolve } from 'node:path';
import { chromiumRules } from './fake-spotify.mjs';

const HERE = fileURLToPath(new URL('.', import.meta.url));
export const APP_DIR = resolve(HERE, '..', '..');
export const EXE = join(APP_DIR, 'target', 'debug', 'auxplayer.exe');
export const PROFILE = 'e2e';
export const REG_KEY = `HKCU\\Software\\Aux-${PROFILE}`;
export const CREDENTIAL = `Aux/SpotifyRefreshToken-${PROFILE}`;
export const RUN_KEY = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run';
export const RUN_NAME = `Aux-${PROFILE}`;
export const CLIENT_ID = '0123456789abcdef0123456789abcdef';

/// The flyout's fixed control ids (panel.rs, Act::child_id), for controls that share a name:
/// the player's Play and a playlist's Play, the volume button and its slider.
export const ID = { toggle: 4, prev: 5, next: 6, shuffle: 7, repeat: 8, seek: 9, volume: 10, mute: 11, volumeMenu: 12,
  back: 13, playAll: 14, shuffleAll: 15, settings: 16, bandText: 17, startup: 18, mediaKeys: 19, signOut: 20 };

// MSAA roles and states the tests read.
export const ROLE = { button: 43, check: 44, radio: 45, slider: 51 };
export const STATE_CHECKED = 0x10;

const sleep = ms => new Promise(r => setTimeout(r, ms));

/// Polls `probe` until it returns something truthy; the error says what was awaited and the
/// last value seen.
export async function until(probe, what, { timeout = 15_000, every = 100 } = {}) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try { last = await probe(); if (last) return last; } catch (e) { last = e; }
    await sleep(every);
  }
  const seen = last instanceof Error ? last.message : JSON.stringify(last, null, 1);
  throw new Error(`Timed out after ${timeout} ms waiting for ${what}. Last seen: ${seen?.slice(0, 2000)}`);
}

/// The Win32 and accessibility driver, one per test file.
export class Driver {
  static async start() {
    const d = new Driver();
    d.proc = spawn('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(HERE, 'driver.ps1')], { stdio: ['pipe', 'pipe', 'inherit'] });
    d.lines = createInterface({ input: d.proc.stdout });
    d.waiting = [];
    d.lines.on('line', l => d.waiting.shift()?.(l));
    const first = await new Promise(r => d.waiting.push(r));
    if (!JSON.parse(first).ready) throw new Error('driver did not start: ' + first);
    return d;
  }
  async cmd(line) {
    const answer = new Promise(r => this.waiting.push(r));
    this.proc.stdin.write(line + '\n');
    const out = JSON.parse(await answer);
    if (out.error) throw new Error(`driver "${line}": ${out.error}`);
    return out;
  }
  stop() { this.proc.stdin.end(); }
}

function reg(args) {
  try { return execFileSync('reg.exe', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }); } catch { return null; }
}

/// A value under the test profile's key (or `key`), as a number or string; null when missing.
export function regValue(name, key = REG_KEY) {
  const out = reg(['query', key, '/v', name]);
  const m = out && new RegExp(`^\\s+${name}\\s+(REG_\\w+)\\s+(.*)$`, 'm').exec(out);
  if (!m) return null;
  return m[1] === 'REG_DWORD' ? Number(m[2]) : m[2].trim();
}

export function setRegValue(name, value) {
  const dword = typeof value === 'number';
  reg(['add', REG_KEY, '/v', name, '/t', dword ? 'REG_DWORD' : 'REG_SZ', '/d', String(value), '/f']);
}

/// Forgets everything the test profile stored: its settings key, its Startup entry and its
/// sign-in. (Its web view folder, %LOCALAPPDATA%\AuxPlayer-e2e, is a cache and is kept.)
export async function resetProfile(driver) {
  reg(['delete', REG_KEY, '/f']);
  reg(['delete', RUN_KEY, '/v', RUN_NAME, '/f']);
  await driver.cmd('creddelete ' + CREDENTIAL);
}

/// One run of the app. `signedIn` stores a refresh token from the fake first, as if the user
/// had signed in before. `exe` runs a copy of the build from elsewhere, and `env` adds AUX_
/// variables (an install folder, say).
export async function launch({ driver, fake, signedIn = false, settings = {}, exe = EXE, env: extra = {} }) {
  if (!existsSync(EXE)) throw new Error(`${EXE} is missing: run "cargo build" in app/ first.`);
  // Media keys stay with any installed copy unless a test turns them on.
  if (regValue('MediaKeys') === null) setRegValue('MediaKeys', 0);
  for (const [k, v] of Object.entries(settings)) setRegValue(k, v);
  if (signedIn) {
    setRegValue('ClientId', fake.state.clientId);
    await driver.cmd(`credwrite ${CREDENTIAL} ${fake.issueRefresh()}`);
  }
  const args = `--host-resolver-rules="${chromiumRules(fake.port)}" --ignore-certificate-errors-spki-list=${fake.spkiHash}`;
  // Any AUX_ variable present counts as set (AUX_AUTOPLAY="" still autoplays), so none is inherited.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^AUX_/i.test(k)));
  const proc = spawn(exe, [], {
    env: { ...env, ...extra, AUX_PROFILE: PROFILE, AUX_NO_BROWSER: '1', AUX_ARGS: args },
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  const app = new App(proc, driver);
  createInterface({ input: proc.stderr }).on('line', l => { app.log.push(l); if (process.env.AUX_E2E_VERBOSE) console.error('  ' + l); });
  await until(async () => proc.exitCode === null && (await driver.cmd('attach ' + proc.pid)).panel, 'Aux to open its windows (is another e2e copy running?)');
  return app;
}

export class App {
  constructor(proc, driver) { this.proc = proc; this.driver = driver; this.log = []; }
  get pid() { return this.proc.pid; }

  /// Shows the flyout and returns what a screen reader sees: { name, status, controls }.
  async tree() {
    let t = await this.driver.cmd('tree');
    if (!t.visible) { await this.driver.cmd('show'); t = await this.driver.cmd('tree'); }
    if (!t.visible) throw new Error('the flyout would not show');
    return t;
  }
  async control(match) {
    const t = await this.tree();
    const hit = typeof match === 'number' ? c => c.id === match : typeof match === 'string' ? c => c.name === match : c => match.test(c.name || '');
    return t.controls.find(hit) || null;
  }
  /// Waits for a control, by exact name or pattern.
  waitFor(match, opts) { return until(() => this.control(match), `a control named ${match}`, opts); }
  async press(match, opts) {
    const c = await this.waitFor(match, opts);
    await this.driver.cmd('press ' + c.id);
    return c;
  }
  /// Waits for control `id` to be named `name` (the player's Play/Pause button, say).
  waitName(id, name, opts) { return until(async () => (await this.control(id))?.name === name, `control ${id} to be named ${name}`, opts); }
  async names() { return (await this.tree()).controls.map(c => c.name); }
  /// Waits for the flyout's status (what is wrong or happening); null when ready.
  waitStatus(want, opts) {
    return until(async () => { const s = (await this.tree()).status; return (want instanceof RegExp ? want.test(s || '') : s === want) && { status: s }; }, `status ${want}`, opts);
  }
  waitLog(re, opts) { return until(() => this.log.find(l => re.test(l)), `log line ${re}`, opts); }
  key(vk) { return this.driver.cmd('key ' + vk); }
  focus(id) { return this.driver.cmd('focus ' + id); }
  wheel(notches) { return this.driver.cmd('wheel ' + notches); }
  hide() { return this.driver.cmd('hide'); }

  /// Quits the way the Quit button does and waits for the process; kills it (this test's own
  /// process, by PID) only if it does not exit.
  async stop() {
    if (this.proc.exitCode !== null) return;
    const exited = new Promise(r => this.proc.once('exit', r));
    await this.driver.cmd('attach ' + this.proc.pid).catch(() => {});
    await this.driver.cmd('quit').catch(() => {});
    const quit = await Promise.race([exited.then(() => true), sleep(10_000).then(() => false)]);
    if (!quit) { this.proc.kill(); await exited; throw new Error('Aux did not quit within 10 s'); }
  }
}

export const VK = { tab: 9, enter: 13, escape: 27, end: 35, home: 36, left: 37, up: 38, right: 39, down: 40 };
