// Starts the real Aux (the debug build, through its normal entry point) as a separate user
// profile beside any installed copy, drives it through driver.ps1, and cleans up what the test
// profile wrote. Spotify is the fake from fake-spotify.mjs, reached through Chromium's host rules.
// Test copies run on the driver's own desktop, never shown: they can't take the user's focus.

import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline';
import { join, resolve } from 'node:path';
import { chromiumRules } from './fake-spotify.mjs';

const HERE = fileURLToPath(new URL('.', import.meta.url));
export const APP_DIR = resolve(HERE, '..', '..');
/// The debug build, or another one named by AUX_E2E_EXE (to try the tests on an older version, say).
export const EXE = process.env.AUX_E2E_EXE || join(APP_DIR, 'target', 'debug', 'auxplayer.exe');
/// The Aux profile the test copies use: their own settings, sign-in, Startup entry and
/// single-copy lock. run.mjs gives each group of tests it runs at the same time its own.
export const PROFILE = process.env.AUX_E2E_PROFILE || 'e2e';
if (!/^[A-Za-z0-9]+$/.test(PROFILE)) throw new Error(`AUX_E2E_PROFILE must be letters and digits, not "${PROFILE}"`);
export const REG_KEY = `HKCU\\Software\\Aux-${PROFILE}`;
export const CREDENTIAL = `Aux/SpotifyRefreshToken-${PROFILE}`;
/// The songs that couldn't play, in the profile's data folder.
export const PLAYBACK_LOG = join(process.env.LOCALAPPDATA, `AuxPlayer-${PROFILE}`, 'playback.log');
export const RUN_KEY = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run';
export const RUN_NAME = `Aux-${PROFILE}`;
export const CLIENT_ID = '0123456789abcdef0123456789abcdef';

/// The flyout's fixed control ids (panel.rs, Act::child_id), for controls that share a name:
/// the player's Play and a playlist's Play, the volume button and its slider.
export const ID = { toggle: 4, prev: 5, next: 6, shuffle: 7, repeat: 8, seek: 9, volume: 10, mute: 11, volumeMenu: 12,
  back: 13, playAll: 14, shuffleAll: 15, settings: 16, coverColour: 25, glass: 26, bandText: 17, startup: 18, mediaKeys: 19, signOut: 20,
  checkUpdates: 21, addSong: 23, search: 27, searchBox: 28, clearSearch: 29, allOwn: 30, shortcuts: 31 };

// MSAA roles and states the tests read.
export const ROLE = { button: 43, check: 44, radio: 45, slider: 51, text: 42 };
export const STATE_CHECKED = 0x10;
export const STATE_FOCUSED = 0x4;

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

/// The Win32 and accessibility driver, one per test file, with the desktop its test copies run on.
export class Driver {
  static async start() {
    const d = new Driver();
    d.proc = spawn('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(HERE, 'driver.ps1')], { stdio: ['pipe', 'pipe', 'inherit'] });
    d.waiting = [];
    d.procs = new Map();
    d.early = new Map(); // what a copy said before its launch was answered
    createInterface({ input: d.proc.stdout }).on('line', l => d.receive(l));
    // A driver that ends (it didn't compile, say) answers whatever is still being asked.
    d.proc.on('exit', code => { for (const r of d.waiting.splice(0)) r(JSON.stringify({ error: `the driver ended (${code})` })); });
    const first = await new Promise(r => d.waiting.push(r));
    if (!JSON.parse(first).ready) throw new Error('driver did not start: ' + first);
    return d;
  }
  receive(line) {
    let msg = null;
    try { msg = JSON.parse(line); } catch { /* an answer that isn't JSON fails in cmd() */ }
    const pid = msg?.log ?? msg?.exit;
    if (pid !== undefined) {
      const p = this.procs.get(pid);
      if (p) p.receive(msg); else this.early.set(pid, [...(this.early.get(pid) || []), msg]);
      return;
    }
    this.waiting.shift()?.(line);
  }
  async cmd(line) {
    const answer = new Promise(r => this.waiting.push(r));
    this.proc.stdin.write(line + '\n');
    const out = JSON.parse(await answer);
    if (out.error) throw new Error(`driver "${line.split('\t')[0]}": ${out.error}`);
    return out;
  }
  /// Starts `exe` on the test desktop with `env` added to this environment (less any AUX_ variable).
  async run(exe, env = {}) {
    if (Object.entries(env).some(([k, v]) => /[\t\n]/.test(k + v))) throw new Error('environment values may not hold tabs or line breaks');
    const { pid } = await this.cmd(['launch', exe, '', ...Object.entries(env).map(([k, v]) => `${k}=${v}`)].join('\t'));
    const p = new TestProcess(this, pid);
    this.procs.set(pid, p);
    for (const msg of this.early.get(pid) || []) p.receive(msg);
    this.early.delete(pid);
    return p;
  }
  stop() { this.proc.stdin.end(); }
}

/// A program the driver started: its stderr lines, and its exit code once it has ended.
class TestProcess {
  constructor(driver, pid) {
    this.driver = driver;
    this.pid = pid;
    this.exitCode = null;
    this.lines = [];
    this.exited = new Promise(r => { this.onExit = r; });
  }
  receive(msg) {
    if ('line' in msg) {
      this.lines.push(msg.line);
      if (process.env.AUX_E2E_VERBOSE) console.error('  ' + msg.line);
    } else {
      this.exitCode = msg.code;
      this.onExit(msg.code);
    }
  }
  kill() { return this.driver.cmd('kill ' + this.pid); }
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
  const proc = await driver.run(exe, { ...extra, AUX_PROFILE: PROFILE, AUX_NO_BROWSER: '1', AUX_ARGS: args });
  const app = new App(proc, driver);
  await until(async () => proc.exitCode === null && (await driver.cmd('attach ' + proc.pid)).panel, 'Aux to open its windows (is another e2e copy running?)');
  return app;
}

export class App {
  constructor(proc, driver) { this.proc = proc; this.driver = driver; }
  get pid() { return this.proc.pid; }
  get log() { return this.proc.lines; }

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
  /// The app's side of a media key (VK.playPause, say): what the keyboard hook posts to it.
  mediaKey(vk) { return this.driver.cmd('mediakey ' + vk); }
  /// Presses a key in the flyout with MOD's modifiers held; `how` is 'sys' (the message Alt and F10
  /// make), 'repeat' (still held down) or 'hold' (not let go after).
  combo(mods, vk, how = '') { return this.driver.cmd(`combo ${mods} ${vk} ${how}`); }
  /// Types `text` as the keyboard would, one UTF-16 unit at a time. (CTRL has what Ctrl with a key types.)
  type(text) { return this.driver.cmd('type ' + Array.from({ length: text.length }, (_, i) => text.charCodeAt(i).toString(16)).join(' ')); }
  /// Presses the mouse on the flyout at the first point, moves it over the others and lets go ([x, y] in layout units).
  mouse(...points) { return this.driver.cmd('mouse ' + points.map(p => p.join(',')).join(' ')); }
  focus(id) { return this.driver.cmd('focus ' + id); }
  wheel(notches) { return this.driver.cmd('wheel ' + notches); }
  hide() { return this.driver.cmd('hide'); }
  showAgain() { return this.driver.cmd('show again'); }
  /// The glass flyout's shadow (see driver.ps1).
  shadow() { return this.driver.cmd('shadow'); }
  /// The flyout's colours at these points ([x, y] in layout units), each as [r, g, b].
  async pixels(...points) { return (await this.driver.cmd('pixels ' + points.map(p => p.join(',')).join(' '))).pixels; }

  /// Quits the way the Quit button does and waits for the process; kills it (this test's own
  /// process, by PID) only if it does not exit.
  async stop() {
    if (this.proc.exitCode !== null) return;
    await this.driver.cmd('attach ' + this.proc.pid).catch(() => {});
    await this.driver.cmd('quit').catch(() => {});
    // A timer that stays set would keep the test file's process alive until it ran out.
    let timer;
    const quit = await Promise.race([this.proc.exited.then(() => true), new Promise(r => { timer = setTimeout(r, 10_000, false); })]);
    clearTimeout(timer);
    if (!quit) { await this.proc.kill(); await this.proc.exited; throw new Error('Aux did not quit within 10 s'); }
  }

  // ---- The taskbar widget (in the driver's stand-in taskbar) ---------------------------------

  /// Where the widget is: { found, inTaskbar, visible, left, right, top, hits } (see driver.ps1).
  band() { return this.driver.cmd('band ' + this.pid); }
  /// Its controls as a screen reader finds them (as in tree()), and pressing one by name.
  async bandControls() { return (await this.driver.cmd('bandtree ' + this.pid)).controls; }
  async bandPress(name) {
    const c = await until(async () => (await this.bandControls()).find(c => c.name === name), `the widget's ${name}`);
    await this.driver.cmd(`bandpress ${this.pid} ${c.id}`);
  }
  /// Waits until the widget is shown in the taskbar, and returns where.
  placed(opts) { return until(async () => { const b = await this.band(); return b.inTaskbar && b.visible && b; }, 'the widget to show in the taskbar', opts); }
  drag(dx) { return this.driver.cmd(`drag ${this.pid} ${dx}`); }
  /// Drags it through these offsets in pixels. `extra`: 'lost' (the last move comes with the button
  /// already up, and no release) or 'rclick' (a right-click halfway).
  dragPath(offsets, extra = '') { return this.driver.cmd(`dragpath ${this.pid} ${offsets.join(',')} ${extra}`); }
  /// Drags it to each of these points on the screen in turn: [x, y, x, y, ...] (see DragTo in driver.ps1).
  dragTo(...points) { return this.driver.cmd(`dragto ${this.pid} ${points.map(Math.round).join(',')}`); }
  /// Drags it by `dx` pixels at once and watches it glide into place (see Glide in driver.ps1).
  glide(dx, extra = '') { return this.driver.cmd(`glide ${this.pid} ${dx} ${extra}`); }
  /// Clicks the widget `at` layout units from its left edge, or from its right edge when negative.
  clickBand(at) { return this.driver.cmd(`click ${this.pid} ${at}`); }
}

export const MOD = { alt: 1, ctrl: 2, shift: 4, win: 8 };
export const CTRL = { a: '\x01', backspace: '\x7f' };
export const VK = { tab: 9, enter: 13, escape: 27, end: 35, home: 36, left: 37, up: 38, right: 39, down: 40, space: 32, delete: 46, next: 0xB0, playPause: 0xB3 };
