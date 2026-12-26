// e2e: the real Aux debug build run as an installed copy (AUX_INSTALL_DIR in a temp folder),
// updating itself from a local folder that stands in for GitHub's releases (AUX_UPDATE_FEED),
// with a release signed by a key made for the test and trusted through AUX_UPDATE_KEY. The
// release is a copy of this build with a newer version number written into its version resource.
// What is checked is what users get: the file that is installed, and the copy that runs after.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { EXE, ID, until } from '../lib/app.mjs';
import { suite } from '../lib/suite.mjs';

const t = suite();
const NEW = '9.9.0';
/// The list's second line, as release.ps1 writes it for copies up to 0.3.3.
const FOR_OLDER = `${'0'.repeat(64)} *minimum-version ${NEW}\n`;

/// A signing key: the private half, and the public half as Aux reads it (base64 of a
/// BCRYPT_ECCKEY_BLOB: "ECS1", key length 32, then X and Y).
function makeKey() {
  const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
  const { x, y } = publicKey.export({ format: 'jwk' });
  const blob = Buffer.concat([Buffer.from([0x45, 0x43, 0x53, 0x31, 32, 0, 0, 0]), Buffer.from(x, 'base64url'), Buffer.from(y, 'base64url')]);
  return { privateKey, public: blob.toString('base64') };
}

/// This build with its file version set to `version` (the VS_FIXEDFILEINFO after the 0xFEEF04BD signature).
function withVersion(version) {
  const bytes = readFileSync(EXE);
  const sig = Buffer.from([0xbd, 0x04, 0xef, 0xfe]);
  const at = bytes.indexOf(sig);
  assert.ok(at > 0 && bytes.indexOf(sig, at + 1) === -1, 'the build has one version resource');
  const [a, b, c] = version.split('.').map(Number);
  for (const off of [8, 16]) { // file version, then product version
    bytes.writeUInt32LE(((a << 16) | b) >>> 0, at + off);
    bytes.writeUInt32LE((c << 16) >>> 0, at + off + 4);
  }
  return bytes;
}

/// An installed copy in a temp folder and a feed offering release NEW, its list signed by `signer`.
/// `forOlder`: whether the list has the line that copies up to 0.3.3 need to update by themselves.
function setUp({ signer, forOlder = true }) {
  const dir = mkdtempSync(join(tmpdir(), 'aux-update-'));
  const install = join(dir, 'install'), feed = join(dir, 'feed');
  mkdirSync(install);
  mkdirSync(feed);
  const exe = join(install, 'auxplayer.exe');
  copyFileSync(EXE, exe);
  const name = `AuxPlayer-${NEW}.exe`;
  const release = withVersion(NEW);
  writeFileSync(join(feed, name), release);
  writeFileSync(join(feed, 'latest.json'), JSON.stringify({ tag_name: 'v' + NEW }));
  const sums = Buffer.from(`${createHash('sha256').update(release).digest('hex')} *${name}\n` + (forOlder ? FOR_OLDER : ''));
  writeFileSync(join(feed, 'SHA256SUMS.txt'), sums);
  writeFileSync(join(feed, 'SHA256SUMS.txt.sig'), sign('sha256', sums, { key: signer.privateKey, dsaEncoding: 'ieee-p1363' }).toString('base64') + '\n');
  const env = { AUX_INSTALL_DIR: install, AUX_START_MENU: join(dir, 'Start Menu'), AUX_UPDATE_FEED: feed };
  return { dir, exe, env };
}

const version = async file => (await t.driver.cmd('fileversion ' + file)).version;
const hash = file => createHash('sha256').update(readFileSync(file)).digest('hex');

/// Waits for the copy that started to hand over to the updated one, and returns the new one's id.
async function handedOver(app) {
  await until(() => app.proc.exitCode !== null, 'the old copy to quit for the update', { timeout: 30_000 });
  const { pids } = await until(async () => { const m = await t.driver.cmd('mains'); return m.pids.length > 0 && m; }, 'the updated copy to start');
  assert.ok(!pids.includes(app.pid));
  return pids;
}

/// Quits every copy on the test desktop (the test's own, and any the update started), then
/// removes the test's folder.
async function cleanUp(dir) {
  try {
    await t.app?.stop();
    t.app = null;
    for (const pid of (await t.driver.cmd('mains')).pids) {
      await t.driver.cmd('attach ' + pid);
      await t.driver.cmd('quit');
    }
    await until(async () => (await t.driver.cmd('mains')).pids.length === 0, 'every copy to quit');
  } finally {
    rmSync(dir, { recursive: true, force: true, maxRetries: 10 });
  }
}

test('clicking the version in Settings installs a newer signed release and restarts into it', async () => {
  const key = makeKey();
  const { dir, exe, env } = setUp({ signer: key });
  try {
    const app = await t.start({ exe, env: { ...env, AUX_UPDATE_KEY: key.public } });
    await app.press(ID.settings);
    await app.press(ID.checkUpdates);
    await until(async () => (await version(exe)) === NEW, `the installed copy to become ${NEW}`, { timeout: 30_000 });
    await handedOver(app);
    // The copy that was replaced is removed once the updated one runs.
    await until(() => !existsSync(exe + '.old') && !existsSync(exe + '.new'), 'the old copy’s file to be cleaned up');
  } finally {
    await cleanUp(dir);
  }
});

test('a release signed with a key Aux doesn’t trust is refused, and the installed copy is kept', async () => {
  const trusted = makeKey(), other = makeKey();
  const { dir, exe, env } = setUp({ signer: other });
  try {
    const before = hash(exe);
    const app = await t.start({ exe, env: { ...env, AUX_UPDATE_KEY: trusted.public } });
    await app.press(ID.settings);
    await app.press(ID.checkUpdates);
    await app.waitStatus(/^The update couldn.t be verified, so it wasn.t installed\.$/, { timeout: 30_000 });
    assert.equal(hash(exe), before, 'the installed file must be unchanged');
    assert.ok(!existsSync(exe + '.new'), 'nothing is left beside it');
    assert.equal(app.proc.exitCode, null, 'Aux keeps running');
    assert.deepEqual((await t.driver.cmd('mains')).pids, [app.pid], 'no other copy was started');
  } finally {
    await cleanUp(dir);
  }
});

test('any newer release installs itself in the background, with no click', async () => {
  const key = makeKey();
  const { dir, exe, env } = setUp({ signer: key, forOlder: false });
  try {
    const app = await t.start({ exe, env: { ...env, AUX_UPDATE_KEY: key.public } });
    // The first background check is 30 s after start.
    await until(async () => (await version(exe)) === NEW, `the installed copy to become ${NEW}`, { timeout: 90_000, every: 1000 });
    await handedOver(app);
  } finally {
    await cleanUp(dir);
  }
});
