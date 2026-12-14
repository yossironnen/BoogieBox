#!/usr/bin/env node
/**
 * Publishes an already-built BoogieBox release to GitHub (Microsoft Store plan §4.2).
 * Run by the user only: `publish-release.bat <version> [options]` or `node scripts/publish-release.mjs ...`.
 *
 * Steps (each stops on error):
 *   1. Every version file says <version>; wip/WHATS-NEW-<version>.md exists.
 *   2. The working tree is clean and HEAD is pushed (the tag is created on HEAD); the release doesn't exist yet.
 *   3. The installers are in Releases\ (build them first; this script never builds).
 *   4. Signatures (signtool verify /pa): warned about while code signing is paused, fatal with --require-signed.
 *   5. Releases\v<version>\SHA256SUMS.txt for every asset.
 *   6. Asks, then creates a draft pre-release with the assets and publishes it once every upload succeeded
 *      (drafts are invisible to the update check, so nobody sees a half-uploaded release).
 *   7. Downloads the first byte of every asset URL.
 *   8. Prints the two versioned installer URLs for Partner Center (Store API automation is phase 5).
 */

import { createHash } from 'node:crypto';
import { createReadStream, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { createInterface } from 'node:readline/promises';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const USAGE = `Usage: publish-release.bat <version> [options]

  --dry-run         Run every check and write SHA256SUMS.txt; publish nothing.
  --yes             Don't ask before publishing.
  --no-linux        Leave out the Linux tar.gz (it is built on Linux).
  --require-signed  Stop if an installer isn't signed (default: warn while signing is paused).
  --allow-dirty     Allow uncommitted changes (the tag still goes on the pushed HEAD).
  --no-store        Don't print the Partner Center URLs.`;

const FLAGS = new Set(['--dry-run', '--yes', '--no-linux', '--require-signed', '--allow-dirty', '--no-store']);

/** `['0.9.131', '--dry-run']` → `{ version, dryRun, ... }`; throws with a message on bad input. */
export function parseArgs(argv) {
  const opts = { version: null, dryRun: false, yes: false, noLinux: false, requireSigned: false, allowDirty: false, noStore: false };
  for (const arg of argv) {
    if (arg === '-h' || arg === '--help') throw new Error(USAGE);
    if (arg.startsWith('--')) {
      if (!FLAGS.has(arg)) throw new Error(`Unknown option ${arg}\n\n${USAGE}`);
      const key = arg.slice(2).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
      opts[key] = true;
    } else if (opts.version) {
      throw new Error(`Only one version, got ${opts.version} and ${arg}`);
    } else {
      opts.version = arg.replace(/^v/i, '');
    }
  }
  if (!opts.version) throw new Error(USAGE);
  if (!/^\d+\.\d+\.\d+$/.test(opts.version)) throw new Error(`Version must look like 0.9.131, got "${opts.version}"`);
  return opts;
}

/** Where each copy of the version number lives, and how to read it. */
const VERSION_FILES = [
  ['VERSION', (text) => text.trim()],
  ['client/src/version.ts', (text) => /APP_VERSION\s*=\s*'([^']+)'/.exec(text)?.[1]],
  ['desktop/package.json', (text) => JSON.parse(text).version],
  ['desktop/src-tauri/tauri.conf.json', (text) => JSON.parse(text).version],
  ['desktop/src-tauri/Cargo.toml', (text) => /^version\s*=\s*"([^"]+)"/m.exec(text)?.[1]],
  ['server-rs/Cargo.toml', (text) => /^version\s*=\s*"([^"]+)"/m.exec(text)?.[1]],
];

/** Problems with the version files and the release notes; empty when ready. */
export function checkVersionFiles(root, version) {
  const problems = [];
  for (const [rel, read] of VERSION_FILES) {
    const path = join(root, rel);
    if (!existsSync(path)) {
      problems.push(`${rel} is missing`);
      continue;
    }
    let found;
    try {
      found = read(readFileSync(path, 'utf8'));
    } catch {
      found = undefined;
    }
    if (found !== version) problems.push(`${rel} says ${found ?? '(no version)'}, expected ${version}`);
  }
  const notes = notesPath(root, version);
  if (!existsSync(notes) || !readFileSync(notes, 'utf8').trim()) {
    problems.push(`Release notes missing or empty: wip/WHATS-NEW-${version}.md`);
  }
  return problems;
}

export function notesPath(root, version) {
  return join(root, 'wip', `WHATS-NEW-${version}.md`);
}

/** The files a release carries, as `{ role, path }` (paths relative to the repo root). */
export function expectedAssets(version, { noLinux = false } = {}) {
  const assets = [
    { role: 'server', path: `Releases/boogiebox-${version}-win-setup.exe` },
    { role: 'desktop', path: `Releases/desktop/boogiebox-desktop-${version}-win-setup.exe` },
  ];
  if (!noLinux) assets.push({ role: 'linux', path: `Releases/boogiebox-${version}-linux-rs.tar.gz` });
  return assets;
}

/** `sha256sum`-compatible lines: `<hex>  <file name>`. */
export function sha256SumsText(entries) {
  return entries.map(({ name, sha256 }) => `${sha256}  ${name}`).join('\n') + '\n';
}

export function assetUrl(repo, version, name) {
  return `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(name)}`;
}

/** `gh release create` arguments for a draft pre-release on `sha`. */
export function releaseCreateArgs({ version, sha, notesFile, files }) {
  return [
    'release', 'create', `v${version}`,
    '--draft', '--prerelease',
    '--title', `v${version}`,
    '--notes-file', notesFile,
    '--target', sha,
    ...files,
  ];
}

// ── Side effects ─────────────────────────────────────────────────────────────

function run(cmd, args, { allowFail = false, inherit = false } = {}) {
  const result = spawnSync(cmd, args, { encoding: 'utf8', stdio: inherit ? 'inherit' : 'pipe', windowsHide: true });
  if (result.error) {
    if (allowFail) return { ok: false, out: '', err: String(result.error.message) };
    throw new Error(`Couldn't run ${cmd}: ${result.error.message}`);
  }
  const ok = result.status === 0;
  if (!ok && !allowFail) {
    throw new Error(`${cmd} ${args.join(' ')} failed (exit ${result.status})${result.stderr ? `:\n${result.stderr.trim()}` : ''}`);
  }
  return { ok, out: (result.stdout ?? '').trim(), err: (result.stderr ?? '').trim() };
}

function sha256File(path) {
  return new Promise((resolvePromise, reject) => {
    const hash = createHash('sha256');
    createReadStream(path)
      .on('data', (chunk) => hash.update(chunk))
      .on('error', reject)
      .on('end', () => resolvePromise(hash.digest('hex')));
  });
}

/** signtool.exe on PATH, else the newest x64 one in the Windows 10/11 SDK; null when absent. */
function findSigntool() {
  if (process.platform !== 'win32') return null;
  const onPath = run('where', ['signtool'], { allowFail: true });
  if (onPath.ok && onPath.out) return onPath.out.split(/\r?\n/)[0];
  const kits = join(process.env['ProgramFiles(x86)'] ?? 'C:\\Program Files (x86)', 'Windows Kits', '10', 'bin');
  if (!existsSync(kits)) return null;
  const versions = readdirSync(kits)
    .filter((name) => /^\d+\.\d+\.\d+\.\d+$/.test(name))
    .sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
  for (const v of versions) {
    const candidate = join(kits, v, 'x64', 'signtool.exe');
    if (existsSync(candidate)) return candidate;
  }
  return null;
}

async function firstByteOk(url) {
  for (let attempt = 1; attempt <= 5; attempt += 1) {
    try {
      const res = await fetch(url, { headers: { Range: 'bytes=0-0', 'User-Agent': 'BoogieBox-release' }, redirect: 'follow' });
      await res.body?.cancel();
      if (res.status === 200 || res.status === 206) return true;
    } catch {
      // retried below
    }
    await new Promise((r) => setTimeout(r, attempt * 2000));
  }
  return false;
}

const step = (n, text) => console.log(`\n[${n}] ${text}`);
const ok = (text) => console.log(`    OK    ${text}`);
const warn = (text) => console.log(`    WARN  ${text}`);

async function main() {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
  const opts = parseArgs(process.argv.slice(2));
  const { version } = opts;
  const tag = `v${version}`;
  console.log(`BoogieBox release ${tag}${opts.dryRun ? ' (dry run: nothing is published)' : ''}`);

  step(1, 'Version files and release notes');
  const versionProblems = checkVersionFiles(root, version);
  if (versionProblems.length) throw new Error(versionProblems.join('\n'));
  ok(`all say ${version}; notes wip/WHATS-NEW-${version}.md`);

  step(2, 'Git and GitHub');
  run('gh', ['auth', 'status']);
  const repo = run('gh', ['repo', 'view', '--json', 'nameWithOwner', '--jq', '.nameWithOwner']).out;
  const dirty = run('git', ['-C', root, 'status', '--porcelain']).out;
  if (dirty && !opts.allowDirty) throw new Error('Uncommitted changes. Commit and push first (or --allow-dirty).');
  if (dirty) warn('uncommitted changes (--allow-dirty)');
  run('git', ['-C', root, 'fetch', '--quiet']);
  const sha = run('git', ['-C', root, 'rev-parse', 'HEAD']).out;
  const upstream = run('git', ['-C', root, 'rev-parse', '@{u}'], { allowFail: true });
  if (!upstream.ok) throw new Error('This branch has no upstream. Push it first.');
  if (upstream.out !== sha) throw new Error('HEAD is not the pushed commit. Push (or pull) first; the tag goes on HEAD.');
  if (run('gh', ['release', 'view', tag, '--repo', repo], { allowFail: true }).ok) {
    throw new Error(`${tag} already exists on GitHub (possibly as a draft). Delete it first if it is a failed attempt.`);
  }
  ok(`${repo} @ ${sha.slice(0, 10)}; ${tag} is new`);

  step(3, 'Installers');
  const assets = expectedAssets(version, opts).map((a) => ({ ...a, abs: join(root, a.path) }));
  const missing = assets.filter((a) => !existsSync(a.abs) || statSync(a.abs).size === 0);
  if (missing.length) {
    throw new Error(
      `Missing:\n${missing.map((a) => `  ${a.path}`).join('\n')}\n` +
        'Build with build-server-rust.bat and build-desktop.bat; copy the Linux tar.gz here from the Linux build (or --no-linux).',
    );
  }
  for (const a of assets) ok(`${a.path} (${(statSync(a.abs).size / 1048576).toFixed(1)} MB)`);

  step(4, 'Signatures');
  const signtool = findSigntool();
  const exes = assets.filter((a) => a.path.endsWith('.exe'));
  if (!signtool) {
    if (opts.requireSigned) throw new Error('signtool.exe not found (Windows SDK) and --require-signed was given.');
    warn('signtool.exe not found; signatures not checked');
  } else {
    const unsigned = exes.filter((a) => !run(signtool, ['verify', '/pa', '/q', a.abs], { allowFail: true }).ok);
    for (const a of exes) (unsigned.includes(a) ? warn : ok)(`${basename(a.abs)} ${unsigned.includes(a) ? 'is NOT signed' : 'signed'}`);
    if (unsigned.length && opts.requireSigned) throw new Error('Unsigned installers and --require-signed was given.');
  }

  step(5, 'SHA256SUMS.txt');
  const sums = [];
  for (const a of assets) sums.push({ name: basename(a.abs), sha256: await sha256File(a.abs) });
  const sumsDir = join(root, 'Releases', tag);
  mkdirSync(sumsDir, { recursive: true });
  const sumsFile = join(sumsDir, 'SHA256SUMS.txt');
  writeFileSync(sumsFile, sha256SumsText(sums), 'utf8');
  ok(`Releases/${tag}/SHA256SUMS.txt`);

  const files = [...assets.map((a) => a.abs), sumsFile];
  const createArgs = releaseCreateArgs({ version, sha, notesFile: notesPath(root, version), files });
  if (opts.dryRun) {
    step(6, 'Would run');
    console.log(`    gh ${createArgs.map((a) => (/\s/.test(a) ? `"${a}"` : a)).join(' ')}`);
    console.log(`    gh release edit ${tag} --draft=false`);
    console.log('\nDry run finished; nothing was published.');
    return;
  }

  step(6, 'Publish');
  if (!opts.yes) {
    const rl = createInterface({ input: process.stdin, output: process.stdout });
    const answer = (await rl.question(`    Publish ${tag} to ${repo} as a public pre-release? [y/N] `)).trim().toLowerCase();
    rl.close();
    if (answer !== 'y' && answer !== 'yes') {
      console.log('Not published.');
      return;
    }
  }
  try {
    run('gh', [...createArgs, '--repo', repo], { inherit: true });
  } catch (err) {
    throw new Error(`${err.message}\nA draft may be left behind: check it with "gh release view ${tag}" and delete it with "gh release delete ${tag}".`);
  }
  ok('draft created with every asset');
  run('gh', ['release', 'edit', tag, '--draft=false', '--repo', repo]);
  ok(`${tag} published`);

  step(7, 'Download links');
  let broken = 0;
  for (const name of files.map((f) => basename(f))) {
    const url = assetUrl(repo, version, name);
    if (await firstByteOk(url)) ok(name);
    else {
      broken += 1;
      warn(`${name} not downloadable yet: ${url}`);
    }
  }
  if (broken) throw new Error(`${broken} asset link(s) failed. Check the release page before updating the Store.`);

  if (!opts.noStore) {
    step(8, 'Microsoft Store (manual until the submission API is set up)');
    console.log('    Paste these into the Partner Center package URLs and submit:');
    console.log(`    BoogieBox Server: ${assetUrl(repo, version, `boogiebox-${version}-win-setup.exe`)}`);
    console.log(`    BoogieBox:        ${assetUrl(repo, version, `boogiebox-desktop-${version}-win-setup.exe`)}`);
    console.log('    Keep this release (and the previous one) until both submissions are certified.');
  }
  console.log(`\nDone: https://github.com/${repo}/releases/tag/${tag}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch((err) => {
    console.error(`\nSTOPPED: ${err.message}`);
    process.exit(1);
  });
}
