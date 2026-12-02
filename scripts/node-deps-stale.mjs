#!/usr/bin/env node
/**
 * Detects a stale npm install so build/dev scripts can reinstall before using it.
 *
 * Usage:
 *   node scripts/node-deps-stale.mjs <dir>         exit 1 (with reason) if <dir> needs `npm install`, else 0
 *   node scripts/node-deps-stale.mjs --mark <dir>  record a successful install for <dir>
 *
 * <dir> is stale when node_modules is missing, package.json / package-lock.json
 * changed since the last recorded install (e.g. after a pull), or a native
 * per-platform dependency can't load: Vite's Rolldown binding or TypeScript 7's
 * tsc binary (node_modules installed by a build on the other OS).
 */

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const STAMP = '.boogiebox-deps-stamp';

const args = process.argv.slice(2);
const mark = args[0] === '--mark';
const dir = path.resolve(mark ? args[1] ?? '.' : args[0] ?? '.');
const nodeModules = path.join(dir, 'node_modules');
const stampPath = path.join(nodeModules, STAMP);

if (mark) {
  fs.writeFileSync(stampPath, `${new Date().toISOString()}\n`);
  process.exit(0);
}

const mtime = (file) => {
  try {
    return fs.statSync(file).mtimeMs;
  } catch {
    return null;
  }
};

function staleReason() {
  if (!fs.existsSync(nodeModules)) return 'node_modules missing';
  const stamp = mtime(stampPath);
  if (stamp === null) return 'no recorded install';
  for (const manifest of ['package.json', 'package-lock.json']) {
    const changed = mtime(path.join(dir, manifest));
    if (changed !== null && changed > stamp) return `${manifest} changed`;
  }
  const pkg = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
  const depends = (name) => Boolean(pkg.dependencies?.[name] || pkg.devDependencies?.[name]);
  const runs = (nodeArgs) => spawnSync(process.execPath, nodeArgs, { cwd: dir, stdio: 'ignore' }).status === 0;
  if (depends('vite') && !runs(['-e', "import('vite').then(() => process.exit(0), () => process.exit(1))"])) {
    return 'Vite native dependency missing';
  }
  // TypeScript 7 runs a per-platform native tsc binary (e.g. installed on Linux, used on Windows).
  if (depends('typescript') && !runs([path.join(nodeModules, 'typescript', 'bin', 'tsc'), '--version'])) {
    return 'TypeScript native compiler missing';
  }
  return null;
}

const reason = staleReason();
if (reason) {
  console.log(`  ${path.relative(process.cwd(), dir) || '.'}: ${reason} -- reinstalling npm dependencies...`);
  process.exit(1);
}
