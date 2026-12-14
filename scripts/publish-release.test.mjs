import { strict as assert } from 'node:assert';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, it } from 'node:test';
import {
  assetUrl,
  checkVersionFiles,
  expectedAssets,
  parseArgs,
  releaseCreateArgs,
  sha256SumsText,
} from './publish-release.mjs';

function fakeRepo(version, overrides = {}) {
  const root = mkdtempSync(join(tmpdir(), 'bb-publish-'));
  const files = {
    VERSION: `${version}\n`,
    'client/src/version.ts': `export const APP_VERSION = '${version}';\n`,
    'desktop/package.json': JSON.stringify({ name: 'd', version }),
    'desktop/src-tauri/tauri.conf.json': JSON.stringify({ productName: 'BoogieBox', version }),
    'desktop/src-tauri/Cargo.toml': `[package]\nname = "boogiebox-desktop"\nversion = "${version}"\n`,
    'server-rs/Cargo.toml': `[workspace.package]\nversion = "${version}"\nedition = "2021"\n`,
    [`wip/WHATS-NEW-${version}.md`]: '# What is new\n',
    ...overrides,
  };
  for (const [rel, text] of Object.entries(files)) {
    if (text === null) continue;
    mkdirSync(join(root, rel, '..'), { recursive: true });
    writeFileSync(join(root, rel), text);
  }
  return root;
}

describe('parseArgs', () => {
  it('reads the version (with or without v) and flags', () => {
    const opts = parseArgs(['v0.9.131', '--dry-run', '--no-linux']);
    assert.equal(opts.version, '0.9.131');
    assert.equal(opts.dryRun, true);
    assert.equal(opts.noLinux, true);
    assert.equal(opts.requireSigned, false);
  });

  it('rejects a missing or odd version and unknown options', () => {
    assert.throws(() => parseArgs([]), /Usage/);
    assert.throws(() => parseArgs(['0.9']), /must look like/);
    assert.throws(() => parseArgs(['0.9.131', '--force']), /Unknown option --force/);
    assert.throws(() => parseArgs(['0.9.131', '0.9.132']), /Only one version/);
  });
});

describe('checkVersionFiles', () => {
  it('passes when every file agrees and the notes exist', () => {
    assert.deepEqual(checkVersionFiles(fakeRepo('0.9.131'), '0.9.131'), []);
  });

  it('names each file that disagrees and missing notes', () => {
    const root = fakeRepo('0.9.131', {
      'desktop/package.json': JSON.stringify({ version: '0.9.130' }),
      'wip/WHATS-NEW-0.9.131.md': null,
    });
    const problems = checkVersionFiles(root, '0.9.131');
    assert.equal(problems.length, 2);
    assert.match(problems[0], /desktop\/package.json says 0.9.130, expected 0.9.131/);
    assert.match(problems[1], /WHATS-NEW-0.9.131.md/);
  });
});

describe('release pieces', () => {
  it('lists the installers, Linux optional', () => {
    assert.deepEqual(expectedAssets('1.2.3').map((a) => a.path), [
      'Releases/boogiebox-1.2.3-win-setup.exe',
      'Releases/desktop/boogiebox-desktop-1.2.3-win-setup.exe',
      'Releases/boogiebox-1.2.3-linux-rs.tar.gz',
    ]);
    assert.equal(expectedAssets('1.2.3', { noLinux: true }).length, 2);
  });

  it('writes sha256sum-compatible lines', () => {
    assert.equal(sha256SumsText([{ name: 'a.exe', sha256: 'ab12' }, { name: 'b.tar.gz', sha256: 'cd34' }]), 'ab12  a.exe\ncd34  b.tar.gz\n');
  });

  it('builds versioned download links, never /latest/', () => {
    assert.equal(
      assetUrl('owner/BoogieBox', '1.2.3', 'boogiebox-desktop-1.2.3-win-setup.exe'),
      'https://github.com/owner/BoogieBox/releases/download/v1.2.3/boogiebox-desktop-1.2.3-win-setup.exe',
    );
  });

  it('creates a draft pre-release on the given commit', () => {
    const args = releaseCreateArgs({ version: '1.2.3', sha: 'abc', notesFile: 'notes.md', files: ['x.exe'] });
    assert.deepEqual(args.slice(0, 5), ['release', 'create', 'v1.2.3', '--draft', '--prerelease']);
    assert.ok(args.includes('--target') && args[args.indexOf('--target') + 1] === 'abc');
    assert.equal(args.at(-1), 'x.exe');
  });
});
